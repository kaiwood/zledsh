use std::{collections::HashMap, iter::Peekable, str::Chars};

use super::{
    HereDocument, ParseContinuation, ParseError, ParseResult, blank, skip_space, take_head,
};
use crate::locale::{Locale, SourceEncoding};

#[derive(Clone)]
pub(super) struct PendingHere {
    pub(super) delimiter: String,
    pub(super) strip_tabs: bool,
    pub(super) document: HereDocument,
}

#[derive(Clone)]
pub(super) struct Source<'a> {
    pub(super) text: &'a str,
    pub(super) continuation: Option<&'a ParseContinuation>,
    chars: Peekable<Chars<'a>>,
    pub(super) offset: usize,
    pub(super) physical_offset: usize,
    pub(super) line: usize,
    pub(super) function_base: usize,
    pub(super) more_input: bool,
    pub(super) encoding: SourceEncoding,
    pub(super) character_locale: Option<&'a Locale>,
    next_frame: usize,
    pub(super) aliases: Option<&'a HashMap<String, String>>,
    replacements: Vec<Replacement<'a>>,
    pub(super) alias_next: bool,
    pub(super) substitutions: Option<usize>,
    pub(super) pending_here: Vec<PendingHere>,
}

#[derive(Clone)]
struct Replacement<'a> {
    id: usize,
    name: &'a str,
    chars: Peekable<Chars<'a>>,
    separator: bool,
    trailing_blank: bool,
}

impl<'a> Source<'a> {
    pub(super) fn new(source: &'a str, substitutions: Option<usize>) -> Self {
        Self {
            text: source,
            continuation: None,
            chars: source.chars().peekable(),
            offset: 0,
            physical_offset: 0,
            line: 1,
            function_base: 0,
            more_input: false,
            encoding: Default::default(),
            character_locale: None,
            next_frame: 0,
            aliases: None,
            replacements: Vec::new(),
            alias_next: false,
            substitutions,
            pending_here: Vec::new(),
        }
    }

    pub(super) fn resume_physical(&mut self, offset: usize, line: usize) {
        debug_assert!(!self.has_expanded_aliases());
        self.chars = self.text[offset..].chars().peekable();
        self.offset = offset;
        self.physical_offset = offset;
        self.line = line;
    }

    pub(super) fn has_expanded_aliases(&self) -> bool {
        self.next_frame != 0
    }

