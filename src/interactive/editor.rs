mod completion_menu;
mod vi;

use std::collections::VecDeque;
use std::fs;
use std::io::{self, BufRead, Read, Write};
use std::os::unix::fs::OpenOptionsExt;

use crate::completion;
use crate::history::History;
use crate::runtime::Invocation;
use crate::syntax;
use crate::terminal_modes::{
    TTY, attributes, editor_attributes, restore_attributes, set_attributes,
};
use crate::transcript;

pub(super) struct EditorTerminal {
    initial: libc::termios,
    original: libc::termios,
    editor: libc::termios,
    kills: KillRing,
    vi: vi::Session,
}

impl EditorTerminal {
    pub(super) fn new() -> io::Result<Self> {
        if unsafe { libc::tcgetpgrp(TTY) != libc::getpgrp() } {
            return Err(io::Error::other("shell must be in the foreground"));
        }
        let original = attributes()?;
        Ok(Self {
            initial: original,
            original,
            editor: editor_attributes(original),
            kills: KillRing::default(),
            vi: vi::Session::default(),
        })
    }

    pub(super) fn with_editor_mode<T>(&self, task: impl FnOnce() -> T) -> io::Result<T> {
        set_attributes(&self.editor)?;
        let result = task();
        set_attributes(&self.original)?;
        Ok(result)
    }

    pub(super) fn clear_kill_ring(&mut self) {
        self.kills.clear();
        self.vi = vi::Session::default();
    }

    pub(super) fn read_line(
        &mut self,
        input: &mut impl BufRead,
        prompt: &str,
        history: &mut History,
        primary: bool,
        shell: &mut Invocation<'_>,
        draft: String,
    ) -> io::Result<(Line, bool)> {
        self.original = attributes()?;
        self.editor = editor_attributes(self.original);
        set_attributes(&self.editor)?;
        let mut stderr = io::stderr().lock();
        let kills = (!history.paused).then_some(&mut self.kills);
        let mut private_vi = vi::Session::default();
        let vi = if history.paused {
            &mut private_vi
        } else {
            &mut self.vi
        };
        let line = stderr
            .write_all(b"\x1b[?2004h")
            .and_then(|()| write_prompt(&mut stderr, prompt))
            .and_then(|()| {
                read_keys(
                    input,
                    &mut stderr,
                    prompt,
                    primary.then_some(history),
                    kills,
                    shell,
                    (draft, &self.original, &self.editor, vi),
                )
            });
        stderr.write_all(b"\x1b[?2004l")?;
        match &line {
            Ok(Line::Submitted(_)) => stderr.write_all(b"\n")?,
            Ok(Line::Cancelled) => stderr.write_all(b"^C\n")?,
            Ok(Line::EofKey) if shell.options.ignoreeof => stderr.write_all(b"\n")?,
            _ => {}
        }
        stderr.flush()?;
        let pending = transcript::input_pending();
        // Builtins such as `read` run with the user's cooked settings.
        set_attributes(&self.original)?;
        Ok((line?, pending))
    }
}

impl Drop for EditorTerminal {
    fn drop(&mut self) {
        restore_attributes(&self.initial);
    }
}

pub(super) enum Line {
    Submitted(String),
    ViEdited(String),
    Cancelled,
    EofKey,
    End,
}

pub(super) fn write_prompt(output: &mut impl Write, prompt: &str) -> io::Result<()> {
    output.write_all(prompt.as_bytes())?;
    output.flush()
}

#[derive(Default)]
struct KillRing {
    entries: VecDeque<Vec<u8>>,
}

impl KillRing {
    fn remember(&mut self, text: &[u8], consecutive: bool, backward: bool) -> bool {
        const ENTRIES: usize = 8;
        const ENTRY_BYTES: usize = 64 * 1024;
        if text.len() > ENTRY_BYTES || std::str::from_utf8(text).is_err() {
            return false;
        }
        if consecutive {
            if let Some(last) = self
                .entries
                .front_mut()
                .filter(|last| last.len() + text.len() <= ENTRY_BYTES)
            {
                if backward {
                    last.splice(..0, text.iter().copied());
                } else {
                    last.extend_from_slice(text);
                }
                return true;
            }
        }
        self.entries.push_front(text.to_vec());
        self.entries.truncate(ENTRIES);
        true
    }

    fn clear(&mut self) {
        self.entries.clear();
    }

    fn entry(&self, index: usize) -> Option<&[u8]> {
        self.entries.get(index).map(Vec::as_slice)
    }
}

