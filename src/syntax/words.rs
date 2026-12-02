use super::source::Source;
use super::{
    ArrayIndex, ParameterOperator, ParseError, ParseResult, Part, Substring, SubstringTarget, Word,
    WordPart, boundary, file_substitution_target, list, logical_sequence, skip_continuations,
};
use crate::locale::{Locale, SourceEncoding};

pub(super) fn word(input: &mut Source<'_>) -> ParseResult<Word> {
    let encoded = input.encoding.transports_bytes();
    let mut ahead = input.clone();
    let assignment = continued_name(&mut ahead)?.is_some() && ahead.next_if_eq(&'=').is_some();
    let mut word = Word {
        assignment,
        bare: true,
        ..Word::default()
    };
    let mut started = false;
    let mut assignment_prefix = false;
    loop {
        skip_continuations(input)?;
        let Some(&ch) = input.peek() else { break };
        if boundary(ch, encoded) {
            break;
        }
        input.next();
        let after_assignment_separator = assignment
            && (input.offset == ahead.offset || (input.offset > ahead.offset && ch == ':'));
        let tilde_position = !started || assignment_prefix;
        let assignment_only = started;
        assignment_prefix = after_assignment_separator;
        if ch == '$' {
            skip_continuations(input)?;
        }
        word.bare &= !matches!(ch, '\'' | '"' | '\\');
        match ch {
            '\'' => word.push(Part::Literal(single_quoted(input)?), true),
            '"' => double_quoted(input, &mut word)?,
            '\\' => match input.next() {
                Some(ch) => escaped_character(input, &mut word, ch),
                None => return Err("trailing backslash".into()),
            },
            '$' if input.next_if_eq(&'\'').is_some() => {
                word.bare = false;
                word.push(Part::DollarQuoted(dollar_quoted(input)?), true);
            }
            '$' => parameter_at(input, &mut word, false)?,
            '[' if !started && input.peek().is_none_or(|&ch| boundary(ch, encoded)) => {
                literal(&mut word, ch, false)
            }
            '~' if tilde_position => {
                if !tilde(input, &mut word, assignment_only, |ch| {
                    boundary(ch, encoded)
                })? {
                    literal(&mut word, ch, false);
                }
            }
            '(' if word.assignment => return Err("array literals are not supported".into()),
            '`' => backquoted(input, &mut word, false)?,
            '<' | '(' => {
                return Err(ParseError::Invalid(format!(
                    "unsupported unquoted syntax: {ch}"
                )));
            }
            _ => literal(&mut word, ch, false),
        }
        started = true;
    }
    if !started && word.parts.is_empty() {
        return Err("expected a word".into());
    }
    Ok(word)
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
pub(crate) fn editor_word(
    text: &str,
    encoding: SourceEncoding,
    character_locale: Option<&Locale>,
) -> ParseResult<Word> {
    let mut source = Source::new(text, None);
    source.encoding = encoding;
    source.character_locale = character_locale;
    let word = word(&mut source)?;
    if source.peek().is_some() {
        return Err("expected one shell word".into());
    }
    Ok(word)
}

fn tilde(
    input: &mut Source<'_>,
    word: &mut Word,
    assignment_only: bool,
    end: impl Fn(char) -> bool,
) -> ParseResult<bool> {
    let mut tail = input.clone();
    let mut login = String::new();
    loop {
        skip_continuations(&mut tail)?;
        let Some(&ch) = tail.peek() else { break };
        if end(ch) || ch == '/' || (assignment_only && ch == ':') {
            break;
        }
        if !ch.is_ascii_alphanumeric() && !matches!(ch, '-' | '_' | '.') {
            return Ok(false);
        }
        login.push(tail.next().unwrap());
    }
    let followed_by_slash = tail.peek() == Some(&'/');
    word.push(
        Part::Tilde {
            login,
            assignment_only,
            followed_by_slash,
        },
        true,
    );
    *input = tail;
    Ok(true)
}

pub(super) fn single_quoted(input: &mut Source<'_>) -> ParseResult<String> {
    let mut text = String::new();
    for ch in input.by_ref() {
        if ch == '\'' {
            return Ok(text);
        }
        text.push(ch);
    }
    Err(ParseError::Incomplete("unclosed single quote"))
}

pub(super) fn dollar_quoted(input: &mut Source<'_>) -> ParseResult<String> {
    let mut text = String::new();
    while let Some(ch) = input.next() {
        if ch == '\'' {
            return Ok(text);
        }
        text.push(ch);
        if ch == '\\' {
            if let Some(escaped) = input.next() {
                text.push(escaped);
            }
        }
    }
    Err(ParseError::Incomplete("unclosed dollar-single quote"))
}

pub(crate) fn push_named_control(
    locale: Option<&Locale>,
    control: u8,
    result: &mut Vec<u8>,
) -> Result<(), &'static str> {
    if let Some(locale) = locale {
        locale.push_control(control, result)
    } else {
        // The built-in fallback is the POSIX locale.
        result.push(control);
        Ok(())
    }
}

