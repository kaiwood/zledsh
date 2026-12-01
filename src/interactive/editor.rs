mod completion_menu;
mod completions;
mod draft;
mod external_edit;
mod history_search;
mod input_sequences;
mod vi;

use self::completions::{CompletionCycle, vi_pathnames};
use self::draft::{Draft, next_char, previous_char};
use self::external_edit::edit_draft;
use self::history_search::{ViSearchInput, search_history, vi_search, vi_search_input};
use self::input_sequences::{Paste, read_escape, read_paste, read_vi_escape};

use std::collections::VecDeque;
use std::io::{self, BufRead, Write};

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
    let mut history_index = None;
    let mut saved_draft = (Vec::new(), 0);
    let mut completion: Option<CompletionCycle> = None;
    echo.write_all(display_draft(draft.as_bytes()).as_bytes())?;
    echo.flush()?;
    let mut draft = Draft::new(draft.into_bytes());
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
            let mut screen = completion_menu::Screen::new(
                input_prompt,
                &display_draft(&draft.line[..draft.cursor]),
            );
            let locale = shell.matching_locale();
            let action = || mode.key(key, &mut draft.line, &mut draft.cursor, vi_session, cooked);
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
                    if vi_pathnames(
                        shell,
                        mode,
                        op,
                        &mut draft.line,
                        &mut draft.cursor,
                        echo,
                        &mut screen,
                    )? {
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
                            h.entries().nth(h.numbered(number)?).map(<[u8]>::to_vec)
                        });
                        if selected.is_none() {
                            echo.write_all(b"\x07")?;
                            echo.flush()?;
                            continue;
                        }
                    }
                    screen.draw(echo, &draft.line, draft.line.len(), None)?;
                    echo.write_all(b"\x1b[?2004l\n")?;
                    echo.flush()?;
                    set_attributes(cooked)?;
                    let edited =
                        edit_draft(shell, selected.as_deref().unwrap_or(&draft.line), true);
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
                    screen.draw(echo, &draft.line, draft.cursor, None)?;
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
                        let word = history.entries().next_back().and_then(|s| {
                            let mut words = s
                                .split(u8::is_ascii_whitespace)
                                .filter(|word| !word.is_empty());
                            match count {
                                Some(count) => words.nth(count - 1),
                                None => words.next_back(),
                            }
                        });
                        if let Some(word) = word {
                            let at = next_char(&draft.line, draft.cursor);
                            mode.insert(
                                &mut draft.line,
                                &mut draft.cursor,
                                at..at,
                                &[b" ", word].concat(),
                            );
                            screen.draw(echo, &draft.line, draft.cursor, None)?;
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
                            saved_draft = (draft.line.clone(), draft.cursor);
                        }
                        if target != at {
                            history_index = (target < len).then_some(target);
                            (draft.line, draft.cursor) = history
                                .entries()
                                .nth(target)
                                .map_or_else(|| saved_draft.clone(), |s| (s.to_vec(), 0));
                            mode.copied();
                        }
                    } else {
                        bell = true;
                    }
                    if bell {
                        echo.write_all(b"\x07")?;
                    }
                    screen.draw(echo, &draft.line, draft.cursor, None)?;
                    echo.flush()?;
                    continue;
                }
            };
            if key == Key::Ignored {
                continue;
            }
            // vi moved the buffer before dispatching the redraw or submission.
            if key == Key::ViSubmit {
                screen.draw(echo, &draft.line, draft.line.len(), None)?;
                draft.line.push(b'\n');
                return String::from_utf8(draft.line)
                    .map(Line::Submitted)
                    .map_err(io::Error::other);
            }
            if matches!(key, Key::ViRedraw) {
                screen.draw(echo, &draft.line, draft.cursor, None)?;
                echo.flush()?;
                continue;
            }
        }
        draft.prepare_key(key.edits_draft());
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
            completion_menu::Screen::new(input_prompt, &display_draft(&draft.line[..draft.cursor]))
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
                draft.line = text.to_vec();
                draft.cursor = position;
                history_index = None;
            }
            completion_menu::Screen::new(input_prompt, "")
                .at_start()
                .draw(echo, &draft.line, draft.cursor, None)?;
            echo.flush()?;
            key = result.next;
        }
        if let Key::Byte(byte @ (b' '..=b'~' | 128..=255))
        | Key::Literal(byte @ (b' '..=b'~' | 128..=255)) = key
        {
            if draft.cursor == draft.line.len() {
                draft.line.push(byte);
                draft.cursor += 1;
                echo.write_all(&[byte])?;
                echo.flush()?;
                continue;
            }
        }
        let mut screen =
            completion_menu::Screen::new(input_prompt, &display_draft(&draft.line[..draft.cursor]));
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
                if draft.cursor != draft.line.len() {
                    screen.draw(echo, &draft.line, draft.line.len(), None)?;
                }
                draft.line.push(b'\n');
                return String::from_utf8(draft.line)
                    .map(Line::Submitted)
                    .map_err(io::Error::other);
            }
            Key::Byte(3) | Key::Interrupt => {
                if draft.cursor != draft.line.len() {
                    screen.draw(echo, &draft.line, draft.line.len(), None)?;
                }
                return Ok(Line::Cancelled);
            }
            Key::ViEof => return Ok(Line::EofKey),
            Key::ViRedraw => {}
            Key::Byte(4) if draft.line.is_empty() => return Ok(Line::EofKey),
            Key::Byte(4) | Key::Delete if draft.cursor < draft.line.len() => {
                draft.delete_forward();
            }
            Key::Byte(8 | 127) if draft.cursor > 0 => {
                draft.backspace();
            }
            Key::Byte(11) if draft.cursor < draft.line.len() => {
                // At an embedded newline, delete it to join the two lines.
                let end = draft.line[draft.cursor..]
                    .iter()
                    .position(|&byte| byte == b'\n')
                    .map_or(draft.line.len(), |offset| draft.cursor + offset.max(1));
                consecutive_cut = cut(
                    &mut draft.line,
                    draft.cursor..end,
                    kills.as_deref_mut(),
                    previous_cut,
                    false,
                );
            }
            Key::ClearLine => {
                draft.line.clear();
                draft.cursor = 0;
            }
            Key::Literal(byte) if byte != 0 => {
                draft.insert_byte(byte);
            }
            Key::Bell => echo.write_all(b"\x07")?,
            Key::Byte(31) => {
                if !draft.undo() {
                    continue;
                }
                history_index = None;
            }
            Key::Byte(12) => {
                echo.write_all(b"\x1b[H\x1b[2J")?;
                echo.write_all(header.as_bytes())?;
                screen = screen.at_start();
            }
            Key::Byte(21) => {
                consecutive_cut = cut(
                    &mut draft.line,
                    0..draft.cursor,
                    kills.as_deref_mut(),
                    previous_cut,
                    true,
                );
                draft.cursor = 0;
            }
            Key::Byte(23) => {
                let end = draft.cursor;
                while draft.cursor > 0 && draft.line[draft.cursor - 1].is_ascii_whitespace() {
                    draft.cursor -= 1;
                }
                while draft.cursor > 0 && !draft.line[draft.cursor - 1].is_ascii_whitespace() {
                    draft.cursor -= 1;
                }
                consecutive_cut = cut(
                    &mut draft.line,
                    draft.cursor..end,
                    kills.as_deref_mut(),
                    previous_cut,
                    true,
                );
            }
            Key::KillWord | Key::BackwardKillWord => {
                let backward = key == Key::BackwardKillWord;
                let range = if backward {
                    let start = previous_word(&draft.line, draft.cursor);
                    let range = start..draft.cursor;
                    draft.cursor = start;
                    range
                } else {
                    draft.cursor..next_word(&draft.line, draft.cursor)
                };
                consecutive_cut = cut(
                    &mut draft.line,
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
                    (start, draft.cursor, (index + 1) % kills.entries.len())
                } else {
                    (draft.cursor, draft.cursor, 0)
                };
                let Some(text) = kills.entry(index) else {
                    continue;
                };
                draft.line.splice(start..end, text.iter().copied());
                draft.cursor = start + text.len();
                yank = Some((start, index));
            }
            Key::Byte(1) | Key::Home => draft.cursor = 0,
            Key::Byte(5) | Key::End => draft.cursor = draft.line.len(),
            Key::Byte(2) | Key::Left => draft.cursor = previous_char(&draft.line, draft.cursor),
            Key::Byte(6) | Key::Right => draft.cursor = next_char(&draft.line, draft.cursor),
            Key::PreviousWord => draft.cursor = previous_word(&draft.line, draft.cursor),
            Key::NextWord => draft.cursor = next_word(&draft.line, draft.cursor),
            Key::Paste => match read_paste(input)? {
                Paste::Text(bytes) => draft.insert_bytes(&bytes),
                Paste::Rejected => echo.write_all(b"\x07")?,
                Paste::End => return Ok(Line::End),
            },
            Key::Byte(b'\t') | Key::BackTab
                if primary
                    && (draft.cursor == draft.line.len()
                        || draft.line[draft.cursor].is_ascii_whitespace()) =>
            {
                if let Some(cycle) = &mut completion {
                    draft.cursor =
                        cycle.advance(&mut draft.line, draft.cursor, key == Key::BackTab);
                    cycle.menu_offset = screen.draw(
                        echo,
                        &draft.line,
                        draft.cursor,
                        Some((&cycle.matches, cycle.selected)),
                    )?;
                    echo.flush()?;
                    continue;
                } else {
                    let at_end = draft.cursor == draft.line.len();
                    let expand_globs = key != Key::BackTab
                        && (at_end || matches!(draft.line[draft.cursor], b' ' | b'\t' | b'\n'));
                    let prefix = &draft.line[..draft.cursor];
                    // Leave assistant markers in the draft, but out of shell completion.
                    let offset = if shell.options.plainprompt {
                        0
                    } else if prefix.starts_with(b"??") {
                        2
                    } else {
                        usize::from(prefix.starts_with(b"?"))
                    };
                    let Ok(prefix) = std::str::from_utf8(&prefix[offset..]) else {
                        continue;
                    };
                    let matches = match completion::complete(prefix, at_end, expand_globs, shell) {
                        Some(completion::Completion::Prefix(matches)) => matches,
                        Some(completion::Completion::Glob { start, replacement }) => {
                            let start = offset + start;
                            draft.line.splice(start..draft.cursor, replacement.bytes());
                            draft.cursor = start + replacement.len();
                            screen.draw(echo, &draft.line, draft.cursor, None)?;
                            echo.flush()?;
                            continue;
                        }
                        None => continue,
                    };
                    let mut suffix = matches.extension(None);
                    if draft.cursor < draft.line.len() && suffix.ends_with(' ') {
                        suffix.pop();
                    }
                    let anchor = draft.cursor;
                    draft
                        .line
                        .splice(draft.cursor..draft.cursor, suffix.bytes());
                    draft.cursor += suffix.len();
                    if matches.len() > 1 {
                        let menu_offset =
                            screen.draw(echo, &draft.line, draft.cursor, Some((&matches, None)))?;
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
                if draft.cursor != draft.line.len() {
                    screen.draw(echo, &draft.line, draft.line.len(), None)?;
                }
                echo.write_all(b"\x1b[?2004l\n")?;
                echo.flush()?;
                set_attributes(cooked)?;
                let edited = edit_draft(shell, &draft.line, false);
                set_attributes(raw)?;
                match edited {
                    Ok(Some(text)) => {
                        draft.line = text;
                        draft.cursor = draft.line.len();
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
                    .and_then(|text| std::str::from_utf8(text).ok())
                    .and_then(syntax::last_argument)
                else {
                    continue;
                };
                draft.line.splice(draft.cursor..draft.cursor, word.bytes());
                draft.cursor += word.len();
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
                    saved_draft = (draft.line.clone(), draft.cursor);
                }
                let matches_prefix =
                    |text: &[u8]| !prefix_only || text.starts_with(&saved_draft.0[..saved_draft.1]);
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
                draft.clear_undo();
                (draft.line, draft.cursor) = history_index
                    .and_then(|index| history.entries().nth(index))
                    .map_or_else(|| saved_draft.clone(), |text| (text.to_vec(), text.len()));
            }
            Key::Byte(byte @ (b' '..=b'~' | 128..=255 | b'\t')) => {
                draft.insert_byte(byte);
            }
            _ => continue,
        }
        if vi.as_ref().is_some_and(|mode| mode.command) && draft.cursor == draft.line.len() {
            draft.cursor = previous_char(&draft.line, draft.cursor);
        }
        screen.draw(echo, &draft.line, draft.cursor, None)?;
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
