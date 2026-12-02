use std::collections::BTreeMap;
use std::ffi::{CStr, CString, OsStr, OsString};
use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::runtime::Invocation;

type Entry = (usize, HistoryText);

// Retain the existing JSONL string representation for UTF-8 commands.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
enum HistoryText {
    Text(String),
    Bytes(Vec<u8>),
}

impl HistoryText {
    fn as_bytes(&self) -> &[u8] {
        match self {
            Self::Text(text) => text.as_bytes(),
            Self::Bytes(bytes) => bytes,
        }
    }
}

#[derive(Default)]
pub struct History {
    entries: Vec<Entry>,
    pub next: usize,
    pub paused: bool,
    limit: usize,
    path: Option<PathBuf>,
    startup_last: usize,
    recorded: BTreeMap<usize, (libc::time_t, Duration)>,
    stack: Vec<History>,
}

pub(crate) enum Fc {
    List(Vec<u8>),
    Replay {
        source: Vec<u8>,
        editor: Option<Option<OsString>>,
    },
}

impl History {
    pub fn new(shell: &Invocation<'_>) -> Self {
        let limit = shell
            .variable("HISTSIZE")
            .and_then(|size| size.parse().ok())
            .unwrap_or(512);
        let path = shell
            .variable_os("HISTFILE")
            .filter(|path| !path.is_empty())
            .and_then(|path| std::path::absolute(path).ok())
            .filter(|_| crate::interactive::matching_identity());
        let mut history = Self {
            entries: Vec::new(),
            next: 1,
            paused: false,
            limit,
            path,
            ..Self::default()
        };
        history.refresh();
        history.startup_last = history.next.saturating_sub(1);
        history
    }

    pub fn entries(&self) -> impl DoubleEndedIterator<Item = &[u8]> + ExactSizeIterator {
        self.entries.iter().map(|(_, command)| command.as_bytes())
    }

    pub(crate) fn numbered(&self, number: usize) -> Option<usize> {
        self.entries
            .binary_search_by_key(&number, |entry| entry.0)
            .ok()
    }