pub(crate) fn decode_dollar_quote(
    text: &str,
    encoding: &SourceEncoding,
    mut named_control: impl FnMut(u8, &mut Vec<u8>) -> Result<(), &'static str>,
) -> Result<Vec<u8>, &'static str> {
    let mut input = text.chars().peekable();
    let mut result = Vec::with_capacity(text.len());
    while let Some(ch) = input.next() {
        if ch != '\\' {
            encoding.push_decoded(&mut result, ch);
            continue;
        }
        let byte = {
            match input
                .next()
                .ok_or("incomplete dollar-single quote escape")?
            {
                ch @ ('\\' | '\'' | '"') => ch as u8,
                'a' => 7,
                'b' => 8,
                'e' => {
                    named_control(27, &mut result)?;
                    continue;
                }
                'f' => 12,
                'n' => b'\n',
                'r' => b'\r',
                't' => b'\t',
                'v' => 11,
                'c' => {
                    let control = match input.next().ok_or("missing control character")? {
                        '?' => 127,
                        '\\' if input.next_if_eq(&'\\').is_some() => 28,
                        byte @ ('@'..='_' | 'a'..='z') => byte as u8 & 31,
                        _ => return Err("invalid control character"),
                    };
                    if control == 0 {
                        break;
                    }
                    named_control(control, &mut result)?;
                    continue;
                }
                first @ ('x' | '0'..='7') => {
                    let radix = if first == 'x' { 16 } else { 8 };
                    let mut value = if radix == 8 {
                        u32::from(first as u8 - b'0')
                    } else {
                        0
                    };
                    let mut digits = 0;
                    while digits < 2 {
                        let Some(digit) = input.peek().and_then(|byte| byte.to_digit(radix)) else {
                            break;
                        };
                        input.next();
                        value = value * radix + digit;
                        digits += 1;
                    }
                    if radix == 16 && digits == 0 {
                        return Err("missing hexadecimal digit");
                    }
                    u8::try_from(value)
                        .map_err(|_| "dollar-single quote escape exceeds one byte")?
                }
                ch => {
                    result.push(b'\\');
                    encoding.push_decoded(&mut result, ch);
                    continue;
                }
            }
        };
        // Use the POSIX-permitted truncating interpretation of a NUL escape.
        if byte == 0 {
            break;
        }
        result.push(byte);
    }
    Ok(result)
}

