use std::io::{self, BufRead, Write};

use super::{
    Key, completion_menu, display, previous_char, read_key, read_key_byte, wait_for_input,
};
use crate::{history::History, runtime::Invocation};

pub(super) enum ViSearchInput {
    Pattern(String),
    Cancelled,
    Interrupted,
    End,
}

pub(super) fn vi_search_input(
    input: &mut impl BufRead,
    echo: &mut impl Write,
    shell: &mut Invocation<'_>,
    cooked: &libc::termios,
) -> io::Result<ViSearchInput> {
    let mut pattern = Vec::new();
    let _editing = crate::traps::Editing::start();
    loop {
        if wait_for_input(shell)? {
            if crate::traps::take_editor_interrupt() {
                return Ok(ViSearchInput::Cancelled);
            }
            // Return to the normal editor loop to dispatch a pending trap.
            return Ok(ViSearchInput::Interrupted);
        }
        let Some(byte) = read_key_byte(input)? else {
            return Ok(ViSearchInput::End);
        };
        if byte != 0 && byte == cooked.c_cc[libc::VINTR] {
            return Ok(ViSearchInput::Cancelled);
        }
        match byte {
            b'\n' | b'\r' => {
                return Ok(ViSearchInput::Pattern(
                    String::from_utf8_lossy(&pattern).into_owned(),
                ));
            }
            byte if byte != 0 && byte == cooked.c_cc[libc::VERASE] => {
                if !pattern.is_empty() {
                    pattern.truncate(previous_char(&pattern, pattern.len()));
                    echo.write_all(b"\x08 \x08")?;
                }
            }
            0 => {}
            byte => {
                pattern.push(byte);
                if byte.is_ascii_control() {
                    write!(echo, "\\x{byte:02x}")?;
                } else {
                    echo.write_all(&[byte])?;
                }
            }
        }
        echo.flush()?;
    }
}

pub(super) fn vi_search(
    history: &History,
    shell: &Invocation<'_>,
    at: usize,
    backward: bool,
    pattern: &str,
) -> Option<usize> {
    let (pattern, anchored) = pattern
        .strip_prefix('^')
        .map_or((pattern, false), |rest| (rest, true));
    let pattern = crate::pattern::TextPattern::compile(
        (!anchored)
            .then_some(b'*')
            .into_iter()
            .chain(pattern.bytes())
            .chain([b'*'])
            .map(|b| (b, false)),
    )
    .ok()?;
    let find = || {
        if backward {
            history
                .entries()
                .take(at)
                .rposition(|text| pattern.matches(text.as_bytes()))
        } else {
            history
                .entries()
                .enumerate()
                .skip(at + 1)
                .find_map(|(index, text)| pattern.matches(text.as_bytes()).then_some(index))
        }
    };
    if let Some(locale) = shell.matching_locale() {
        locale.with(find)
    } else {
        find()
    }
}

pub(super) struct SearchExit<'a> {
    pub(super) selected: Option<(&'a str, usize)>,
    pub(super) next: Key,
}

pub(super) fn search_history<'a>(
    input: &mut impl BufRead,
    echo: &mut impl Write,
    history: &'a History,
    shell: &mut Invocation<'_>,
    mut backward: bool,
    anchor: Option<usize>,
    header: &str,
) -> io::Result<Option<SearchExit<'a>>> {
    let mut query = Vec::new();
    let mut found = None;
    let count = history.entries().len();
    loop {
        let direction = if backward { "reverse" } else { "forward" };
        let prompt = format!("({direction}-i-search)`{}': ", display(&query));
        let text = found.map_or("", |(_, text, _)| text);
        let visible = display(text.as_bytes());
        write!(echo, "{prompt}{visible}")?;
        echo.flush()?;
        let Some(key) = read_key(input, shell)? else {
            return Ok(None);
        };
        completion_menu::Screen::new(&prompt, &visible).clear(echo)?;
        let repeat = match key {
            Key::Byte(18 | 19) => {
                backward = key == Key::Byte(18);
                true
            }
            Key::Byte(8 | 127) => {
                query.truncate(previous_char(&query, query.len()));
                false
            }
            Key::Byte(byte @ (b' '..=b'~' | 128..=255)) => {
                if query.len() >= 4096 {
                    continue;
                }
                query.push(byte);
                false
            }
            Key::Byte(12) => {
                echo.write_all(b"\x1b[H\x1b[2J")?;
                echo.write_all(header.as_bytes())?;
                continue;
            }
            Key::Trap => {
                return Ok(Some(SearchExit {
                    selected: None,
                    next: key,
                }));
            }
            Key::Byte(7) => {
                return Ok(Some(SearchExit {
                    selected: None,
                    next: Key::Ignored,
                }));
            }
            Key::Byte(b'\n' | b'\r') if found.is_none() => {
                return Ok(Some(SearchExit {
                    selected: None,
                    next: Key::Ignored,
                }));
            }
            key => {
                return Ok(Some(SearchExit {
                    selected: found.map(|(_, text, position)| (text, position)),
                    next: key,
                }));
            }
        };
        let pattern = std::str::from_utf8(&query)
            .ok()
            .filter(|text| !text.is_empty());
        if let Some(pattern) = pattern {
            let current = repeat.then_some(found).flatten().map(|(index, _, _)| index);
            let mut entries = history.entries().enumerate();
            let mut matching = |(index, text): (usize, &'a str)| {
                let within = if let Some(current) = current {
                    if backward {
                        index < current
                    } else {
                        index > current
                    }
                } else {
                    anchor.is_none_or(|anchor| {
                        if backward {
                            index <= anchor
                        } else {
                            index >= anchor
                        }
                    })
                };
                within
                    .then(|| text.find(pattern))
                    .flatten()
                    .map(|position| (index, text, position))
            };
            let matched = if backward {
                entries.rev().find_map(matching)
            } else {
                entries.find_map(&mut matching)
            };
            if !repeat || matched.is_some() || count == 0 {
                found = matched;
            }
        } else {
            found = None;
        }
    }
}
