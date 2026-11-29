use std::collections::VecDeque;
use std::ops::Range;

use super::{Key, next_char, previous_char};

#[derive(Default)]
pub(super) struct Session {
    save: Vec<u8>,
    repeat: Option<Change>,
    pub(super) search: Option<(bool, String)>,
}

#[derive(Clone)]
struct Change {
    command: Vec<u8>,
    count: Option<usize>,
    inserted: Vec<u8>,
}

#[derive(Default)]
pub(super) struct Mode {
    pub(super) command: bool,
    count: Option<usize>,
    overflow: bool,
    keys: Vec<u8>,
    find: Option<(u8, char)>,
    undo: Vec<(Vec<u8>, usize)>,
    insertion: Option<(Change, usize)>,
    replace: bool,
    pub(super) macros: VecDeque<u8>,
    pub(super) macro_bytes: usize,
}

pub(super) enum Action {
    Key(Key),
    History(u8, Option<usize>),
    Alias(u8),
    Complete(u8),
}

impl Mode {
    pub(super) fn copied(&mut self) {
        self.undo.clear();
        self.insertion = None;
    }

    fn finish_insert(&mut self, line: &[u8], cursor: usize, session: &mut Session) {
        if let Some((mut change, start)) = self.insertion.take() {
            change.inserted = line.get(start..cursor).unwrap_or_default().to_vec();
            session.repeat = Some(change);
        }
    }

    fn snapshot(&mut self, line: &[u8], cursor: usize) {
        if self.undo.len() == 32 {
            // Keep the original edit line for U.
            self.undo.remove(1);
        }
        self.undo.push((line.to_vec(), cursor));
    }

    pub(super) fn key(
        &mut self,
        key: Key,
        line: &mut Vec<u8>,
        cursor: &mut usize,
        session: &mut Session,
        cooked: &libc::termios,
    ) -> Action {
        let send = Action::Key;
        let Key::Byte(byte) = key else {
            return match key {
                Key::Escape if !self.command => {
                    self.finish_insert(line, *cursor, session);
                    self.command = true;
                    self.replace = false;
                    *cursor = previous_char(line, *cursor);
                    send(Key::ViRedraw)
                }
                Key::Escape => {
                    self.keys.clear();
                    self.count = None;
                    self.overflow = false;
                    send(Key::ViRedraw)
                }
                Key::Paste if !self.command => send(key),
                Key::Trap | Key::Interrupt => send(key),
                _ => send(Key::Bell),
            };
        };
        let configured = |index| byte != 0 && byte == cooked.c_cc[index];
        if configured(libc::VINTR) {
            return send(Key::Interrupt);
        }
        if !self.command {
            return send(match byte {
                b'\n' | b'\r' => {
                    self.finish_insert(line, *cursor, session);
                    key
                }
                _ if configured(libc::VERASE) => Key::Byte(127),
                _ if configured(libc::VKILL) => Key::ClearLine,
                _ if configured(libc::VEOF) => {
                    if *cursor == 0 {
                        Key::ViEof
                    } else {
                        Key::Bell
                    }
                }
                22 => Key::ViQuote,
                23 => {
                    let mut start = *cursor;
                    let skip = |ch: char| matches!(ch, ' ' | '\t') || is_punctuation(ch);
                    let text = std::str::from_utf8(&line[..start]).unwrap_or_default();
                    for (index, _) in text
                        .char_indices()
                        .rev()
                        .skip_while(|(_, ch)| skip(*ch))
                        .take_while(|(_, ch)| !skip(*ch))
                    {
                        start = index;
                    }
                    if start == *cursor {
                        start = 0;
                    }
                    line.drain(start..*cursor);
                    *cursor = start;
                    Key::ViRedraw
                }
                byte if byte != 0 => {
                    if self.replace && *cursor < line.len() && byte & 0xc0 != 0x80 {
                        line.drain(*cursor..next_char(line, *cursor));
                    }
                    Key::Literal(byte)
                }
                _ => Key::Bell,
            });
        }
        if self.keys.is_empty()
            && byte.is_ascii_digit()
            && (byte != b'0' || self.count.is_some() || self.overflow)
        {
            self.count = self
                .count
                .unwrap_or(0)
                .checked_mul(10)
                .and_then(|n| n.checked_add(usize::from(byte - b'0')));
            self.overflow |= self.count.is_none();
            return send(Key::Ignored);
        }
        if matches!(byte, b'\r' | b'\n') {
            self.keys.clear();
            self.count = None;
            self.overflow = false;
            return send(key);
        }
        self.keys.push(byte);
        let op = self.keys[0];
        let operator = matches!(op, b'c' | b'd' | b'y');
        if operator && self.keys.len() == 1 || op == b'@' && self.keys.len() == 1 {
            return send(Key::Ignored);
        }
        let motion = self.keys[usize::from(operator)];
        if matches!(motion, b'f' | b'F' | b't' | b'T' | b'r') {
            let arg = &self.keys[1 + usize::from(operator)..];
            if arg.is_empty()
                || std::str::from_utf8(arg).is_err_and(|error| error.error_len().is_none())
                    && arg.len() < 4
            {
                return send(Key::Ignored);
            }
        }
        let command = std::mem::take(&mut self.keys);
        let count = self.count.take();
        if std::mem::take(&mut self.overflow) {
            return send(Key::Bell);
        }
        match op {
            12 => send(Key::Byte(12)),
            b'#' => {
                // A paste can contain multiple physical lines. None of them
                // should execute when the user submits the draft as a comment.
                *line = line
                    .split_inclusive(|&byte| byte == b'\n')
                    .flat_map(|part| (*b"#").into_iter().chain(part.iter().copied()))
                    .collect();
                if line.is_empty() {
                    line.push(b'#');
                }
                send(Key::ViSubmit)
            }
            b'k' | b'-' | b'j' | b'+' | b'G' | b'/' | b'?' | b'n' | b'N' | b'_' | b'v' => {
                Action::History(op, count)
            }
            b'=' | b'\\' | b'*' => Action::Complete(op),
            b'@' if command[1].is_ascii_alphabetic() => Action::Alias(command[1]),
            b'u' | b'U' => {
                let before = if op == b'u' {
                    self.undo.pop()
                } else {
                    self.undo.drain(..).next()
                };
                if let Some(before) = before {
                    (*line, *cursor) = before;
                    send(Key::ViRedraw)
                } else {
                    send(Key::Bell)
                }
            }
            b'.' => {
                let Some(mut change) = session.repeat.clone() else {
                    return send(Key::Bell);
                };
                change.count = count.or(change.count);
                send(self.apply(change, true, line, cursor, session))
            }
            _ => send(self.apply(
                Change {
                    command,
                    count,
                    inserted: Vec::new(),
                },
                false,
                line,
                cursor,
                session,
            )),
        }
    }

