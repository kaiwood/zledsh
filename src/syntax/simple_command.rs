use std::rc::Rc;

#[cfg(any(target_os = "macos", target_os = "linux"))]
use super::skip_newlines;
use super::source::{PendingHere, Source};
use super::words::{dollar_quoted, single_quoted, word};
use super::{
    Command, HereDocument, ParseError, ParseResult, Redirect, RedirectKind, boundary,
    decode_dollar_quote, head, is_reserved_word, push_named_control, skip_blanks,
    skip_continuations, skip_space,
};

#[cfg(any(target_os = "macos", target_os = "linux"))]
pub(crate) fn last_argument(source: &str) -> Option<&str> {
    let mut input = Source::new(source, Some(0));
    let (_, argument) = simple_command_with_last(&mut input).ok()?;
    skip_newlines(&mut input).ok()?;
    if input.peek().is_some() || input.require_here_documents().is_err() {
        return None;
    }
    argument.map(|range| &source[range])
}

pub(super) fn simple_command(input: &mut Source<'_>) -> ParseResult<Command> {
    simple_command_with_last(input).map(|(command, _)| command)
}

fn simple_command_with_last(
    input: &mut Source<'_>,
) -> ParseResult<(Command, Option<std::ops::Range<usize>>)> {
    let mut command = Command::default();
    let mut has_name = false;
    let mut last = None;
    loop {
        input.expand_aliases(!has_name)?;
        skip_space(input)?;
        let Some(&next) = input.peek() else {
            break;
        };
        if matches!(next, '\n' | ';' | '&' | '|' | ')') {
            break;
        }
        if let Some(redirect) = redirect(input)? {
            command.redirects.push(redirect);
        } else {
            // Rule 7a applies before any prefix; cmd_word uses rule 7b.
            if command.words.is_empty() && command.redirects.is_empty() {
                let name = head(input)?;
                if is_reserved_word(&name)
                    || matches!(name.as_str(), "select" | "function" | "time")
                {
                    return Err(ParseError::Invalid(format!(
                        "unexpected or unsupported shell keyword: {name}"
                    )));
                }
            }
            let start = input.offset;
            let word = word(input)?;
            if has_name {
                last = Some(start..input.offset);
            } else if !word.assignment {
                has_name = true;
            }
            command.words.push(word);
        }
    }
    if command.words.is_empty() && command.redirects.is_empty() {
        return if input.peek().is_none() {
            Err(ParseError::Incomplete("missing pipeline command"))
        } else {
            Err("missing pipeline command or unexpected separator".into())
        };
    }
    Ok((command, last))
}

pub(super) fn redirect(input: &mut Source<'_>) -> ParseResult<Option<Redirect>> {
    let mut ahead = input.clone();
    let mut digits = String::new();
    while let Some(digit) = ahead.next_if(char::is_ascii_digit) {
        digits.push(digit);
        skip_continuations(&mut ahead)?;
    }
    let operator = match ahead.next() {
        Some(operator @ ('<' | '>')) => operator,
        _ => return Ok(None),
    };
    let fd = if digits.is_empty() {
        usize::from(operator == '>')
    } else {
        descriptor_number(&digits).ok_or("only descriptors 0 through 9 are supported")?
    };
    skip_continuations(&mut ahead)?;
    let kind = if operator == '<' {
        if ahead.next_if_eq(&'<').is_some() {
            skip_continuations(&mut ahead)?;
            if ahead.next_if_eq(&'<').is_some() {
                skip_blanks(&mut ahead)?;
                if matches!(ahead.peek(), None | Some('#')) {
                    return Err("missing here-string word".into());
                }
                let word = word(&mut ahead)?;
                *input = ahead;
                return Ok(Some(Redirect::HereString { fd, word }));
            }
            let strip_tabs = ahead.next_if_eq(&'-').is_some();
            skip_blanks(&mut ahead)?;
            let (delimiter, expand) = here_delimiter(&mut ahead)?;
            let document = HereDocument {
                text: Rc::default(),
                expand,
            };
            ahead.pending_here.push(PendingHere {
                delimiter,
                strip_tabs,
                document: document.clone(),
            });
            *input = ahead;
            return Ok(Some(Redirect::Here { fd, document }));
        }
        match ahead.next_if(|ch| matches!(ch, '>' | '&')) {
            Some('>') => RedirectKind::ReadWrite,
            Some('&') => RedirectKind::DuplicateInput,
            _ => RedirectKind::Read,
        }
    } else {
        match ahead.next_if(|ch| matches!(ch, '&' | '>' | '|')) {
            Some('&') => RedirectKind::DuplicateOutput,
            Some('>') => RedirectKind::Append,
            Some('|') => RedirectKind::ForceWrite,
            _ => RedirectKind::Write,
        }
    };
    skip_blanks(&mut ahead)?;
    if matches!(ahead.peek(), None | Some('#')) {
        return Err("missing redirection target".into());
    }
    let target = word(&mut ahead)?;
    *input = ahead;
    Ok(Some(Redirect::File { fd, target, kind }))
}

pub(crate) fn descriptor_number(text: &str) -> Option<usize> {
    if !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok().filter(|&fd| fd < crate::SHELL_FDS)
}

// Parse the delimiter literally: quote removal, but no word expansion.
fn here_delimiter(input: &mut Source<'_>) -> ParseResult<(String, bool)> {
    let encoded = input.encoding.transports_bytes();
    let mut text = String::new();
    let mut quoted = false;
    loop {
        skip_continuations(input)?;
        let Some(ch) = input.next_if(|&ch| !boundary(ch, encoded) && ch != '(') else {
            break;
        };
        if ch == '$' {
            skip_continuations(input)?;
        }
        match ch {
            '\'' => {
                quoted = true;
                text.push_str(&single_quoted(input)?);
            }
            '"' => {
                quoted = true;
                loop {
                    match input.next() {
                        Some('"') => break,
                        Some('\\') => {
                            match input.next_if(|ch| matches!(ch, '$' | '`' | '"' | '\\' | '\n')) {
                                Some('\n') => {}
                                Some(ch) => text.push(ch),
                                None => text.push('\\'),
                            }
                        }
                        Some(ch) => text.push(ch),
                        None => {
                            return Err(ParseError::Incomplete(
                                "unclosed here-document delimiter quote",
                            ));
                        }
                    }
                }
            }
            '\\' => match input.next() {
                Some(ch) => {
                    quoted = true;
                    text.push(ch);
                }
                None => {
                    return Err(ParseError::Incomplete(
                        "trailing backslash in here-document delimiter",
                    ));
                }
            },
            '$' if input.next_if_eq(&'\'').is_some() => {
                quoted = true;
                let raw = dollar_quoted(input)?;
                let bytes = decode_dollar_quote(&raw, &input.encoding, |control, result| {
                    push_named_control(input.character_locale, control, result)
                })?;
                let delimiter = input
                    .encoding
                    .encode(&bytes)
                    .map_err(|_| "dollar-single quote result is not UTF-8")?;
                text.push_str(&delimiter);
            }
            '#' if text.is_empty() && !quoted => break,
            ch => text.push(ch),
        }
    }
    if text.is_empty() && !quoted {
        return Err("missing here-document delimiter".into());
    }
    Ok((text, !quoted))
}