fn double_quoted(input: &mut Source<'_>, word: &mut Word) -> ParseResult<()> {
    // Keep even an empty quoted word, but not an empty "$@".
    skip_continuations(input)?;
    if input.next_if_eq(&'"').is_some() {
        word.push(Part::Literal(String::new()), true);
        return Ok(());
    }
    while let Some(ch) = input.next() {
        match ch {
            '"' => return Ok(()),
            '$' => parameter_at(input, word, true)?,
            '`' => backquoted(input, word, true)?,
            '\\' => match input.next_if(|ch| matches!(ch, '$' | '`' | '"' | '\\' | '\n')) {
                Some('\n') => {}
                Some(escaped) => literal(word, escaped, true),
                None => literal(word, '\\', true),
            },
            _ => literal(word, ch, true),
        }
    }
    Err(ParseError::Incomplete("unclosed double quote"))
}

pub(crate) fn parameter_text(value: &str) -> Result<Word, String> {
    expansion_text(value, None, Default::default(), None)
}

pub(crate) fn here_word(
    value: &str,
    encoding: SourceEncoding,
    character_locale: Option<&Locale>,
) -> Result<Word, String> {
    expansion_text(value, Some(0), encoding, character_locale)
}

fn expansion_text(
    value: &str,
    substitutions: Option<usize>,
    encoding: SourceEncoding,
    character_locale: Option<&Locale>,
) -> Result<Word, String> {
    let mut word = Word::default();
    let mut input = Source::new(value, substitutions);
    input.encoding = encoding;
    input.character_locale = character_locale;
    while let Some(ch) = input.next() {
        match ch {
            '$' => parameter_at(&mut input, &mut word, false)
                .map_err(|error| error.message().to_owned())?,
            '`' => backquoted(&mut input, &mut word, false)
                .map_err(|error| error.message().to_owned())?,
            '\\' if input
                .peek()
                .is_some_and(|ch| matches!(ch, '$' | '`' | '\\' | '\n')) =>
            {
                if let Some(next) = input.next().filter(|ch| *ch != '\n') {
                    literal(&mut word, next, true);
                }
            }
            _ => literal(&mut word, ch, false),
        }
    }
    Ok(word)
}