    pub(super) fn insert(
        &mut self,
        line: &mut Vec<u8>,
        cursor: &mut usize,
        at: Range<usize>,
        text: &[u8],
    ) {
        self.snapshot(line, *cursor);
        *cursor = at.start + text.len();
        line.splice(at, text.iter().copied());
        self.command = false;
    }

    fn apply(
        &mut self,
        change: Change,
        repeat: bool,
        line: &mut Vec<u8>,
        cursor: &mut usize,
        session: &mut Session,
    ) -> Key {
        let command = &change.command;
        let op = command[0];
        let count = change.count.unwrap_or(1);
        let Ok(text) = std::str::from_utf8(line) else {
            return Key::Bell;
        };
        let chars: Vec<_> = text.chars().collect();
        let offsets: Vec<_> = text
            .char_indices()
            .map(|(i, _)| i)
            .chain([line.len()])
            .collect();
        let Ok(pos) = offsets.binary_search(cursor) else {
            return Key::Bell;
        };
        let end = chars.len();
        let last = end.saturating_sub(1);
        let mut insertion = None;
        let mut replacement = Vec::new();
        let mut save = false;
        let (range, target) = match op {
            b'a' | b'A' | b'i' | b'I' | b'R' => {
                let pos = match op {
                    b'a' => (pos + 1).min(end),
                    b'A' => end,
                    b'I' => 0,
                    _ => pos,
                };
                insertion = Some(pos);
                (pos..pos, pos)
            }
            b'S' => {
                insertion = Some(0);
                (0..end, 0)
            }
            b'C' | b'D' | b'Y' => {
                if op == b'C' {
                    insertion = Some(pos);
                } else {
                    save = true;
                }
                (pos..end, pos)
            }
            b'x' if pos < end => {
                save = true;
                (pos..pos.saturating_add(count).min(end), pos)
            }
            b'X' if pos > 0 => {
                save = true;
                let start = pos.saturating_sub(count);
                (start..pos, start)
            }
            b'r' if pos < end => {
                let Some(ch) = argument(&command[1..]) else {
                    return Key::Bell;
                };
                let stop = pos.saturating_add(count).min(end);
                replacement = ch.to_string().repeat(stop - pos).into_bytes();
                (pos..stop, stop - 1)
            }
            b'~' if pos < end => {
                let stop = pos.saturating_add(count).min(end);
                replacement = chars[pos..stop]
                    .iter()
                    .map(|&ch| toggle(ch))
                    .collect::<String>()
                    .into_bytes();
                (pos..stop, stop.min(last))
            }
            b'p' | b'P' if !session.save.is_empty() => {
                let Some(size) = session
                    .save
                    .len()
                    .checked_mul(count)
                    .filter(|&n| n <= 1024 * 1024)
                else {
                    return Key::Bell;
                };
                replacement.reserve(size);
                for _ in 0..count {
                    replacement.extend(&session.save);
                }
                let at = if op == b'p' { (pos + 1).min(end) } else { pos };
                (
                    at..at,
                    at + String::from_utf8_lossy(&replacement).chars().count() - 1,
                )
            }
            b'c' | b'd' | b'y' => {
                let motion = command[1];
                let range = if motion == op {
                    0..end
                } else {
                    let Some(target) = self.motion(&chars, pos, &command[1..], count, true) else {
                        return Key::Bell;
                    };
                    if target < pos {
                        target..pos
                    } else {
                        let inclusive = target == pos
                            || matches!(motion, b'$' | b'e' | b'E' | b'f' | b't' | b';' | b',');
                        pos..(target + usize::from(inclusive)).min(end)
                    }
                };
                save = op != b'c';
                if op == b'c' {
                    insertion = Some(range.start);
                }
                let start = range.start;
                (range, start)
            }
            _ => {
                let Some(target) = self.motion(&chars, pos, command, count, false) else {
                    return Key::Bell;
                };
                *cursor = offsets[target];
                return Key::ViRedraw;
            }
        };
        let mut bytes = offsets[range.start]..offsets[range.end];
        if save {
            session.save = line[bytes.clone()].to_vec();
        }
        if matches!(op, b'y' | b'Y') {
            return Key::ViRedraw;
        }
        self.snapshot(line, *cursor);
        let start = bytes.start;
        if repeat && insertion.is_some() {
            if op == b'R' {
                let width = String::from_utf8_lossy(&change.inserted).chars().count();
                bytes.end = offsets[(range.start + width).min(end)];
            }
            replacement.clone_from(&change.inserted);
        }
        line.splice(bytes, replacement.iter().copied());
        if insertion.is_some() && !repeat {
            *cursor = start;
            self.insertion = Some((change, start));
            self.replace = op == b'R';
            self.command = false;
        } else {
            *cursor = if insertion.is_some() {
                if replacement.is_empty() {
                    start.min(previous_char(line, line.len()))
                } else {
                    previous_char(line, start + replacement.len())
                }
            } else {
                std::str::from_utf8(line)
                    .ok()
                    .and_then(|s| s.char_indices().nth(target).map(|(i, _)| i))
                    .unwrap_or_else(|| previous_char(line, line.len()))
            };
            session.repeat = Some(change);
        }
        Key::ViRedraw
    }