    pub(crate) fn fc(
        &mut self,
        args: &[OsString],
        mut list: bool,
        locale: Option<&crate::locale::Locale>,
    ) -> Result<Fc, String> {
        if self.paused {
            return Err("history is paused".into());
        }
        let (mut numbers, mut reverse, mut replay) = (true, false, false);
        let mut editor = None;
        let mut filter = false;
        let mut internal = false;
        let mut local = false;
        let mut elapsed = false;
        let mut timestamp = None;
        if let Some(flag) = args.first().and_then(|arg| arg.to_str()) {
            if matches!(flag, "-R" | "-W" | "-A" | "-p" | "-P") {
                self.file_operation(flag, &args[1..])?;
                return Ok(Fc::List(Vec::new()));
            }
        }
        let mut args = args.iter().map(|arg| arg.as_bytes()).peekable();
        while let Some(flag) =
            args.next_if(|arg| arg.starts_with(b"-") && arg.len() > 1 && !arg[1].is_ascii_digit())
        {
            if flag == b"--" {
                break;
            }
            let mut options = flag[1..].iter();
            while let Some(&option) = options.next() {
                match option {
                    b'l' => list = true,
                    b'n' => numbers = false,
                    b'r' => reverse = true,
                    b'm' => filter = true,
                    b'I' => internal = true,
                    b'L' => local = true,
                    b'D' => elapsed = true,
                    b'd' => timestamp = Some(c"%H:%M".to_owned()),
                    b'f' => timestamp = Some(c"%m/%d/%y %H:%M".to_owned()),
                    b'E' => timestamp = Some(c"%d.%m.%Y %H:%M".to_owned()),
                    b'i' => timestamp = Some(c"%Y-%m-%d %H:%M".to_owned()),
                    b't' => {
                        let format = if options.as_slice().is_empty() {
                            args.next().ok_or("-t requires a time format")?
                        } else {
                            options.as_slice()
                        };
                        timestamp = Some(CString::new(format).map_err(|_| "invalid time format")?);
                        break;
                    }
                    b's' => replay = true,
                    b'e' => {
                        editor = Some(if options.as_slice().is_empty() {
                            OsStr::from_bytes(args.next().ok_or("-e requires an editor")?)
                                .to_owned()
                        } else {
                            OsStr::from_bytes(options.as_slice()).to_owned()
                        });
                        break;
                    }
                    _ => return Err(format!("unsupported option: -{}", char::from(option))),
                }
            }
        }
        if (list && (replay || editor.is_some()))
            || (replay && (editor.is_some() || reverse))
            || (!list && (!numbers || elapsed || timestamp.is_some()))
        {
            return Err("incompatible fc options".into());
        }
        let pattern = if filter {
            let arg = args.next().ok_or("-m requires a pattern")?;
            Some(crate::pattern::TextPattern::compile(
                arg.iter().map(|&byte| (byte, false)),
            )?)
        } else {
            None
        };
        let replacement = if replay {
            args.next_if(|arg| arg.contains(&b'=')).and_then(|arg| {
                arg.iter()
                    .position(|&b| b == b'=')
                    .map(|i| (&arg[..i], &arg[i + 1..]))
            })
        } else {
            None
        };
        let (first, last) = (args.next(), args.next());
        if (replay && last.is_some()) || args.next().is_some() {
            return Err("too many history selectors".into());
        }
        self.refresh();
        let len = self.entries.len();
        if len == 0 {
            return if list && first.is_none() {
                Ok(Fc::List(Vec::new()))
            } else {
                Err("no history entries".into())
            };
        }
        let select = |selector: &[u8]| -> Result<usize, String> {
            let digits = selector
                .strip_prefix(b"+")
                .or_else(|| selector.strip_prefix(b"-"))
                .unwrap_or(selector);
            if !digits.is_empty() && digits.iter().all(u8::is_ascii_digit) {
                let number = std::str::from_utf8(digits)
                    .unwrap()
                    .parse::<usize>()
                    .map_err(|_| "history number is too large")?;
                if number == 0 {
                    return Err("history numbers must be nonzero".into());
                }
                let range = list || last.is_some();
                if selector.starts_with(b"-") {
                    return if !range && number > len {
                        Err("no matching history entry".into())
                    } else {
                        Ok(len.saturating_sub(number))
                    };
                }
                let index = self.entries.partition_point(|entry| entry.0 < number);
                if !range
                    && self
                        .entries
                        .get(index)
                        .is_none_or(|entry| entry.0 != number)
                {
                    return Err("no matching history entry".into());
                }
                return Ok(index.min(len - 1));
            }
            self.entries
                .iter()
                .rposition(|(_, command)| command.as_bytes().starts_with(selector))
                .ok_or_else(|| "no matching history entry".into())
        };
        let first = first.map_or(
            Ok(if list {
                len.saturating_sub(16)
            } else {
                len - 1
            }),
            &select,
        )?;
        let last = last.map_or(Ok(if list { len - 1 } else { first }), |value| {
            select(value)
        })?;
        reverse ^= first > last;
        let entries = &self.entries[first.min(last)..=first.max(last)];
        let mut output = Vec::new();
        for index in 0..entries.len() {
            let (number, command) = &entries[if reverse {
                entries.len() - index - 1
            } else {
                index
            }];
            let metadata = self.recorded.get(number);
            if metadata.is_none() && (internal || (local && *number > self.startup_last)) {
                continue;
            }
            if let Some(pattern) = &pattern {
                let matches = || pattern.matches(command.as_bytes());
                if !locale.map_or_else(matches, |locale| locale.with(matches)) {
                    continue;
                }
            }
            if !list {
                output.extend_from_slice(command.as_bytes());
                output.push(b'\n');
                continue;
            }
            if numbers {
                output.extend_from_slice(number.to_string().as_bytes());
            }
            if let Some((started, duration)) = metadata {
                if let Some(format) = &timestamp {
                    output.push(b'\t');
                    output.extend(render_time(*started, format));
                }
                if elapsed {
                    let seconds = duration.as_secs();
                    output.extend(format!("\t{}:{:02}", seconds / 60, seconds % 60).as_bytes());
                }
            }
            for line in command.as_bytes().split(|&b| b == b'\n') {
                output.push(b'\t');
                output.extend_from_slice(line);
                output.push(b'\n');
            }
        }
        if list {
            Ok(Fc::List(output))
        } else {
            if let Some((old, new)) = replacement {
                let start = if old.is_empty() {
                    Some(0)
                } else {
                    output.windows(old.len()).position(|bytes| bytes == old)
                };
                if let Some(start) = start {
                    output.splice(start..start + old.len(), new.iter().copied());
                }
            }
            Ok(Fc::Replay {
                source: output,
                editor: (!replay).then_some(editor),
            })
        }
    }