fn parameter_at(input: &mut Source<'_>, word: &mut Word, quoted: bool) -> ParseResult<()> {
    if !crate::stack::available() {
        return Err(crate::stack::EXHAUSTED.into());
    }
    skip_continuations(input)?;
    let part = match input.peek() {
        Some('(') => {
            let mut arithmetic = input.clone();
            if logical_sequence(&mut arithmetic, "((")? {
                if let Some((expression, had_quote_removal)) =
                    arithmetic_expression(&mut arithmetic, true)?
                {
                    // Probe only expressions whose tokens are already known. In
                    // particular, do not reclassify a quoted substitution marker
                    // by parsing its post-quote-removal value as shell source.
                    if !had_quote_removal && rejects_arithmetic_syntax(&expression) {
                        let mut alternate = input.clone();
                        if substitution(&mut alternate, word, quoted).is_ok() {
                            *input = alternate;
                            return Ok(());
                        }
                    }
                    *input = arithmetic;
                    word.push(Part::Arithmetic(expression), quoted);
                    return Ok(());
                }
                // A single closing parenthesis followed by another token
                // cannot end an arithmetic expansion. Reparse from `$(`.
            }
            return substitution(input, word, quoted);
        }
        Some('!') => {
            input.next();
            Part::LastBackground
        }
        Some('?') => {
            input.next();
            Part::Status
        }
        Some('0') => {
            input.next();
            Part::Name
        }
        Some('$') => {
            input.next();
            Part::UnbracedPid
        }
        Some(ch) if matches!(ch, '#' | '-') || ch.is_ascii_digit() => Part::Variable {
            name: input.next().unwrap().to_string(),
            default: None,
            if_empty: false,
            operator: ParameterOperator::Default,
        },
        Some('@' | '*') => Part::Positional {
            star: input.next() == Some('*'),
        },
        Some('{') => {
            input.next();
            skip_continuations(input)?;
            if let Some(symbol) = input.next_if(|ch| matches!(ch, '@' | '*')) {
                skip_continuations(input)?;
                let star = symbol == '*';
                let part = if input.next_if_eq(&':').is_some() {
                    substring(input, SubstringTarget::Positional { star })?
                } else {
                    input
                        .next_if_eq(&'}')
                        .ok_or("unsupported braced parameter operator")?;
                    Part::Positional { star }
                };
                word.push(part, quoted);
                return Ok(());
            }
            if input.peek() == Some(&'#') {
                let mut length = input.clone();
                length.next();
                skip_continuations(&mut length)?;
                // `${#p}` needs a closing brace immediately after p. Otherwise
                // the hash can be the parameter in a modification such as `${#:-x}`.
                let name = parameter_name(&mut length)?;
                if let Some(name) = name.filter(|_| length.next_if_eq(&'}').is_some()) {
                    *input = length;
                    word.push(Part::Length(name), quoted);
                    return Ok(());
                }
            }
            let name = parameter_name(input)?.ok_or("unsupported braced parameter")?;
            if input.next_if_eq(&'[').is_some() {
                skip_continuations(input)?;
                let index = if let Some(symbol) = input.next_if(|ch| matches!(ch, '@' | '*')) {
                    ArrayIndex::All {
                        star: symbol == '*',
                    }
                } else if input.peek().is_some_and(char::is_ascii_digit) {
                    let mut digits = String::new();
                    while let Some(digit) = input.next_if(char::is_ascii_digit) {
                        digits.push(digit);
                        skip_continuations(input)?;
                    }
                    ArrayIndex::Number(
                        digits
                            .parse()
                            .map_err(|_| ParseError::from("array index is too large"))?,
                    )
                } else {
                    ArrayIndex::Variable(continued_name(input)?.ok_or("expected an array index")?)
                };
                skip_continuations(input)?;
                input
                    .next_if_eq(&']')
                    .ok_or("expected ]} after array index")?;
                skip_continuations(input)?;
                let part = if input.next_if_eq(&':').is_some() {
                    substring(input, SubstringTarget::Array { name, index })?
                } else {
                    if matches!(index, ArrayIndex::All { star: true })
                        || input.next_if_eq(&'}').is_none()
                    {
                        return Err("expected ]} after array index".into());
                    }
                    Part::Array { name, index }
                };
                word.push(part, quoted);
                return Ok(());
            }
            if let Some(op) = input.next_if(|ch| matches!(ch, '#' | '%')) {
                skip_continuations(input)?;
                let longest = input.next_if_eq(&op).is_some();
                // Outer double quotes protect the result, not the pattern (2.6.2).
                let pattern = parameter_word(input, false)?;
                input
                    .next_if_eq(&'}')
                    .ok_or(ParseError::Incomplete("unclosed parameter trim"))?;
                word.push(
                    Part::Trim {
                        name,
                        pattern,
                        prefix: op == '#',
                        longest,
                    },
                    quoted,
                );
                return Ok(());
            }
            let if_empty = input.next_if_eq(&':').is_some();
            if if_empty {
                skip_continuations(input)?;
            }
            let operator = input.next_if(|ch| matches!(ch, '-' | '+' | '=' | '?'));
            let default = if operator.is_some() {
                Some(parameter_word(input, quoted)?)
            } else if if_empty {
                word.push(substring(input, SubstringTarget::Scalar(name))?, quoted);
                return Ok(());
            } else {
                None
            };
            input
                .next_if_eq(&'}')
                .ok_or(ParseError::Incomplete("unclosed braced parameter"))?;
            Part::Variable {
                name,
                default,
                if_empty,
                operator: match operator {
                    Some('+') => ParameterOperator::Alternate,
                    Some('=') => ParameterOperator::Assign,
                    Some('?') => ParameterOperator::Error,
                    _ => ParameterOperator::Default,
                },
            }
        }
        Some(ch) if ch.is_ascii_alphanumeric() || "_(*#?$!-".contains(*ch) => {
            let name = continued_name(input)?.ok_or("unsupported parameter")?;
            Part::Variable {
                name,
                default: None,
                if_empty: false,
                operator: ParameterOperator::Default,
            }
        }
        _ => {
            literal(word, '$', quoted);
            return Ok(());
        }
    };
    word.push(part, quoted);
    Ok(())
}

