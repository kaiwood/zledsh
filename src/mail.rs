use std::collections::HashMap;
use std::ffi::OsString;
use std::fs;
use std::os::unix::{ffi::OsStringExt, fs::MetadataExt};
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use crate::runtime::Invocation;

#[derive(PartialEq, Eq)]
struct Stamp(u64, u64, SystemTime);

#[derive(Default)]
pub(crate) struct Mail {
    last: Option<Instant>,
    seen: HashMap<PathBuf, Option<Stamp>>,
}

impl Mail {
    pub(crate) fn check(&mut self, shell: &mut Invocation<'_>, now: Instant) -> Vec<String> {
        let interval = shell
            .variable("MAILCHECK")
            .and_then(|value| value.parse().ok())
            .unwrap_or(600);
        if self
            .last
            .is_some_and(|last| now.duration_since(last) < Duration::from_secs(interval))
        {
            return Vec::new();
        }
        self.last = Some(now);
        let watches = if let Some(value) = shell.variable_os("MAILPATH") {
            value
                .as_encoded_bytes()
                .split(|&byte| byte == b':')
                .filter_map(mailbox)
                .collect()
        } else {
            shell
                .variable_os("MAIL")
                .filter(|value| !value.is_empty())
                .map(|value| vec![(PathBuf::from(value), None)])
                .unwrap_or_default()
        };
        let mut messages = Vec::new();
        let mut seen = HashMap::new();
        for (path, message) in watches {
            let stamp = fs::metadata(&path)
                .ok()
                .filter(|stat| stat.is_file())
                .and_then(|stat| Some(Stamp(stat.dev(), stat.ino(), stat.modified().ok()?)));
            // A newly configured mailbox is baselined; creating a previously
            // absent mailbox or changing an observed mailbox is news.
            if stamp.is_some() && self.seen.get(&path).is_some_and(|old| *old != stamp) {
                let fallback = || format!("You have mail in {}", path.display());
                let message = match message {
                    Some(template) => {
                        let exited = shell.exited;
                        let expanded = shell.parameter_text(&template);
                        shell.exited = exited;
                        expanded.unwrap_or_else(|_| fallback())
                    }
                    None => fallback(),
                };
                messages.push(message);
            }
            seen.insert(path, stamp);
        }
        self.seen = seen;
        messages
    }
}

fn mailbox(entry: &[u8]) -> Option<(PathBuf, Option<String>)> {
    let mut path = Vec::new();
    let mut rest = entry;
    while let [byte, tail @ ..] = rest {
        match (*byte, tail) {
            (b'\\', [b'%', next @ ..]) => {
                path.push(b'%');
                rest = next;
            }
            (b'%', _) => break,
            _ => {
                path.push(*byte);
                rest = tail;
            }
        }
    }
    if path.is_empty() {
        return None;
    }
    let message = rest
        .strip_prefix(b"%")
        .map(|bytes| String::from_utf8_lossy(bytes).into_owned());
    Some((PathBuf::from(OsString::from_vec(path)), message))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_use_default_and_explicit_intervals_and_report_mtime_changes_once() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("mailbox");
        let mut shell = Invocation::new("mail-test", &[]);
        let mut input = std::io::empty();
        shell
            .run_source(
                &format!(
                    "unset MAILPATH MAILCHECK; MAIL={}",
                    crate::runtime::quote_value(path.to_str().unwrap())
                ),
                &mut input,
            )
            .unwrap();
        let mut mail = Mail::default();
        let now = Instant::now();
        assert!(mail.check(&mut shell, now).is_empty());
        fs::write(&path, "message").unwrap();
        assert!(
            mail.check(&mut shell, now + Duration::from_secs(599))
                .is_empty()
        );
        assert_eq!(
            mail.check(&mut shell, now + Duration::from_secs(600)).len(),
            1
        );
        shell.run_source("MAILCHECK=2", &mut input).unwrap();
        let file = fs::File::options().write(true).open(path).unwrap();
        file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(10))
            .unwrap();
        assert!(
            mail.check(&mut shell, now + Duration::from_secs(601))
                .is_empty()
        );
        assert_eq!(
            mail.check(&mut shell, now + Duration::from_secs(602)).len(),
            1
        );
        assert!(
            mail.check(&mut shell, now + Duration::from_secs(604))
                .is_empty()
        );
    }
}