    pub fn control(&mut self, source: &str) -> bool {
        match source.trim() {
            "history pause" => self.paused = true,
            "history resume" => self.paused = false,
            "history status" => println!(
                "Shell history is {}.",
                if self.paused { "paused" } else { "recording" }
            ),
            _ => return false,
        }
        true
    }

    pub fn refresh(&mut self) {
        if self.paused {
            return;
        }
        if let Some(entries) = self.disk(read_entries) {
            self.replace(entries);
        }
    }

    pub fn record(&mut self, source: impl AsRef<[u8]>) {
        self.record_timed(source, Instant::now());
    }

    pub fn record_timed(&mut self, source: impl AsRef<[u8]>, started: Instant) {
        let source = source.as_ref();
        if self.paused || source.iter().all(u8::is_ascii_whitespace) {
            return;
        }
        let source = source.strip_suffix(b"\n").unwrap_or(source);
        let text = match std::str::from_utf8(source) {
            Ok(text) => HistoryText::Text(text.to_owned()),
            Err(_) => HistoryText::Bytes(source.to_vec()),
        };
        let duration = started.elapsed();
        let timestamp =
            unsafe { libc::time(std::ptr::null_mut()) } - duration.as_secs() as libc::time_t;
        let next = self.next;
        let limit = self.limit;
        if let Some(entries) = self.disk(|path| {
            let mut entries = read_entries(path)?;
            entries.push((next.max(next_number(&entries)), text.clone()));
            // Keep the last serial number even when no entries are visible.
            trim(&mut entries, limit.max(1));
            persist(path, &entries)?;
            Ok(entries)
        }) {
            if let Some((number, _)) = entries.last() {
                self.recorded.insert(*number, (timestamp, duration));
            }
            self.next = self.next.saturating_add(1);
            self.replace(entries);
        } else {
            self.entries.push((next, text));
            trim(&mut self.entries, limit);
            self.next = next.saturating_add(1);
            self.recorded.insert(next, (timestamp, duration));
            self.trim_metadata();
        }
    }

    fn trim_metadata(&mut self) {
        let first = self.entries.first().map_or(self.next, |entry| entry.0);
        self.recorded.retain(|number, _| *number >= first);
    }

    fn replace(&mut self, mut entries: Vec<Entry>) {
        self.next = self.next.max(next_number(&entries));
        trim(&mut entries, self.limit);
        self.entries = entries;
        self.trim_metadata();
    }

    fn file_operation(&mut self, flag: &str, args: &[OsString]) -> Result<(), String> {
        if !crate::interactive::matching_identity() {
            return Err("history files require matching real and effective IDs".into());
        }
        let absolute = |path: &OsStr| std::path::absolute(path).map_err(|error| error.to_string());
        if flag == "-P" {
            if !args.is_empty() {
                return Err("-P takes no operands".into());
            }
            let mut older = self.stack.pop().ok_or("history stack is empty")?;
            older.stack = std::mem::take(&mut self.stack);
            *self = older;
            return Ok(());
        }
        if flag == "-p" {
            let limit = match args.get(1) {
                Some(value) => value
                    .to_str()
                    .and_then(|value| value.parse::<usize>().ok())
                    .ok_or("invalid history size")?,
                None if args.is_empty() => 512,
                None => self.limit,
            };
            if args.len() > 2 {
                return Err("too many -p operands".into());
            }
            let path = args.first().map(|path| absolute(path)).transpose()?;
            let mut fresh = Self {
                next: 1,
                limit,
                path,
                ..Self::default()
            };
            if let Some(path) = fresh.path.as_deref() {
                let entries = with_lock(path, read_entries).map_err(|error| error.to_string())?;
                fresh.replace(entries);
                fresh.startup_last = fresh.next.saturating_sub(1);
            }
            fresh.stack = std::mem::take(&mut self.stack);
            let old = std::mem::replace(self, fresh);
            self.stack.push(old);
            return Ok(());
        }
        if args.len() > 1 {
            return Err("expected at most one history file".into());
        }
        self.refresh();
        let path = args
            .first()
            .map(|path| absolute(path))
            .transpose()?
            .or_else(|| self.path.clone())
            .ok_or("no history file")?;
        if self.path.as_ref() == Some(&path) {
            // The active file is already shared and updated by record(); do
            // not append duplicate events or clobber another session's data.
            return Ok(());
        }
        let imported = with_lock(&path, |path| {
            let mut entries = read_entries(path)?;
            match flag {
                "-W" => persist(path, &self.entries)?,
                "-A" => {
                    let next = next_number(&entries);
                    for (id, (_, command)) in (next..usize::MAX).zip(&self.entries) {
                        entries.push((id, command.clone()));
                    }
                    trim(&mut entries, self.limit);
                    persist(path, &entries)?;
                }
                _ => return Ok(entries),
            }
            Ok(Vec::new())
        })
        .map_err(|error| error.to_string())?;
        if imported.is_empty() {
            return Ok(());
        }
        let next = self.next;
        let limit = self.limit;
        let merge = |entries: &mut Vec<Entry>| {
            let next = next.max(next_number(entries));
            entries.extend(
                (next..usize::MAX)
                    .zip(imported)
                    .map(|(id, (_, command))| (id, command)),
            );
            trim(entries, limit.max(1));
        };
        if let Some(active) = &self.path {
            let entries = with_lock(active, |active| {
                let mut entries = read_entries(active)?;
                merge(&mut entries);
                persist(active, &entries)?;
                Ok(entries)
            })
            .map_err(|error| error.to_string())?;
            self.replace(entries);
        } else {
            let mut entries = std::mem::take(&mut self.entries);
            merge(&mut entries);
            self.replace(entries);
        }
        Ok(())
    }