fn cut(
    line: &mut Vec<u8>,
    range: std::ops::Range<usize>,
    kills: Option<&mut KillRing>,
    consecutive: bool,
    backward: bool,
) -> bool {
    if range.is_empty() {
        return consecutive;
    }
    let remembered =
        kills.is_some_and(|kills| kills.remember(&line[range.clone()], consecutive, backward));
    line.drain(range);
    remembered
}

struct CompletionCycle {
    matches: completion::Matches,
    anchor: usize,
    selected: Option<usize>,
    menu_offset: Option<usize>,
}

impl CompletionCycle {
    fn advance(&mut self, line: &mut Vec<u8>, cursor: usize, backwards: bool) -> usize {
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

fn read_keys(
    input: &mut impl BufRead,
    echo: &mut impl Write,
    prompt: &str,
    mut history: Option<&mut History>,
    mut kills: Option<&mut KillRing>,
    shell: &mut Invocation<'_>,
    (draft, cooked, raw, vi_session): (String, &libc::termios, &libc::termios, &mut vi::Session),
) -> io::Result<Line> {
    let primary = history.is_some();
    // Only the last prompt row belongs to the editable line. Reprint the
    // header only when drawing a fresh prompt, not for each edit.
    let (header, input_prompt) = prompt.split_at(prompt.rfind('\n').map_or(0, |end| end + 1));
    let mut consecutive_cut = false;
    let mut yank = None;
    let mut undo = VecDeque::new();
    let mut before_edit: Option<(Vec<u8>, usize)> = None;
    let mut history_index = None;
    let mut saved_draft = (Vec::new(), 0);
    let mut completion: Option<CompletionCycle> = None;
    echo.write_all(display_draft(draft.as_bytes()).as_bytes())?;
    echo.flush()?;
    let mut line = draft.into_bytes();
    let mut cursor = line.len();
    let mut vi = shell.options.vi.then(vi::Mode::default);
    let mut pending_vi_byte = None;
    loop {
        let next = match pending_vi_byte.take() {
            Some(byte) => Some(Key::Byte(byte)),
            None => match vi.as_mut().and_then(|mode| mode.macros.pop_front()) {
                Some(27) => Some(Key::Escape),
                Some(byte) => Some(Key::Byte(byte)),
                None => {
                    if let Some(mode) = &mut vi {
                        mode.macro_bytes = 0;
                    }
                    read_key(input, shell)?
                }
            },
        };
        let Some(mut key) = next else { break };
        if let Key::EscapeThen(byte) = key {
            pending_vi_byte = Some(byte);
            key = Key::Escape;
        }
        if let Some(mode) = &mut vi {
            let mut screen =
                completion_menu::Screen::new(input_prompt, &display_draft(&line[..cursor]));
            let locale = shell.matching_locale();
            let action = || mode.key(key, &mut line, &mut cursor, vi_session, cooked);
            let action = match locale {
                Some(locale) => locale.with(action),
                None => action(),
            };
            key = match action {
                vi::Action::Key(Key::ViQuote) => {
                    let byte = match mode.macros.pop_front() {
                        Some(byte) => Some(byte),
                        None => read_key_byte(input)?,
                    };
                    byte.map_or(Key::Bell, Key::Literal)
                }
                vi::Action::Key(key) => key,
                vi::Action::Alias(letter) => {
                    if let Some(alias) = shell.editor_alias(&format!("_{}", char::from(letter))) {
                        mode.macro_bytes = mode.macro_bytes.saturating_add(alias.len());
                        if mode.macro_bytes <= 4096 {
                            for byte in alias.bytes().rev() {
                                mode.macros.push_front(byte);
                            }
                            continue;
                        }
                        mode.macros.clear();
                        Key::Bell
                    } else {
                        continue;
                    }
                }
                vi::Action::Complete(op) => {
                    if vi_pathnames(shell, mode, op, &mut line, &mut cursor, echo, &mut screen)? {
                        Key::ViRedraw
                    } else {
                        Key::Bell
                    }
                }
                vi::Action::History(b'v', number) => {
                    if history.as_deref().is_none_or(|history| history.paused) {
                        echo.write_all(b"\x07")?;
                        echo.flush()?;
                        continue;
                    }
                    let mut selected = None;
                    if let Some(number) = number {
                        selected = history.as_deref_mut().filter(|h| !h.paused).and_then(|h| {
                            h.refresh();
                            h.entries()
                                .nth(h.numbered(number)?)
                                .map(|s| s.as_bytes().to_vec())
                        });
                        if selected.is_none() {
                            echo.write_all(b"\x07")?;
                            echo.flush()?;
                            continue;
                        }
                    }
                    screen.draw(echo, &line, line.len(), None)?;
                    echo.write_all(b"\x1b[?2004l\n")?;
                    echo.flush()?;
                    set_attributes(cooked)?;
                    let edited = edit_draft(shell, selected.as_deref().unwrap_or(&line), true);
                    set_attributes(raw)?;
                    match edited {
                        Ok(Some(mut text)) => {
                            text.push(b'\n');
                            return String::from_utf8(text)
                                .map(Line::ViEdited)
                                .map_err(io::Error::other);
                        }
                        Ok(None) => {}
                        Err(error) => writeln!(echo, "zledsh: edit draft: {error}")?,
                    }
                    echo.write_all(b"\x1b[?2004h")?;
                    echo.write_all(header.as_bytes())?;
                    screen = completion_menu::Screen::new(input_prompt, "").at_start();
                    screen.draw(echo, &line, cursor, None)?;
                    echo.flush()?;
                    continue;
                }
                vi::Action::History(op, count) => {
                    let Some(history) = history.as_deref_mut().filter(|h| !h.paused) else {
                        echo.write_all(b"\x07")?;
                        echo.flush()?;
                        continue;
                    };
                    if history_index.is_none() {
                        history.refresh();
                    }
                    let len = history.entries().len();
                    let at = history_index.unwrap_or(len);
                    let amount = count.unwrap_or(1);
                    if op == b'_' {
                        let word = history.entries().next_back().and_then(|s| match count {
                            Some(count) => s.split_ascii_whitespace().nth(count - 1),
                            None => s.split_ascii_whitespace().next_back(),
                        });
                        if let Some(word) = word {
                            let at = next_char(&line, cursor);
                            mode.insert(
                                &mut line,
                                &mut cursor,
                                at..at,
                                format!(" {word}").as_bytes(),
                            );
                            screen.draw(echo, &line, cursor, None)?;
                        } else {
                            echo.write_all(b"\x07")?;
                        }
                        echo.flush()?;
                        continue;
                    }
                    let mut bell = false;
                    let target = match op {
                        b'k' | b'-' => at.checked_sub(amount),
                        b'j' | b'+' => {
                            let next = at.saturating_add(amount);
                            bell = next > len;
                            Some(next.min(len))
                        }
                        b'G' => count.map_or((len > 0).then_some(0), |n| history.numbered(n)),
                        _ => {
                            if matches!(op, b'/' | b'?') {
                                screen.clear(echo)?;
                                echo.write_all(&[op])?;
                                echo.flush()?;
                                match vi_search_input(input, echo, shell, cooked)? {
                                    ViSearchInput::Pattern(pattern) => {
                                        let pattern = if pattern.is_empty() {
                                            vi_session.search.as_ref().map(|(_, s)| s.clone())
                                        } else {
                                            Some(pattern)
                                        };
                                        if let Some(pattern) = pattern {
                                            vi_session.search = Some((op == b'/', pattern));
                                        }
                                    }
                                    ViSearchInput::Cancelled => return Ok(Line::Cancelled),
                                    ViSearchInput::Interrupted => {}
                                    ViSearchInput::End => return Ok(Line::End),
                                }
                                echo.write_all(b"\r\n")?;
                                screen = completion_menu::Screen::new(input_prompt, "").at_start();
                            }
                            vi_session.search.as_ref().and_then(|(backward, pattern)| {
                                vi_search(history, shell, at, *backward ^ (op == b'N'), pattern)
                            })
                        }
                    };
                    if let Some(target) = target {
                        if history_index.is_none() && target < len {
                            saved_draft = (line.clone(), cursor);
                        }
                        if target != at {
                            history_index = (target < len).then_some(target);
                            (line, cursor) = history.entries().nth(target).map_or_else(
                                || saved_draft.clone(),
                                |s| (s.as_bytes().to_vec(), 0),
                            );
                            mode.copied();
                        }
                    } else {
                        bell = true;
                    }
                    if bell {
                        echo.write_all(b"\x07")?;
                    }
                    screen.draw(echo, &line, cursor, None)?;
                    echo.flush()?;
                    continue;
                }
            };
            if key == Key::Ignored {
                continue;
            }
            // vi moved the buffer before dispatching the redraw or submission.
            if key == Key::ViSubmit {
                screen.draw(echo, &line, line.len(), None)?;
                line.push(b'\n');
                return String::from_utf8(line)
                    .map(Line::Submitted)
                    .map_err(io::Error::other);
            }
            if matches!(key, Key::ViRedraw) {
                screen.draw(echo, &line, cursor, None)?;
                echo.flush()?;
                continue;
            }
        }
        if let Some(before) = before_edit.take().filter(|(text, _)| *text != line) {
            undo.push_back(before);
            if undo.len() > 32 {
                undo.pop_front();
            }
        }
        if key.edits_draft() {
            if line.len() > 64 * 1024 {
                undo.clear();
            } else if std::str::from_utf8(&line).is_ok() {
                before_edit = Some((line.clone(), cursor));
            }
        }
        let previous_yank = yank.take();
        let previous_cut = std::mem::take(&mut consecutive_cut);
        if !matches!(key, Key::Byte(b'\t') | Key::BackTab) {
            if let Some(down) = completion.take().and_then(|cycle| cycle.menu_offset) {
                completion_menu::dismiss(echo, down)?;
            }
        }
        if matches!(key, Key::Byte(18 | 19)) {
            let Some(history) = history.as_deref_mut().filter(|history| !history.paused) else {
                continue;
            };
            history.refresh();
            completion_menu::Screen::new(input_prompt, &display_draft(&line[..cursor]))
                .clear(echo)?;
            let Some(result) = search_history(
                input,
                echo,
                history,
                shell,
                key == Key::Byte(18),
                history_index,
                header,
            )?
            else {
                return Ok(Line::End);
            };
            if let Some((text, position)) = result.selected {
                line = text.as_bytes().to_vec();
                cursor = position;
                history_index = None;
            }
            completion_menu::Screen::new(input_prompt, "")
                .at_start()
                .draw(echo, &line, cursor, None)?;
            echo.flush()?;
            key = result.next;
        }
        if let Key::Byte(byte @ (b' '..=b'~' | 128..=255))
        | Key::Literal(byte @ (b' '..=b'~' | 128..=255)) = key
        {
            if cursor == line.len() {
                line.push(byte);
                cursor += 1;
                echo.write_all(&[byte])?;
                echo.flush()?;
                continue;
            }
        }
        let mut screen =
            completion_menu::Screen::new(input_prompt, &display_draft(&line[..cursor]));
        match key {
            Key::Trap => {
                screen.clear(echo)?;
                echo.write_all(b"\r\n")?;
                echo.flush()?;
                set_attributes(cooked)?;
                shell.dispatch_idle_traps(input);
                if shell.exited {
                    return Ok(Line::End);
                }
                set_attributes(raw)?;
                echo.write_all(b"\r\n")?;
                screen = completion_menu::Screen::new(input_prompt, "").at_start();
            }
            Key::Byte(b'\n' | b'\r') => {
                if cursor != line.len() {
                    screen.draw(echo, &line, line.len(), None)?;
                }
                line.push(b'\n');
                return String::from_utf8(line)
                    .map(Line::Submitted)
                    .map_err(io::Error::other);
            }
            Key::Byte(3) | Key::Interrupt => {
                if cursor != line.len() {
                    screen.draw(echo, &line, line.len(), None)?;
                }
                return Ok(Line::Cancelled);
            }
            Key::ViEof => return Ok(Line::EofKey),
            Key::ViRedraw => {}
            Key::Byte(4) if line.is_empty() => return Ok(Line::EofKey),
            Key::Byte(4) | Key::Delete if cursor < line.len() => {
                line.drain(cursor..next_char(&line, cursor));
            }
            Key::Byte(8 | 127) if cursor > 0 => {
                let start = previous_char(&line, cursor);
                line.drain(start..cursor);
                cursor = start;
            }
            Key::Byte(11) if cursor < line.len() => {
                // At an embedded newline, delete it to join the two lines.
                let end = line[cursor..]
                    .iter()
                    .position(|&byte| byte == b'\n')
                    .map_or(line.len(), |offset| cursor + offset.max(1));
                consecutive_cut = cut(
                    &mut line,
                    cursor..end,
                    kills.as_deref_mut(),
                    previous_cut,
                    false,
                );
            }
            Key::ClearLine => {
                line.clear();
                cursor = 0;
            }
            Key::Literal(byte) if byte != 0 => {
                line.insert(cursor, byte);
                cursor += 1;
            }
            Key::Bell => echo.write_all(b"\x07")?,
            Key::Byte(31) => {
                let Some(previous) = undo.pop_back() else {
                    continue;
                };
                (line, cursor) = previous;
                history_index = None;
            }
            Key::Byte(12) => {
                echo.write_all(b"\x1b[H\x1b[2J")?;
                echo.write_all(header.as_bytes())?;
                screen = screen.at_start();
            }
            Key::Byte(21) => {
                consecutive_cut = cut(
                    &mut line,
                    0..cursor,
                    kills.as_deref_mut(),
                    previous_cut,
                    true,
                );
                cursor = 0;
            }
            Key::Byte(23) => {
                let end = cursor;
                while cursor > 0 && line[cursor - 1].is_ascii_whitespace() {
                    cursor -= 1;
                }
                while cursor > 0 && !line[cursor - 1].is_ascii_whitespace() {
                    cursor -= 1;
                }
                consecutive_cut = cut(
                    &mut line,
                    cursor..end,
                    kills.as_deref_mut(),
                    previous_cut,
                    true,
                );
            }
            Key::KillWord | Key::BackwardKillWord => {
                let backward = key == Key::BackwardKillWord;
                let range = if backward {
                    let start = previous_word(&line, cursor);
                    let range = start..cursor;
                    cursor = start;
                    range
                } else {
                    cursor..next_word(&line, cursor)
                };
                consecutive_cut = cut(
                    &mut line,
                    range,
                    kills.as_deref_mut(),
                    previous_cut,
                    backward,
                );
            }
            Key::Byte(25) | Key::YankPop => {
                let Some(kills) = kills.as_deref() else {
                    continue;
                };
                let (start, end, index) = if key == Key::YankPop {
                    let Some((start, index)) = previous_yank else {
                        continue;
                    };
                    (start, cursor, (index + 1) % kills.entries.len())
                } else {
                    (cursor, cursor, 0)
                };
                let Some(text) = kills.entry(index) else {
                    continue;
                };
                line.splice(start..end, text.iter().copied());
                cursor = start + text.len();
                yank = Some((start, index));
            }
            Key::Byte(1) | Key::Home => cursor = 0,
            Key::Byte(5) | Key::End => cursor = line.len(),
            Key::Byte(2) | Key::Left => cursor = previous_char(&line, cursor),
            Key::Byte(6) | Key::Right => cursor = next_char(&line, cursor),
            Key::PreviousWord => cursor = previous_word(&line, cursor),
            Key::NextWord => cursor = next_word(&line, cursor),
            Key::Paste => match read_paste(input)? {
                Paste::Text(bytes) => {
                    let len = bytes.len();
                    line.splice(cursor..cursor, bytes);
                    cursor += len;
                }
                Paste::Rejected => echo.write_all(b"\x07")?,
                Paste::End => return Ok(Line::End),
            },
            Key::Byte(b'\t') | Key::BackTab
                if primary && (cursor == line.len() || line[cursor].is_ascii_whitespace()) =>
            {
                if let Some(cycle) = &mut completion {
                    cursor = cycle.advance(&mut line, cursor, key == Key::BackTab);
                    cycle.menu_offset =
                        screen.draw(echo, &line, cursor, Some((&cycle.matches, cycle.selected)))?;
                    echo.flush()?;
                    continue;
                } else {
                    let Some(matches) =
                        std::str::from_utf8(&line[..cursor])
                            .ok()
                            .and_then(|prefix| {
                                completion::matches(prefix, cursor == line.len(), shell)
                            })
                    else {
                        continue;
                    };
                    let mut suffix = matches.extension(None);
                    if cursor < line.len() && suffix.ends_with(' ') {
                        suffix.pop();
                    }
                    let anchor = cursor;
                    line.splice(cursor..cursor, suffix.bytes());
                    cursor += suffix.len();
                    if matches.len() > 1 {
                        let menu_offset =
                            screen.draw(echo, &line, cursor, Some((&matches, None)))?;
                        completion = Some(CompletionCycle {
                            matches,
                            anchor,
                            selected: None,
                            menu_offset,
                        });
                        echo.flush()?;
                        continue;
                    }
                }
            }
            Key::ExternalEdit => {
                if history.as_deref().is_none_or(|history| history.paused) {
                    continue;
                }
                if cursor != line.len() {
                    screen.draw(echo, &line, line.len(), None)?;
                }
                echo.write_all(b"\x1b[?2004l\n")?;
                echo.flush()?;
                set_attributes(cooked)?;
                let edited = edit_draft(shell, &line, false);
                set_attributes(raw)?;
                match edited {
                    Ok(Some(text)) => {
                        line = text;
                        cursor = line.len();
                        history_index = None;
                    }
                    Ok(None) => {}
                    Err(error) => writeln!(echo, "zledsh: edit draft: {error}")?,
                }
                echo.write_all(b"\x1b[?2004h")?;
                echo.write_all(header.as_bytes())?;
                screen = screen.at_start();
            }
            Key::LastArgument => {
                let Some(history) = history.as_deref_mut().filter(|history| !history.paused) else {
                    continue;
                };
                history.refresh();
                let Some(word) = history
                    .entries()
                    .next_back()
                    .and_then(syntax::last_argument)
                else {
                    continue;
                };
                line.splice(cursor..cursor, word.bytes());
                cursor += word.len();
            }
            Key::Up | Key::Down | Key::Byte(14 | 16) => {
                let backward = matches!(key, Key::Up | Key::Byte(16));
                let prefix_only = matches!(key, Key::Up | Key::Down);
                let Some(history) = history.as_deref_mut().filter(|history| !history.paused) else {
                    continue;
                };
                if history_index.is_none() {
                    if !backward {
                        continue;
                    }
                    history.refresh();
                    saved_draft = (line.clone(), cursor);
                }
                let matches_prefix = |text: &str| {
                    !prefix_only || text.as_bytes().starts_with(&saved_draft.0[..saved_draft.1])
                };
                if backward {
                    let bound = history_index.unwrap_or_else(|| history.entries().len());
                    history_index = history
                        .entries()
                        .take(bound)
                        .rposition(matches_prefix)
                        .or(history_index);
                    if history_index.is_none() {
                        continue;
                    }
                } else if let Some(index) = history_index {
                    history_index = history
                        .entries()
                        .enumerate()
                        .skip(index + 1)
                        .find_map(|(index, text)| matches_prefix(text).then_some(index));
                }
                undo.clear();
                (line, cursor) = history_index
                    .and_then(|index| history.entries().nth(index))
                    .map_or_else(
                        || saved_draft.clone(),
                        |text| (text.as_bytes().to_vec(), text.len()),
                    );
            }
            Key::Byte(byte @ (b' '..=b'~' | 128..=255 | b'\t')) => {
                line.insert(cursor, byte);
                cursor += 1;
            }
            _ => continue,
        }
        if vi.as_ref().is_some_and(|mode| mode.command) && cursor == line.len() {
            cursor = previous_char(&line, cursor);
        }
        screen.draw(echo, &line, cursor, None)?;
        echo.flush()?;
    }
    if let Some(down) = completion.and_then(|cycle| cycle.menu_offset) {
        completion_menu::dismiss(echo, down)?;
    }
    Ok(Line::End)
}

#[derive(PartialEq, Eq)]
enum Key {
    Byte(u8),
    Up,
    Down,
    Left,
    Right,
    PreviousWord,
    NextWord,
    Home,
    End,
    Paste,
    BackTab,
    Delete,
    KillWord,
    BackwardKillWord,
    YankPop,
    LastArgument,
    ExternalEdit,
    Escape,
    EscapeThen(u8),
    ClearLine,
    Interrupt,
    ViRedraw,
    ViSubmit,
    ViEof,
    ViQuote,
    Literal(u8),
    Bell,
    Ignored,
    Trap,
}

impl Key {
    fn edits_draft(&self) -> bool {
        matches!(self,
            Self::Byte(b' '..=b'~' | 128..=255 | b'\t' | 4 | 8 | 11 | 18 | 19 | 21 | 23 | 25 | 127)
            | Self::Delete | Self::Paste | Self::KillWord | Self::BackwardKillWord | Self::YankPop | Self::BackTab
            | Self::LastArgument | Self::ExternalEdit | Self::ClearLine | Self::Literal(_)
        )
    }
}

fn read_key(input: &mut impl BufRead, shell: &mut Invocation<'_>) -> io::Result<Option<Key>> {
    let _editing = crate::traps::Editing::start();
    if wait_for_input(shell)? {
        return Ok(Some(if crate::traps::take_editor_interrupt() {
            Key::Interrupt
        } else {
            Key::Trap
        }));
    }
    match read_key_byte(input)? {
        Some(27) if shell.options.vi => read_vi_escape(input).map(Some),
        Some(27) => read_escape(input).map(Some),
        Some(24) if !shell.options.vi => Ok(Some(if read_key_byte(input)? == Some(5) {
            Key::ExternalEdit
        } else {
            Key::Ignored
        })),
        byte => Ok(byte.map(Key::Byte)),
    }
}

enum ViSearchInput {
    Pattern(String),
    Cancelled,
    Interrupted,
    End,
}

fn vi_search_input(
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

fn vi_search(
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

fn vi_pathnames(
    shell: &Invocation<'_>,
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
    let home = word
        .starts_with(&[(b'~', false), (b'/', false)])
        .then(|| shell.variable("HOME"))
        .flatten();
    if let Some(home) = home {
        word.splice(..1, home.bytes().map(|byte| (byte, true)));
    }
    if !word
        .iter()
        .any(|&(byte, quoted)| !quoted && matches!(byte, b'?' | b'*' | b'['))
    {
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
        b'=' => {
            screen.draw(echo, line, line.len(), None)?;
            echo.write_all(b"\r\n")?;
            for (path, _) in paths {
                write!(echo, "{}\r\n", display(path.as_bytes()))?;
            }
            *screen = std::mem::replace(screen, completion_menu::Screen::new("", "")).at_start();
        }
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
fn read_vi_escape(input: &mut impl BufRead) -> io::Result<Key> {
    let mut fd = libc::pollfd {
        fd: TTY,
        events: libc::POLLIN,
        revents: 0,
    };
    if unsafe { libc::poll(&mut fd, 1, 25) } > 0 && fd.revents & libc::POLLIN != 0 {
        if input.fill_buf()?.first() == Some(&b'[') {
            return read_escape(input);
        }
        if let Some(byte) = read_key_byte(input)? {
            return Ok(Key::EscapeThen(byte));
        }
    }
    Ok(Key::Escape)
}

fn edit_draft(shell: &mut Invocation<'_>, draft: &[u8], vi: bool) -> io::Result<Option<Vec<u8>>> {
    const LIMIT: u64 = 1024 * 1024;
    if draft.len() as u64 > LIMIT {
        return Err(io::Error::other("draft is too large"));
    }
    let directory = tempfile::tempdir()?;
    let mut file = tempfile::NamedTempFile::new_in(directory.path())?;
    file.write_all(draft)?;
    file.flush()?;
    let editor = if vi {
        "vi".into()
    } else {
        shell
            .variable("VISUAL")
            .filter(|editor| !editor.is_empty())
            .or_else(|| shell.variable("EDITOR").filter(|editor| !editor.is_empty()))
            .unwrap_or_else(|| "vi".into())
    };
    let path = file
        .path()
        .to_str()
        .ok_or_else(|| io::Error::other("draft path is not UTF-8"))?;
    if !shell.run_editor(&[editor, path.into()]) {
        return Ok(None);
    }
    // Some editors replace the file on save. Reopen the path in the private directory.
    let mut edited = Vec::new();
    let edited_file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(file.path())?;
    if !edited_file.metadata()?.is_file() {
        return Err(io::Error::other("edited draft is not a regular file"));
    }
    edited_file.take(LIMIT + 1).read_to_end(&mut edited)?;
    if edited.len() as u64 > LIMIT
        || !std::str::from_utf8(&edited).is_ok_and(|text| {
            text.chars()
                .all(|ch| !ch.is_control() || matches!(ch, '\n' | '\t'))
        })
    {
        return Err(io::Error::other("edited draft contains unsupported text"));
    }
    if edited.last() == Some(&b'\n') {
        edited.pop();
    }
    Ok(Some(edited))
}

struct SearchExit<'a> {
    selected: Option<(&'a str, usize)>,
    next: Key,
}

fn search_history<'a>(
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

fn read_escape(input: &mut impl BufRead) -> io::Result<Key> {
    match read_key_byte(input)? {
        Some(b'[' | b'O') => {}
        Some(b'b' | b'B') => return Ok(Key::PreviousWord),
        Some(b'f' | b'F') => return Ok(Key::NextWord),
        Some(b'd' | b'D') => return Ok(Key::KillWord),
        Some(8 | 127) => return Ok(Key::BackwardKillWord),
        Some(b'y' | b'Y') => return Ok(Key::YankPop),
        Some(b'.') => return Ok(Key::LastArgument),
        _ => return Ok(Key::Ignored),
    }
    let mut sequence = [0; 16];
    for index in 0..sequence.len() {
        let Some(byte) = read_key_byte(input)? else {
            return Ok(Key::Ignored);
        };
        sequence[index] = byte;
        if (0x40..=0x7e).contains(&byte) {
            return Ok(match &sequence[..=index] {
                b"A" => Key::Up,
                b"B" => Key::Down,
                b"C" => Key::Right,
                b"D" => Key::Left,
                b"H" | b"1~" => Key::Home,
                b"F" | b"4~" => Key::End,
                b"200~" => Key::Paste,
                b"3~" => Key::Delete,
                b"Z" => Key::BackTab,
                _ => Key::Ignored,
            });
        }
    }
    Ok(Key::Ignored)
}

enum Paste {
    Text(Vec<u8>),
    Rejected,
    End,
}

fn read_paste(input: &mut impl BufRead) -> io::Result<Paste> {
    const END: &[u8] = b"\x1b[201~";
    const LIMIT: usize = 64 * 1024;
    let mut bytes = Vec::new();
    let mut matched = 0;
    let mut rejected = false;
    while let Some(byte) = read_key_byte(input)? {
        if !rejected {
            if bytes.len() == LIMIT + END.len() {
                rejected = true;
            } else {
                bytes.push(byte);
            }
        }
        if byte == END[matched] {
            matched += 1;
        } else {
            matched = usize::from(byte == END[0]);
        }
        if matched == END.len() {
            if rejected {
                return Ok(Paste::Rejected);
            }
            bytes.truncate(bytes.len() - END.len());
            let Ok(text) = String::from_utf8(bytes) else {
                return Ok(Paste::Rejected);
            };
            if text
                .chars()
                .any(|ch| ch.is_control() && !matches!(ch, '\r' | '\n' | '\t'))
            {
                return Ok(Paste::Rejected);
            }
            return Ok(Paste::Text(
                text.replace("\r\n", "\n").replace('\r', "\n").into_bytes(),
            ));
        }
    }
    Ok(Paste::End)
}

fn previous_char(line: &[u8], cursor: usize) -> usize {
    let mut index = cursor.saturating_sub(1);
    while index > 0 && line[index] & 0xc0 == 0x80 {
        index -= 1;
    }
    index
}

fn next_char(line: &[u8], cursor: usize) -> usize {
    let mut index = (cursor + 1).min(line.len());
    while index < line.len() && line[index] & 0xc0 == 0x80 {
        index += 1;
    }
    index
}

fn is_word_char(bytes: &[u8]) -> bool {
    std::str::from_utf8(bytes)
        .ok()
        .and_then(|text| text.chars().next())
        .is_some_and(char::is_alphanumeric)
}

fn previous_word(line: &[u8], mut cursor: usize) -> usize {
    for word in [false, true] {
        while cursor > 0 {
            let start = previous_char(line, cursor);
            if is_word_char(&line[start..cursor]) != word {
                break;
            }
            cursor = start;
        }
    }
    cursor
}

fn next_word(line: &[u8], mut cursor: usize) -> usize {
    for word in [false, true] {
        while cursor < line.len() {
            let end = next_char(line, cursor);
            if is_word_char(&line[cursor..end]) != word {
                break;
            }
            cursor = end;
        }
    }
    cursor
}

fn display(bytes: &[u8]) -> String {
    visible_text(bytes, false)
}

fn display_draft(bytes: &[u8]) -> String {
    visible_text(bytes, true)
}

fn visible_text(bytes: &[u8], keep_newlines: bool) -> String {
    let mut visible = String::new();
    for ch in String::from_utf8_lossy(bytes).chars() {
        if ch.is_control() && !(keep_newlines && ch == '\n') {
            visible.extend(ch.escape_default());
        } else {
            visible.push(ch);
        }
    }
    visible
}

// A bounded poll while a trap or job is active avoids the race between
// checking the pending flags and blocking on the terminal. No signal handler
// runs shell code, and the idle path without traps or jobs still blocks.
pub(super) fn wait_for_input(shell: &mut Invocation<'_>) -> io::Result<bool> {
    loop {
        if crate::traps::pending().is_some() || crate::traps::editor_interrupt_pending() {
            return Ok(true);
        }
        let jobs = shell
            .foreground
            .as_mut()
            .filter(|jobs| jobs.has_live_jobs());
        if jobs.is_none() && !shell.watches_input_signals() && !crate::traps::editing() {
            return Ok(false);
        }
        let mut fd = libc::pollfd {
            fd: TTY,
            events: libc::POLLIN,
            revents: 0,
        };
        match unsafe { libc::poll(&mut fd, 1, 100) } {
            0 => {
                if let Some(jobs) = &mut shell.foreground {
                    jobs.notify(shell.options.notify && shell.options.monitor.unwrap_or(false))?;
                }
            }
            -1 if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted => continue,
            -1 => return Err(io::Error::last_os_error()),
            _ => {
                return Ok(
                    crate::traps::pending().is_some() || crate::traps::editor_interrupt_pending()
                );
            }
        }
    }
}

// Preserve the input failure across the editor's other fallible I/O.
#[derive(Debug)]
pub(super) struct CommandReadError(io::Error);

impl std::fmt::Display for CommandReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl std::error::Error for CommandReadError {}

pub(super) fn read_key_byte(input: &mut impl BufRead) -> io::Result<Option<u8>> {
    let mut byte = [0];
    loop {
        match input.read(&mut byte) {
            Ok(0) => return Ok(None),
            Ok(_) => return Ok(Some(byte[0])),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(io::Error::new(error.kind(), CommandReadError(error))),
        }
    }
}