fn substring(input: &mut Source<'_>, target: SubstringTarget) -> ParseResult<Part> {
    skip_continuations(input)?;
    if input
        .peek()
        .is_some_and(|ch| matches!(ch, '-' | '+' | '=' | '?'))
    {
        return Err("unsupported braced parameter operator".into());
    }
    let offset = substring_expression(input, true)?;
    let length = if input.next_if_eq(&':').is_some() {
        Some(substring_expression(input, false)?)
    } else {
        None
    };
    input
        .next_if_eq(&'}')
        .ok_or(ParseError::Incomplete("unclosed substring expansion"))?;
    Ok(Part::Substring(Substring {
        target,
        offset,
        length,
    }))
}

fn substring_expression(input: &mut Source<'_>, offset: bool) -> ParseResult<Word> {
    let mut expression = Word::default();
    let mut parentheses = 0usize;
    let mut questions = 0usize;
    // A colon in a conditional expression is not the length separator.
    while let Some(ch) = input
        .next_if(|ch| *ch != '}' && !(*ch == ':' && offset && parentheses == 0 && questions == 0))
    {
        match ch {
            '(' => {
                parentheses += 1;
                literal(&mut expression, ch, true);
            }
            ')' => {
                parentheses = parentheses.saturating_sub(1);
                literal(&mut expression, ch, true);
            }
            '?' | ':' if offset && parentheses == 0 => {
                questions = if ch == '?' {
                    questions + 1
                } else {
                    questions - 1
                };
                literal(&mut expression, ch, true);
            }
            '$' => parameter_at(input, &mut expression, true)?,
            '`' => backquoted(input, &mut expression, true)?,
            '"' => double_quoted(input, &mut expression)?,
            '\'' => expression.push(Part::Literal(single_quoted(input)?), true),
            '\\' => match input.next_if(|ch| matches!(ch, '\n' | '$' | '`' | '\\' | '}' | ':')) {
                Some('\n') => {}
                Some(ch) => literal(&mut expression, ch, true),
                None => literal(&mut expression, ch, true),
            },
            _ => literal(&mut expression, ch, true),
        }
    }
    Ok(expression)
}

fn parameter_name(input: &mut Source<'_>) -> ParseResult<Option<String>> {
    if let Some(symbol) = input.next_if(|ch| matches!(ch, '-' | '?' | '!' | '$' | '#')) {
        skip_continuations(input)?;
        Ok(Some(symbol.to_string()))
    } else if input.peek().is_some_and(char::is_ascii_digit) {
        let mut digits = String::new();
        while let Some(ch) = input.next_if(char::is_ascii_digit) {
            digits.push(ch);
            skip_continuations(input)?;
        }
        Ok(Some(digits))
    } else {
        continued_name(input)
    }
}

fn parameter_word(input: &mut Source<'_>, quoted: bool) -> ParseResult<Word> {
    let mut word = Word::default();
    let mut first = true;
    while let Some(ch) = input.next_if(|ch| *ch != '}') {
        if ch == '$' {
            skip_continuations(input)?;
        }
        match ch {
            '$' if !quoted && input.next_if_eq(&'\'').is_some() => {
                word.push(Part::DollarQuoted(dollar_quoted(input)?), true);
            }
            '$' => parameter_at(input, &mut word, quoted)?,
            '\'' if !quoted => word.push(Part::Literal(single_quoted(input)?), true),
            '"' => double_quoted(input, &mut word)?,
            '\\' => {
                match input
                    .next_if(|ch| !quoted || matches!(ch, '$' | '`' | '"' | '\\' | '}' | '\n'))
                {
                    Some('\n') => continue,
                    Some(ch) => escaped_character(input, &mut word, ch),
                    None => literal(&mut word, '\\', quoted),
                }
            }
            '~' if first && !quoted => {
                if !tilde(input, &mut word, false, |ch| ch == '}')? {
                    literal(&mut word, ch, false);
                }
            }
            '`' => backquoted(input, &mut word, quoted)?,
            _ => literal(&mut word, ch, quoted),
        }
        first = false;
    }
    Ok(word)
}

