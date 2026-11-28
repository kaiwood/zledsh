use std::ffi::OsStr;
use std::fs::OpenOptions;
use std::io::Read;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

pub(super) struct Catalog(Vec<u8>);

impl Catalog {
    pub(super) fn find(paths: &OsStr, name: &str, locale: &str) -> Option<Self> {
        paths
            .as_bytes()
            .split(|&byte| byte == b':')
            .find_map(|template| {
                let path = expand(template, name, locale)?;
                Self::open(Path::new(OsStr::from_bytes(&path)))
            })
    }

    fn open(path: &Path) -> Option<Self> {
        const LIMIT: u64 = 16 * 1024 * 1024;
        // Read a bounded snapshot from a regular file. Do not let a FIFO block
        // the diagnostic, or let libc print its own error for corrupt input.
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(path)
            .ok()?;
        let metadata = file.metadata().ok()?;
        if !metadata.is_file() || metadata.len() > LIMIT {
            return None;
        }
        let mut bytes = Vec::new();
        file.take(LIMIT + 1).read_to_end(&mut bytes).ok()?;
        if bytes.len() > LIMIT as usize {
            return None;
        }
        let catalog = Self(bytes);
        catalog.messages(|_, _| {})?;
        Some(catalog)
    }

    pub(super) fn get(&self, id: i32) -> Option<&str> {
        let mut result = None;
        self.messages(|number, tail| {
            if number == id as u32 && result.is_none() {
                result = tail
                    .split(|&byte| byte == 0)
                    .next()
                    .and_then(|text| std::str::from_utf8(text).ok());
            }
        })?;
        result.filter(|text| !text.is_empty() && !text.chars().any(char::is_control))
    }

    fn messages<'a>(&'a self, emit: impl FnMut(u32, &'a [u8])) -> Option<()> {
        if self.0.starts_with(b"*nazgul*") {
            darwin(&self.0, emit)
        } else {
            gnu(&self.0, emit)
        }
    }
}

// GNU gencat stores LE and BE copies of the hash table, followed by strings.
fn gnu<'a>(bytes: &'a [u8], mut emit: impl FnMut(u32, &'a [u8])) -> Option<()> {
    let header = bytes.get(..12)?;
    let le = u32::from_le_bytes(header[..4].try_into().ok()?) == 0x960408de;
    if !le && u32::from_be_bytes(header[..4].try_into().ok()?) != 0x960408de {
        return None;
    }
    let field = if le {
        u32::from_le_bytes
    } else {
        u32::from_be_bytes
    };
    let width = field(header[4..8].try_into().ok()?);
    let depth = field(header[8..12].try_into().ok()?);
    if width == 0 || depth == 0 {
        return None;
    }
    let size = (width as usize)
        .checked_mul(depth as usize)?
        .checked_mul(12)?;
    let strings = bytes.get(12_usize.checked_add(size.checked_mul(2)?)?..)?;
    let last = strings.iter().rposition(|&byte| byte == 0)?;
    for entry in bytes.get(12..12 + size)?.chunks_exact(12) {
        let field = |start| u32::from_le_bytes(entry[start..start + 4].try_into().unwrap());
        let set = field(0);
        if set != 0 {
            let text = strings.get(field(8) as usize..=last)?;
            // GNU stores the set number plus one.
            if set == 2 {
                emit(field(4), text);
            }
        }
    }
    Some(())
}

// Darwin gencat v1 has a linked list of set headers and, per set, a
// message index and a string area. Offsets and integers are big-endian.
fn darwin<'a>(bytes: &'a [u8], mut emit: impl FnMut(u32, &'a [u8])) -> Option<()> {
    let word = |at: usize| -> Option<u32> {
        Some(u32::from_be_bytes(
            bytes.get(at..at.checked_add(4)?)?.try_into().ok()?,
        ))
    };
    let offset = |at: usize| -> Option<usize> {
        usize::try_from(u64::from_be_bytes(
            bytes.get(at..at.checked_add(8)?)?.try_into().ok()?,
        ))
        .ok()
    };
    if word(8)? != 1 {
        return None;
    }
    let sets = word(20)? as usize;
    if sets == 0 || sets > bytes.len() / 40 {
        return None;
    }
    let mut budget = bytes.len();
    let mut start = offset(24)?;
    for index in 0..sets {
        if start < 32 {
            return None;
        }
        bytes.get(start..start.checked_add(40)?)?;
        let set = word(start)?;
        let next = offset(start + 4)?;
        if (index + 1 < sets && next <= start) || word(start + 36)? != 0 {
            return None;
        }
        let messages = offset(start + 12)?;
        let data = offset(start + 20)?;
        let length = word(start + 28)? as usize;
        let count = word(start + 32)? as usize;
        let index_len = count.checked_mul(16)?;
        budget = budget.checked_sub(length.checked_add(index_len)?)?;
        let strings = bytes.get(data..data.checked_add(length)?)?;
        let last = strings.iter().rposition(|&byte| byte == 0)?;
        let end = messages.checked_add(index_len)?;
        for at in (messages..bytes.get(..end)?.len()).step_by(16) {
            if word(at + 12)? == 0 {
                let text = strings.get(offset(at + 4)?..=last)?;
                if set == 1 {
                    emit(word(at)?, text);
                }
            }
        }
        start = next;
    }
    Some(())
}

pub(super) fn permitted() -> bool {
    // Ignore catalog overrides in a privileged launch, even if it later drops IDs.
    #[cfg(target_os = "linux")]
    if unsafe { libc::getauxval(libc::AT_SECURE) } != 0 {
        return false;
    }
    #[cfg(target_os = "macos")]
    if unsafe { libc::issetugid() } != 0 {
        return false;
    }
    unsafe { libc::getuid() == libc::geteuid() && libc::getgid() == libc::getegid() }
}

fn expand(template: &[u8], name: &str, locale: &str) -> Option<Vec<u8>> {
    if template.is_empty() {
        return Some(name.as_bytes().to_vec());
    }
    let base = locale.split('@').next().unwrap_or_default();
    let (region, codeset) = base.split_once('.').unwrap_or((base, ""));
    let (language, territory) = region.split_once('_').unwrap_or((region, ""));
    let mut output = Vec::with_capacity(template.len());
    let mut bytes = template.iter().copied();
    while let Some(byte) = bytes.next() {
        if byte != b'%' {
            output.push(byte);
            continue;
        }
        output.extend_from_slice(match bytes.next()? {
            b'N' => name.as_bytes(),
            b'L' => locale.as_bytes(),
            b'l' => language.as_bytes(),
            b't' => territory.as_bytes(),
            b'c' => codeset.as_bytes(),
            b'%' => b"%",
            _ => return None,
        });
    }
    Some(output)
}