    fn motion(
        &mut self,
        chars: &[char],
        pos: usize,
        keys: &[u8],
        count: usize,
        operator: bool,
    ) -> Option<usize> {
        let end = chars.len();
        let last = end.saturating_sub(1);
        let right = if operator { end } else { last };
        let key = keys[0];
        match key {
            b'0' => Some(0),
            b'^' => Some(
                chars
                    .iter()
                    .position(|ch| !matches!(ch, ' ' | '\t'))
                    .unwrap_or(last),
            ),
            b'$' => Some(last),
            b'|' => Some(count.saturating_sub(1).min(last)),
            b'h' if pos > 0 || operator => Some(pos.saturating_sub(count)),
            b'l' | b' ' if pos < right || operator => Some(pos.saturating_add(count).min(right)),
            b'w' | b'W' | b'e' | b'E' | b'b' | b'B' => {
                let backward = matches!(key, b'b' | b'B');
                if !operator && (backward && pos == 0 || !backward && pos == last) {
                    return None;
                }
                let class = |i| word_class(chars[i], key.is_ascii_uppercase());
                let mut i = pos;
                for _ in 0..count.min(end) {
                    if backward {
                        if i == 0 {
                            break;
                        }
                        i -= 1;
                        while i > 0 && class(i) == 0 {
                            i -= 1;
                        }
                        while i > 0 && class(i - 1) == class(i) {
                            i -= 1;
                        }
                    } else if matches!(key, b'w' | b'W') {
                        if i == end {
                            break;
                        }
                        let initial = class(i);
                        while i < end && class(i) == initial {
                            i += 1;
                        }
                        while i < end && class(i) == 0 {
                            i += 1;
                        }
                    } else if i < last {
                        i += 1;
                        while i < last && class(i) == 0 {
                            i += 1;
                        }
                        while i < last && class(i + 1) == class(i) {
                            i += 1;
                        }
                    }
                }
                Some(i.min(right))
            }
            b'f' | b'F' | b't' | b'T' | b';' | b',' => {
                let (kind, ch) = if matches!(key, b';' | b',') {
                    self.find?
                } else {
                    let ch = argument(&keys[1..])?;
                    self.find = Some((key, ch));
                    (key, ch)
                };
                let backwards = kind.is_ascii_uppercase() ^ (key == b',');
                let till = kind.eq_ignore_ascii_case(&b't');
                let skip = usize::from(till && matches!(key, b';' | b','));
                if backwards {
                    (0..pos.saturating_sub(skip))
                        .rev()
                        .filter(|&i| chars[i] == ch)
                        .nth(count - 1)
                        .map(|i| i + usize::from(till))
                } else {
                    ((pos + 1 + skip).min(end)..end)
                        .filter(|&i| chars[i] == ch)
                        .nth(count - 1)
                        .map(|i| i - usize::from(till))
                }
            }
            _ => None,
        }
    }
}