fn rejects_arithmetic_syntax(expression: &Word) -> bool {
    match expression.parts.as_slice() {
        [
            WordPart {
                kind: Part::Literal(text),
                ..
            },
        ] => crate::arithmetic::cannot_parse(text),
        [
            WordPart {
                kind: Part::Literal(prefix),
                ..
            },
            ..,
        ] if crate::arithmetic::cannot_parse_prefix(prefix) => true,
        parts => parts.iter().enumerate().skip(1).any(|(index, part)| {
            matches!(
                &part.kind,
                Part::Literal(text) if crate::arithmetic::rejects_bounded_literal(text, index + 1 == parts.len())
            )
        }),
    }
}

pub(super) fn arithmetic_word(input: &mut Source<'_>) -> ParseResult<Word> {
    arithmetic_expression(input, false)?
        .map(|(expression, _)| expression)
        .ok_or_else(|| "expected )) after arithmetic expression".into())
}

fn arithmetic_expression(input: &mut Source<'_>, probe: bool) -> ParseResult<Option<(Word, bool)>> {
    let mut expression = Word::default();
    let mut had_quote_removal = false;
    let mut parentheses = 0usize;
    while let Some(ch) = input.next() {
        match ch {
            // These literal characters cannot be integer-expression tokens.
            // Switch grammars before counting parentheses inside shell quotes,
            // comments, or any later here-document body.
            '\'' | '"' | ';' | '#' | '[' | ']' | '{' | '}' | '@' if probe && !had_quote_removal => {
                return Ok(None);
            }
            ')' if parentheses == 0 => {
                skip_continuations(input)?;
                return match input.peek() {
                    Some(')') => {
                        input.next();
                        Ok(Some((expression, had_quote_removal)))
                    }
                    Some(_) => Ok(None),
                    None => Err(ParseError::Incomplete(
                        "expected )) after arithmetic expression",
                    )),
                };
            }
            '(' => {
                parentheses += 1;
                literal(&mut expression, ch, true);
            }
            ')' => {
                parentheses -= 1;
                literal(&mut expression, ch, true);
            }
            '$' => parameter_at(input, &mut expression, true)?,
            '`' => backquoted(input, &mut expression, true)?,
            '\\' => match input.peek() {
                Some('\n') => {
                    input.next();
                }
                Some('$' | '`' | '\\') => {
                    // A later escape cannot make an already invalid prefix
                    // valid. Check before losing the original quoting context.
                    if probe
                        && !had_quote_removal
                        && matches!(
                            expression.parts.first(),
                            Some(WordPart { kind: Part::Literal(prefix), .. })
                                if crate::arithmetic::cannot_parse_prefix(prefix)
                        )
                    {
                        return Ok(None);
                    }
                    had_quote_removal = true;
                    literal(&mut expression, input.next().unwrap(), true);
                }
                _ => literal(&mut expression, ch, true),
            },
            _ => literal(&mut expression, ch, true),
        }
    }
    Err(ParseError::Incomplete("unclosed arithmetic expansion"))
}