    fn disk<T>(&mut self, action: impl FnOnce(&Path) -> io::Result<T>) -> Option<T> {
        let path = self.path.as_deref()?;
        match with_lock(path, action) {
            Ok(value) => Some(value),
            Err(_) => {
                self.path = None;
                None
            }
        }
    }
}

fn render_time(timestamp: libc::time_t, format: &CStr) -> Vec<u8> {
    let mut time = std::mem::MaybeUninit::uninit();
    if unsafe { libc::localtime_r(&timestamp, time.as_mut_ptr()) }.is_null() {
        return Vec::new();
    }
    let mut bytes = vec![0u8; 257];
    let len = unsafe {
        libc::strftime(
            bytes.as_mut_ptr().cast(),
            bytes.len(),
            format.as_ptr(),
            time.as_ptr(),
        )
    };
    bytes.truncate(len);
    bytes
}

fn trim(entries: &mut Vec<Entry>, limit: usize) {
    entries.drain(..entries.len().saturating_sub(limit));
}

fn next_number(entries: &[Entry]) -> usize {
    entries
        .last()
        .map_or(1, |(number, _)| number.saturating_add(1))
}

fn with_lock<T>(path: &Path, action: impl FnOnce(&Path) -> io::Result<T>) -> io::Result<T> {
    let mut lock_path = OsString::from(path);
    lock_path.push(".lock");
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(lock_path)?;
    validate(&lock)?;
    loop {
        if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX) } == 0 {
            break;
        }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
    action(path)
}

fn validate(file: &File) -> io::Result<()> {
    let metadata = file.metadata()?;
    if metadata.is_file()
        && metadata.uid() == unsafe { libc::getuid() }
        && metadata.nlink() == 1
        && metadata.mode() & 0o7777 == 0o600
    {
        Ok(())
    } else {
        Err(io::Error::other("unsafe history file"))
    }
}

fn read_entries(path: &Path) -> io::Result<Vec<Entry>> {
    let file = match OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
    {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    validate(&file)?;
    let mut entries = Vec::new();
    for line in BufReader::new(file).lines() {
        let entry: Entry = serde_json::from_str(&line?).map_err(io::Error::other)?;
        if entry.0 < next_number(&entries) || entry.0 == usize::MAX {
            return Err(io::Error::other("invalid history number"));
        }
        entries.push(entry);
    }
    Ok(entries)
}

fn persist(path: &Path, entries: &[Entry]) -> io::Result<()> {
    let mut bytes = Vec::new();
    for entry in entries {
        serde_json::to_writer(&mut bytes, entry).map_err(io::Error::other)?;
        bytes.push(b'\n');
    }
    let mut limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    if unsafe { libc::getrlimit(libc::RLIMIT_FSIZE, &mut limit) } < 0 {
        return Err(io::Error::last_os_error());
    }
    if bytes.len() as u64 > limit.rlim_cur {
        return Err(io::Error::other("history exceeds file size limit"));
    }
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("missing history directory"))?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    validate(file.as_file())?;
    file.write_all(&bytes)?;
    file.as_file().sync_all()?;
    file.persist(path).map_err(|error| error.error)?;
    Ok(())
}