    pub(super) fn substitution_source_len(&self, start: &Self) -> ParseResult<usize> {
        if self
            .replacements
            .last()
            .is_some_and(|frame| frame.id >= start.next_frame)
        {
            return Err("command substitution cannot end inside an alias replacement".into());
        }
        // Capture the input as it existed on entry, not replacement text inserted
        // during this scan. The worker evaluates aliases in its own environment.
        let remaining_bytes = |frame: &Replacement<'_>| {
            frame.chars.clone().map(char::len_utf8).sum::<usize>() + usize::from(frame.separator)
        };
        let mut remaining = self.physical_offset - start.physical_offset;
        for before in &start.replacements {
            let after = self.replacements.iter().find(|frame| frame.id == before.id);
            remaining += remaining_bytes(before) - after.map_or(0, remaining_bytes);
        }
        Ok(remaining)
    }

    pub(super) fn peek(&mut self) -> Option<&char> {
        while self
            .replacements
            .last_mut()
            .is_some_and(|frame| frame.chars.peek().is_none() && !frame.separator)
        {
            self.alias_next |= self.replacements.pop().unwrap().trailing_blank;
        }
        match self.replacements.last_mut() {
            Some(frame) => frame.chars.peek().or(Some(&' ')),
            None => self.chars.peek(),
        }
    }

    pub(super) fn next_if(&mut self, test: impl FnOnce(&char) -> bool) -> Option<char> {
        let ch = *self.peek().filter(|ch| test(ch))?;
        if let Some(frame) = self.replacements.last_mut() {
            if frame.chars.next().is_none() {
                frame.separator = false;
            }
        } else {
            self.chars.next();
            self.physical_offset += ch.len_utf8();
            self.line += usize::from(ch == '\n');
        }
        let encoded = self.encoding.transports_bytes();
        if !(blank(ch, encoded) || encoded && SourceEncoding::trail_marker(ch)) {
            self.alias_next = false;
        }
        self.offset += ch.len_utf8();
        Some(ch)
    }

    pub(super) fn expand_aliases(&mut self, command_position: bool) -> ParseResult<()> {
        let Some(aliases) = self.aliases else {
            return Ok(());
        };
        loop {
            skip_space(self)?;
            if !command_position && !std::mem::take(&mut self.alias_next) {
                return Ok(());
            }
            let mut after = self.clone();
            let name = take_head(&mut after)?;
            if name.is_empty()
                || after.peek() == Some(&'(')
                || !name
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || "_-.!%,@".contains(ch))
                || matches!(
                    name.as_str(),
                    "!" | "if"
                        | "then"
                        | "elif"
                        | "else"
                        | "fi"
                        | "for"
                        | "while"
                        | "until"
                        | "do"
                        | "done"
                        | "case"
                        | "esac"
                        | "in"
                )
            {
                return Ok(());
            }
            let Some((name, text)) = aliases.get_key_value(&name) else {
                return Ok(());
            };
            if self.replacements.iter().any(|frame| frame.name == name) {
                return Ok(());
            }
            if self.replacements.len() >= 64 {
                return Err("alias substitution nested too deeply".into());
            }
            *self = after;
            self.replacements.push(Replacement {
                id: self.next_frame,
                name,
                chars: text.chars().peekable(),
                separator: true,
                trailing_blank: text
                    .chars()
                    .rev()
                    .find(|&ch| {
                        !self.encoding.transports_bytes() || !SourceEncoding::trail_marker(ch)
                    })
                    .is_some_and(|ch| blank(ch, self.encoding.transports_bytes())),
            });
            self.next_frame += 1;
            // The first word of an argument-position replacement is eligible too.
            self.alias_next = true;
        }
    }

    pub(super) fn next_if_eq(&mut self, expected: &char) -> Option<char> {
        self.next_if(|ch| ch == expected)
    }

    pub(super) fn read_here_documents(&mut self) -> ParseResult<()> {
        // Newlines end the command header. The queued bodies are data, not tokens.
        for pending in std::mem::take(&mut self.pending_here) {
            let body = pending.read(self)?;
            *pending.document.text.borrow_mut() = body;
        }
        Ok(())
    }

    fn physical_line(&mut self) -> Option<String> {
        self.peek()?;
        let mut line = String::new();
        for ch in self.by_ref() {
            line.push(ch);
            if ch == '\n' {
                break;
            }
        }
        Some(line)
    }

    pub(super) fn require_here_documents(&self) -> ParseResult<()> {
        if self.pending_here.is_empty() {
            Ok(())
        } else {
            Err(ParseError::Incomplete("expected here-document body"))
        }
    }
}

impl PendingHere {
    fn read(&self, source: &mut Source<'_>) -> ParseResult<String> {
        let mut body = String::new();
        let mut line = String::new();
        while let Some(physical) = source.physical_line() {
            if self.document.expand {
                if let Some(text) = physical.strip_suffix('\n') {
                    let slashes = text.bytes().rev().take_while(|&byte| byte == b'\\').count();
                    if slashes % 2 != 0 {
                        line.push_str(&text[..text.len() - 1]);
                        continue;
                    }
                }
            }
            line.push_str(&physical);
            let text = if self.strip_tabs {
                line.trim_start_matches('\t')
            } else {
                &line
            };
            if text.strip_suffix('\n').unwrap_or(text) == self.delimiter {
                return Ok(body);
            }
            body.push_str(text);
            line.clear();
        }
        Err(ParseError::Incomplete("missing here-document delimiter"))
    }
}

impl Iterator for Source<'_> {
    type Item = char;

    fn next(&mut self) -> Option<char> {
        self.next_if(|_| true)
    }
}