fn argument(bytes: &[u8]) -> Option<char> {
    std::str::from_utf8(bytes)
        .ok()?
        .chars()
        .next()
        .filter(|&ch| ch != '\0')
}

fn word_class(ch: char, big: bool) -> u8 {
    if matches!(ch, ' ' | '\t' | '\n') {
        0
    } else if big || ch.is_alphanumeric() || ch == '_' {
        1
    } else {
        2
    }
}

fn is_punctuation(ch: char) -> bool {
    unsafe extern "C" {
        fn iswpunct(ch: libc::c_uint) -> libc::c_int;
    }
    unsafe { iswpunct(ch as u32) != 0 }
}

fn toggle(ch: char) -> char {
    // The editor uses UTF-8. Use the current locale's single-character case mapping.
    unsafe extern "C" {
        fn towupper(ch: libc::c_uint) -> libc::c_uint;
        fn towlower(ch: libc::c_uint) -> libc::c_uint;
    }
    let lower = unsafe { towlower(ch as u32) };
    let mapped = if lower == ch as u32 {
        unsafe { towupper(ch as u32) }
    } else {
        lower
    };
    char::from_u32(mapped).unwrap_or(ch)
}

/// Locate the current bigword without splitting quoted or escaped blanks.
pub(super) struct PathnameWord(pub Range<usize>, pub Vec<(u8, bool)>);

pub(super) fn pathname_word(line: &[u8], cursor: usize) -> Option<PathnameWord> {
    let mut start = 0;
    let mut quote = None;
    let mut escape = false;
    let mut pattern = Vec::new();
    for (index, byte) in line.iter().copied().enumerate() {
        if escape {
            pattern.push((byte, true));
            escape = false;
        } else if quote == Some(byte) {
            quote = None;
        } else if byte == b'\\' && quote != Some(b'\'') {
            escape = true;
        } else if quote.is_none() && matches!(byte, b'\'' | b'"') {
            quote = Some(byte);
        } else if quote.is_none() && matches!(byte, b' ' | b'\t' | b'\n') {
            if index >= cursor && !pattern.is_empty() {
                return Some(PathnameWord(start..index, pattern));
            }
            start = index + 1;
            pattern.clear();
        } else {
            pattern.push((byte, quote.is_some()));
        }
    }
    (!pattern.is_empty() && start <= cursor).then_some(PathnameWord(start..line.len(), pattern))
}