fn backquoted(input: &mut Source<'_>, word: &mut Word, quoted: bool) -> ParseResult<()> {
    let depth = input
        .substitutions
        .ok_or("command substitution is not supported here")?;
    let mut source = String::new();
    while let Some(ch) = input.next() {
        match ch {
            '`' => {
                let mut nested = Source::new(&source, Some(depth + 1));
                nested.encoding = input.encoding.clone();
                nested.character_locale = input.character_locale;
                list(&mut nested, &[], 0)?;
                nested.require_here_documents()?;
                word.push(
                    Part::Substitution {
                        source,
                        file_candidate: false,
                    },
                    quoted,
                );
                return Ok(());
            }
            '\\' => match input.next_if(|ch| {
                matches!(ch, '$' | '`' | '\\') || (quoted && matches!(ch, '"' | '\n'))
            }) {
                Some('\n') => {}
                Some(ch) => source.push(ch),
                None => source.push('\\'),
            },
            ch => source.push(ch),
        }
    }
    Err(ParseError::Incomplete(
        "unclosed backquoted command substitution",
    ))
}

fn substitution(input: &mut Source<'_>, word: &mut Word, quoted: bool) -> ParseResult<()> {
    let Some(depth) = input.substitutions else {
        return Err("command substitution is not supported here".into());
    };
    input.next(); // '('
    let start = input.clone();
    let alias_next = std::mem::take(&mut input.alias_next);
    input.substitutions = Some(depth + 1);
    let pending = std::mem::take(&mut input.pending_here);
    // Alias expansion must participate in delimiter detection: an alias may
    // introduce a here-document whose body contains a literal right parenthesis.
    let script = list(input, &[")"], 0)?;
    input.require_here_documents()?;
    if input.peek().is_none() {
        return Err(ParseError::Incomplete("unclosed command substitution"));
    }
    let mut remaining = input.substitution_source_len(&start)?;
    if input.next_if_eq(&')').is_none() {
        return Err(ParseError::Incomplete("unclosed command substitution"));
    }
    input.pending_here = pending;
    input.substitutions = Some(depth);
    input.alias_next = alias_next;
    let source = start
        .take_while(|ch| {
            if remaining == 0 {
                return false;
            }
            remaining -= ch.len_utf8();
            true
        })
        .collect();
    word.push(
        Part::Substitution {
            source,
            file_candidate: file_substitution_target(&script).is_some(),
        },
        quoted,
    );
    Ok(())
}

pub(super) fn continued_name(input: &mut Source<'_>) -> ParseResult<Option<String>> {
    let Some(first) = input.next_if(|ch| ch.is_ascii_alphabetic() || *ch == '_') else {
        return Ok(None);
    };
    let mut name = String::from(first);
    loop {
        skip_continuations(input)?;
        let Some(ch) = input.next_if(|ch| ch.is_ascii_alphanumeric() || *ch == '_') else {
            return Ok(Some(name));
        };
        name.push(ch);
    }
}

fn escaped_character(input: &mut Source<'_>, word: &mut Word, ch: char) {
    literal(word, ch, true);
    if input.encoding.transports_bytes() {
        while let Some(ch) = input.next_if(|&ch| SourceEncoding::trail_marker(ch)) {
            literal(word, ch, true);
        }
    }
}

fn literal(word: &mut Word, ch: char, quoted: bool) {
    match word.parts.last_mut() {
        Some(WordPart {
            kind: Part::Literal(text),
            quoted: previous,
        }) if *previous == quoted => text.push(ch),
        _ => word.push(Part::Literal(String::from(ch)), quoted),
    }
}

#[cfg(test)]
mod dollar_quote_tests {
    use super::*;

    #[test]
    fn only_named_controls_use_locale_conversion() {
        let encoding = SourceEncoding::default();
        let reject = |_, _: &mut Vec<u8>| Err("unrepresentable control");
        for source in [r"\e", r"\cA", r"\c\\"] {
            assert_eq!(
                decode_dollar_quote(source, &encoding, reject),
                Err("unrepresentable control")
            );
        }
        assert_eq!(
            decode_dollar_quote(r"\x1b\001\377", &encoding, reject).unwrap(),
            b"\x1b\x01\xff"
        );
    }
}
