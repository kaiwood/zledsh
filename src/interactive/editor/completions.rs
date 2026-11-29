use std::io::{self, Write};
use std::os::unix::ffi::OsStrExt;

use super::{completion_menu, display, next_char, vi};
use crate::{completion, runtime::Invocation};

pub(super) struct CompletionCycle {
    pub(super) matches: completion::Matches,
    pub(super) anchor: usize,
    pub(super) selected: Option<usize>,
    pub(super) menu_offset: Option<usize>,
}

impl CompletionCycle {
    pub(super) fn advance(&mut self, line: &mut Vec<u8>, cursor: usize, backwards: bool) -> usize {
        let len = self.matches.len();
        let index = match (self.selected, backwards) {
            (None, false) => 0,
            (None | Some(0), true) => len - 1,
            (Some(index), false) => (index + 1) % len,
            (Some(index), true) => index - 1,
        };
        self.selected = Some(index);
        let suffix = self.matches.extension(self.selected);
        line.splice(self.anchor..cursor, suffix.bytes());
        self.anchor + suffix.len()
    }
}

pub(super) fn vi_pathnames(
    shell: &mut Invocation<'_>,
    mode: &mut vi::Mode,
    op: u8,
    line: &mut Vec<u8>,
    cursor: &mut usize,
    echo: &mut impl Write,
    screen: &mut completion_menu::Screen<'_>,
) -> io::Result<bool> {
    let Some(vi::PathnameWord(range, mut word)) = vi::pathname_word(line, *cursor) else {
        return Ok(false);
    };
    let implicit_star = !word
        .iter()
        .any(|&(byte, quoted)| !quoted && matches!(byte, b'?' | b'*' | b'['));
    if op == b'=' {
        let mut source = line[range].to_vec();
        if implicit_star {
            source.push(b'*');
        }
        let Ok(paths) = shell.expand_vi_word(&source) else {
            return Ok(false);
        };
        if paths.is_empty() {
            return Ok(false);
        }
        screen.draw(echo, line, line.len(), None)?;
        echo.write_all(b"\r\n")?;
        for path in paths {
            let suffix = if std::path::Path::new(&path).is_dir() && !path.as_bytes().ends_with(b"/")
            {
                "/"
            } else {
                ""
            };
            write!(echo, "{}{suffix}\r\n", display(path.as_bytes()))?;
        }
        *screen = std::mem::replace(screen, completion_menu::Screen::new("", "")).at_start();
        return Ok(true);
    }
    let home = word
        .starts_with(&[(b'~', false), (b'/', false)])
        .then(|| shell.variable("HOME"))
        .flatten();
    if let Some(home) = home {
        word.splice(..1, home.bytes().map(|byte| (byte, true)));
    }
    if implicit_star {
        word.push((b'*', false));
    }
    let glob = || {
        crate::pathname::pattern(word.into_iter(), false)
            .ok()
            .flatten()
            .map(crate::pathname::expand)
            .unwrap_or_default()
    };
    let paths = if let Some(locale) = shell.matching_locale() {
        locale.with(glob)
    } else {
        glob()
    };
    let paths: Vec<_> = paths
        .iter()
        .filter_map(|path| {
            let text = path.to_str()?;
            let directory = std::path::Path::new(path).is_dir();
            Some((
                if directory {
                    format!("{text}/")
                } else {
                    text.to_owned()
                },
                directory,
            ))
        })
        .collect();
    let Some((first, directory)) = paths.first() else {
        return Ok(false);
    };
    // Keep expanded paths single shell words, including whitespace and metacharacters.
    let quote = |text: &str| {
        if text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_./-".contains(&b))
        {
            text.to_owned()
        } else {
            crate::runtime::quote_value(text)
        }
    };
    match op {
        b'*' => {
            let words = paths
                .iter()
                .map(|(path, _)| quote(path))
                .collect::<Vec<_>>()
                .join(" ");
            mode.insert(line, cursor, range, words.as_bytes());
            if *cursor < line.len() {
                *cursor = next_char(line, *cursor);
            }
        }
        _ => {
            let prefix: String = first
                .char_indices()
                .take_while(|(i, ch)| {
                    paths
                        .iter()
                        .all(|(value, _)| value.get(*i..).is_some_and(|s| s.starts_with(*ch)))
                })
                .map(|(_, ch)| ch)
                .collect();
            if prefix.is_empty() {
                return Ok(false);
            }
            let mut result = quote(&prefix);
            if paths.len() == 1
                && !directory
                && (range.end == line.len() || !line[range.end].is_ascii_whitespace())
            {
                result.push(' ');
            }
            mode.insert(line, cursor, range, result.as_bytes());
        }
    }
    Ok(true)
}

// A standalone Escape switches modes. Leave a following command byte
// unread, but continue to recognize CSI sequences such as bracketed paste.
