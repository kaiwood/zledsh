use crate::locale::{Locale, SourceEncoding};
use std::{cell::RefCell, collections::HashMap, iter::Peekable, rc::Rc, str::Chars};

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Command {
    pub line: usize,
    pub words: Vec<Word>,
    pub background: bool,
    pub job_label: String,
    pub redirects: Vec<Redirect>,
    pub compound: Option<Box<Statement>>,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) enum Redirect {
    File {
        fd: usize,
        target: Word,
        kind: RedirectKind,
    },
    Here {
        fd: usize,
        document: HereDocument,
    },
    HereString {
        fd: usize,
        word: Word,
    },
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct HereDocument {
    pub text: Rc<RefCell<String>>,
    pub expand: bool,
}

#[derive(Clone)]
struct PendingHere {
    delimiter: String,
    strip_tabs: bool,
    document: HereDocument,
}

#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
pub(crate) enum RedirectKind {
    Read,
    ReadWrite,
    Write,
    ForceWrite,
    Append,
    DuplicateInput,
    DuplicateOutput,
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Word {
    pub parts: Vec<WordPart>,
    pub assignment: bool,
    pub bare: bool,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct WordPart {
    pub kind: Part,
    pub quoted: bool,
}

impl Word {
    pub(crate) fn literal(text: String) -> Self {
        let mut word = Self::default();
        word.push(Part::Verbatim(text), true);
        word
    }

    fn push(&mut self, kind: Part, quoted: bool) {
        self.parts.push(WordPart { kind, quoted });
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) enum Part {
    Literal(String),
    Verbatim(String),
    DollarQuoted(String),
    Tilde {
        login: String,
        assignment_only: bool,
        followed_by_slash: bool,
    },
    Name,
    Status,
    LastBackground,
    Positional {
        star: bool,
    },
    Array {
        name: String,
        index: ArrayIndex,
    },
    Substitution(String),
    Arithmetic(Word),
    Length(String),
    Trim {
        name: String,
        pattern: Word,
        prefix: bool,
        longest: bool,
    },
    Variable {
        name: String,
        default: Option<Word>,
        if_empty: bool,
        operator: ParameterOperator,
    },
}

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum ParameterOperator {
    Default,
    Alternate,
    Assign,
    Error,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) enum ArrayIndex {
    All,
    Number(usize),
    Variable(String),
}

#[derive(Clone)]
struct Source<'a> {
    text: &'a str,
    continuation: Option<&'a ParseContinuation>,
    chars: Peekable<Chars<'a>>,
    offset: usize,
    physical_offset: usize,
    line: usize,
    function_base: usize,
    more_input: bool,
    encoding: SourceEncoding,
    character_locale: Option<&'a Locale>,
    next_frame: usize,
    aliases: Option<&'a HashMap<String, String>>,
    replacements: Vec<Replacement<'a>>,
    alias_next: bool,
    substitutions: Option<usize>,
    pending_here: Vec<PendingHere>,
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
    fn new(source: &'a str, substitutions: Option<usize>) -> Self {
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

    fn peek(&mut self) -> Option<&char> {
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

    fn next_if(&mut self, test: impl FnOnce(&char) -> bool) -> Option<char> {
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

    fn expand_aliases(&mut self, command_position: bool) -> ParseResult<()> {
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

    fn next_if_eq(&mut self, expected: &char) -> Option<char> {
        self.next_if(|ch| ch == expected)
    }

    fn read_here_documents(&mut self) -> ParseResult<()> {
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

    fn require_here_documents(&self) -> ParseResult<()> {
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
type ParseResult<T> = Result<T, ParseError>;

pub(crate) enum ParseError {
    Invalid(String),
    Incomplete(&'static str),
}

impl ParseError {
    pub fn message(&self) -> &str {
        match self {
            Self::Invalid(message) => message,
            Self::Incomplete(message) => message,
        }
    }
}

impl From<&str> for ParseError {
    fn from(message: &str) -> Self {
        Self::Invalid(message.to_owned())
    }
}

pub(crate) type Script = Vec<Statement>;

/// Reuse only while appending to one input unit with an unchanged parse context.
/// A complete unit or a final error resets the continuation.
#[derive(Default)]
pub(crate) struct ParseContinuation {
    checked: usize,
    prefixes: RefCell<HashMap<(usize, usize), ListPrefix>>,
}

struct ListPrefix {
    end: usize,
    line: usize,
    script: Script,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) enum Statement {
    Located(usize, Box<Statement>),
    Group(Script),
    Arithmetic(Word),
    Conditional(Box<Condition>),
    Redirected {
        command: Box<Statement>,
        redirects: Vec<Redirect>,
    },
    Subshell(Script),
    Pipeline(Vec<Command>),
    Array {
        name: String,
        words: Vec<Word>,
        local: bool,
    },
    Function {
        name: String,
        body: Script,
    },
    Negated(Box<Statement>),
    Async(Box<Statement>, String),
    AndOr {
        first: Box<Statement>,
        rest: Vec<(bool, Statement)>,
    },
    For {
        name: String,
        words: Option<Vec<Word>>,
        body: Script,
    },
    While {
        until: bool,
        condition: Script,
        body: Script,
    },
    Case {
        word: Word,
        clauses: Vec<CaseClause>,
    },
    If {
        branches: Vec<(Script, Script)>,
        otherwise: Script,
    },
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) enum Condition {
    Value(Word),
    Unary(String, Word),
    Binary(Word, String, Word),
    Not(Box<Condition>),
    All(Vec<Condition>),
    Any(Vec<Condition>),
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct CaseClause {
    pub patterns: Vec<Word>,
    pub body: Script,
    pub fallthrough: bool,
}

#[cfg(test)]
pub(crate) fn parse(source: &str) -> ParseResult<Script> {
    parse_with_aliases(source, None, false, Default::default(), None, 1, None)
}

pub(crate) fn parse_with_aliases(
    source: &str,
    aliases: Option<&HashMap<String, String>>,
    more_input: bool,
    encoding: SourceEncoding,
    character_locale: Option<&Locale>,
    first_line: usize,
    continuation: Option<&mut ParseContinuation>,
) -> ParseResult<Script> {
    let checked = continuation.as_ref().map_or(0, |state| state.checked);
    let result = if source.as_bytes()[checked..].contains(&0) {
        Err("shell source contains a NUL byte".into())
    } else {
        let mut input = Source::new(source, Some(0));
        input.line = first_line;
        input.aliases = aliases;
        input.more_input = more_input;
        input.encoding = encoding;
        input.character_locale = character_locale;
        input.continuation = continuation.as_deref();
        list(&mut input, &[], 0).and_then(|script| {
            input.require_here_documents()?;
            Ok(script)
        })
    };
    if let Some(state) = continuation {
        if more_input && matches!(result, Err(ParseError::Incomplete(_))) {
            state.checked = source.len();
        } else {
            state.checked = 0;
            state.prefixes.get_mut().clear();
        }
    }
    result
}

fn blank(ch: char, encoded: bool) -> bool {
    matches!(ch, ' ' | '\t') || (encoded && SourceEncoding::blank_marker(ch))
}

fn skip_blanks(input: &mut Source<'_>) -> ParseResult<()> {
    let encoded = input.encoding.transports_bytes();
    loop {
        skip_continuations(input)?;
        let Some(ch) = input.next_if(|&ch| blank(ch, encoded)) else {
            return Ok(());
        };
        if encoded && SourceEncoding::blank_marker(ch) {
            while input
                .next_if(|&ch| SourceEncoding::trail_marker(ch))
                .is_some()
            {}
        }
    }
}

fn skip_space(input: &mut Source<'_>) -> ParseResult<()> {
    skip_blanks(input)?;
    if input.peek() == Some(&'#') {
        while input.next_if(|&ch| ch != '\n').is_some() {}
    }
    Ok(())
}

pub(crate) fn is_reserved_word(word: &str) -> bool {
    matches!(
        word,
        "!" | "{"
            | "}"
            | "case"
            | "do"
            | "done"
            | "elif"
            | "else"
            | "esac"
            | "fi"
            | "for"
            | "if"
            | "in"
            | "then"
            | "until"
            | "while"
            | "[["
            | "]]"
    )
}

fn boundary(ch: char, encoded: bool) -> bool {
    blank(ch, encoded) || matches!(ch, '\n' | ';' | '<' | '>' | '|' | '&' | ')')
}

fn head(input: &Source<'_>) -> ParseResult<String> {
    take_head(&mut input.clone())
}

// Retain quoting characters so a quoted spelling cannot become a keyword or alias.
fn take_head(input: &mut Source<'_>) -> ParseResult<String> {
    let encoded = input.encoding.transports_bytes();
    let mut text = String::new();
    loop {
        skip_continuations(input)?;
        let Some(ch) = input.next_if(|&ch| !boundary(ch, encoded) && ch != '(') else {
            return Ok(text);
        };
        text.push(ch);
        if ch == '\\' {
            text.extend(input.next());
        }
    }
}

fn list(input: &mut Source<'_>, stops: &[&str], depth: usize) -> ParseResult<Script> {
    // Alias text and substitution lookahead can have cursors and queued
    // documents that do not belong to this physical input list.
    let prefixes = input
        .continuation
        .filter(|_| {
            !stops.is_empty()
                && input.substitutions == Some(0)
                && input.next_frame == 0
                && input.pending_here.is_empty()
        })
        .map(|state| &state.prefixes);
    // Without alias frames, a compound list has a unique physical start at this depth.
    let key = (input.physical_offset, depth);
    let mut script = Vec::new();
    let mut boundary = None;
    if let Some(prefix) = prefixes.and_then(|prefixes| prefixes.borrow_mut().remove(&key)) {
        input.chars = input.text[prefix.end..].chars().peekable();
        input.offset = prefix.end;
        input.physical_offset = prefix.end;
        input.line = prefix.line;
        script = prefix.script;
        boundary = Some((prefix.end, prefix.line, script.len()));
    }
    let result = list_items(input, stops, depth, &mut script, |input, len| {
        if prefixes.is_some()
            && input.next_frame == 0
            && input.text.as_bytes()[..input.physical_offset].ends_with(b"\n")
        {
            boundary = Some((input.physical_offset, input.line, len));
        }
    });
    if input.more_input {
        if let (Some(prefixes), Some((end, line, len))) = (prefixes, boundary) {
            // With a required closing token, reaching EOF is also a retry.
            // On final input the caller still supplies its own diagnostic.
            if matches!(result, Err(ParseError::Incomplete(_)))
                || result.is_ok() && input.peek().is_none()
            {
                script.truncate(len);
                prefixes
                    .borrow_mut()
                    .insert(key, ListPrefix { end, line, script });
                result?;
                return Err(ParseError::Incomplete(
                    "expected more input in compound command",
                ));
            }
        }
    }
    result.map(|()| script)
}

fn list_items(
    input: &mut Source<'_>,
    stops: &[&str],
    depth: usize,
    script: &mut Script,
    mut newline: impl FnMut(&Source<'_>, usize),
) -> ParseResult<()> {
    loop {
        input.expand_aliases(true)?;
        skip_space(input)?;
        if input.next_if_eq(&'\n').is_some() {
            input.read_here_documents()?;
            newline(input, script.len());
            continue;
        }
        if input.peek().is_none() {
            break;
        }
        if at_operator_stop(input, stops)? {
            break;
        }
        let name = head(input)?;
        if stops.contains(&name.as_str()) {
            break;
        }
        let start = input.clone();
        let mut statement = and_or(input, depth)?;
        skip_space(input)?;
        // A compound_list can end in a term without a trailing separator.
        // A simple command consumes ordinary word tokens as arguments, so a
        // keyword can still be present here only after a self-delimited form.
        if at_operator_stop(input, stops)?
            || (!stops.is_empty() && stops.contains(&head(input)?.as_str()))
        {
            script.push(statement);
            break;
        }
        let end = input.offset;
        let separator = input.next();
        match separator {
            Some('&') => {
                let label = command_label(start, end);
                match &mut statement {
                    Statement::Pipeline(stages) => {
                        let stage = stages.last_mut().unwrap();
                        stage.background = true;
                        stage.job_label = label;
                    }
                    _ => statement = Statement::Async(Box::new(statement), label),
                }
            }
            Some('\n') => input.read_here_documents()?,
            Some(';') | None => {}
            _ => return Err("expected a command separator".into()),
        }
        script.push(statement);
        if separator == Some('\n') {
            newline(input, script.len());
        }
        if separator.is_none() {
            break;
        }
    }
    Ok(())
}

fn at_operator_stop(input: &mut Source<'_>, stops: &[&str]) -> ParseResult<bool> {
    if stops.contains(&")") && input.peek() == Some(&')') {
        return Ok(true);
    }
    if !stops.contains(&";;") && !stops.contains(&";&") {
        return Ok(false);
    }
    let mut ahead = input.clone();
    Ok(case_terminator(&mut ahead)?.is_some_and(|token| stops.contains(&token)))
}

fn case_terminator(input: &mut Source<'_>) -> ParseResult<Option<&'static str>> {
    let mut ahead = input.clone();
    if ahead.next_if_eq(&';').is_none() {
        return Ok(None);
    }
    skip_continuations(&mut ahead)?;
    let terminator = match ahead.next() {
        Some(';') => ";;",
        Some('&') => ";&",
        _ => return Ok(None),
    };
    *input = ahead;
    Ok(Some(terminator))
}

// Skip physical continuations only where the parser is reading unquoted syntax.
fn skip_continuations(input: &mut Source<'_>) -> ParseResult<()> {
    while input.peek() == Some(&'\\') {
        let mut ahead = input.clone();
        ahead.next();
        if ahead.next_if_eq(&'\n').is_none() {
            break;
        }
        ahead.alias_next = input.alias_next;
        *input = ahead;
        if input.more_input && input.peek().is_none() {
            return Err(ParseError::Incomplete(
                "expected input after line continuation",
            ));
        }
    }
    Ok(())
}

// Match adjacent logical characters transactionally. Raw reads still own
// quoted text, escaped characters, comments and here-document data.
fn logical_sequence(input: &mut Source<'_>, token: &str) -> ParseResult<bool> {
    let mut ahead = input.clone();
    for expected in token.chars() {
        skip_continuations(&mut ahead)?;
        if ahead.next_if_eq(&expected).is_none() {
            return Ok(false);
        }
    }
    *input = ahead;
    Ok(true)
}

fn and_or(input: &mut Source<'_>, depth: usize) -> ParseResult<Statement> {
    let first = statement(input, depth)?;
    let mut rest = Vec::new();
    loop {
        skip_space(input)?;
        let mut ahead = input.clone();
        let Some(operator @ ('&' | '|')) = ahead.next() else {
            break;
        };
        skip_continuations(&mut ahead)?;
        if ahead.next_if_eq(&operator).is_none() {
            break;
        }
        let on_success = operator == '&';
        *input = ahead;
        skip_newlines(input)?;
        if input.peek().is_none() {
            return Err(ParseError::Incomplete("expected a command after && or ||"));
        }
        rest.push((on_success, statement(input, depth)?));
    }
    Ok(if rest.is_empty() {
        first
    } else {
        Statement::AndOr {
            first: Box::new(first),
            rest,
        }
    })
}

fn skip_newlines(input: &mut Source<'_>) -> ParseResult<()> {
    loop {
        skip_space(input)?;
        if input.next_if_eq(&'\n').is_none() {
            return Ok(());
        }
        input.read_here_documents()?;
    }
}

fn command_label(start: Source<'_>, end: usize) -> String {
    let encoding = start.encoding.clone();
    let mut width = end - start.offset;
    let text: String = start
        .take_while(|ch| {
            let Some(left) = width.checked_sub(ch.len_utf8()) else {
                return false;
            };
            width = left;
            true
        })
        .collect();
    // Nonblank whitespace, such as a vertical tab, can be literal word data.
    String::from_utf8_lossy(&encoding.decode(text.trim_end_matches([' ', '\t', '\n']))).into_owned()
}

fn statement(input: &mut Source<'_>, depth: usize) -> ParseResult<Statement> {
    input.expand_aliases(true)?;
    let start = input.clone();
    let negated = head(input)? == "!";
    if negated {
        take_head(input)?;
        skip_space(input)?;
    }
    let first = command_form(input, depth)?;
    let statement = if pipeline_separator(input)? {
        let mut stages = vec![pipeline_stage(first)];
        loop {
            stages.push(pipeline_stage(command_form(input, depth)?));
            if !pipeline_separator(input)? {
                break;
            }
        }
        stages.last_mut().unwrap().job_label = command_label(start, input.offset);
        Statement::Pipeline(stages)
    } else {
        first
    };
    Ok(if negated {
        Statement::Negated(Box::new(statement))
    } else {
        statement
    })
}

fn pipeline_stage(statement: Statement) -> Command {
    match statement {
        Statement::Pipeline(mut commands) => commands.pop().expect("single simple command"),
        compound => Command {
            compound: Some(Box::new(compound)),
            ..Command::default()
        },
    }
}

fn pipeline_separator(input: &mut Source<'_>) -> ParseResult<bool> {
    skip_space(input)?;
    let mut ahead = input.clone();
    if ahead.next() != Some('|') {
        return Ok(false);
    }
    skip_continuations(&mut ahead)?;
    if ahead.peek() == Some(&'|') {
        return Ok(false);
    }
    *input = ahead;
    skip_newlines(input)?;
    Ok(true)
}

fn command_form(input: &mut Source<'_>, depth: usize) -> ParseResult<Statement> {
    input.expand_aliases(true)?;
    let physical_line = input.line;
    let line = physical_line - input.function_base;
    let name = head(input)?;
    let statement = if name == "[[" {
        take_head(input)?;
        let expression = condition_list(input, 0, false)?;
        expect_keyword(input, "]]", "expected ]] after conditional expression")?;
        Statement::Conditional(Box::new(expression))
    } else if logical_sequence(input, "((")? {
        Statement::Arithmetic(arithmetic_word(input, 0)?)
    } else if let Some(compound) = standard_compound(input, &name, depth)? {
        compound
    } else if let Some((name, local)) = array_header(input)? {
        let mut words = Vec::new();
        loop {
            skip_newlines(input)?;
            match input.peek() {
                Some(')') => {
                    input.next();
                    break;
                }
                None => return Err(ParseError::Incomplete("unclosed array literal")),
                _ => words.push(word(input)?),
            }
        }
        Statement::Array { name, words, local }
    } else if let Some(name) = function_header(input)? {
        if depth >= 32 {
            return Err("compound commands nested too deeply".into());
        }
        skip_newlines(input)?;
        input.expand_aliases(true)?;
        let head = head(input)?;
        let previous_base = std::mem::replace(&mut input.function_base, physical_line - 1);
        let body_line = input.line - input.function_base;
        let body = standard_compound(input, &head, depth + 1)?.ok_or_else(|| {
            if input.peek().is_none() {
                ParseError::Incomplete("expected compound command after function header")
            } else {
                "expected compound command after function header".into()
            }
        })?;
        let body = compound_redirects(input, body)?;
        input.function_base = previous_base;
        Statement::Function {
            name,
            body: vec![Statement::Located(body_line, Box::new(body))],
        }
    } else {
        let mut command = simple_command(input)?;
        command.line = line;
        Statement::Pipeline(vec![command])
    };
    let statement = match statement {
        Statement::Pipeline(_) | Statement::Array { .. } | Statement::Function { .. } => statement,
        compound => compound_redirects(input, compound)?,
    };
    Ok(match statement {
        Statement::Pipeline(_) => statement,
        _ => Statement::Located(line, Box::new(statement)),
    })
}

fn standard_compound(
    input: &mut Source<'_>,
    name: &str,
    depth: usize,
) -> ParseResult<Option<Statement>> {
    let command = if input.next_if_eq(&'(').is_some() {
        if depth >= 32 {
            return Err("compound commands nested too deeply".into());
        }
        let body = list(input, &[")"], depth + 1)?;
        input
            .next_if_eq(&')')
            .ok_or(ParseError::Incomplete("expected ) after subshell"))?;
        Statement::Subshell(require_list(body, "empty subshell")?)
    } else if matches!(name, "if" | "for" | "while" | "until" | "case" | "{") {
        if depth >= 32 {
            return Err("compound commands nested too deeply".into());
        }
        take_head(input)?;
        match name {
            "if" => conditional(input, depth + 1)?,
            "for" => for_loop(input, depth + 1)?,
            "case" => case_statement(input, depth + 1)?,
            "{" => {
                let body = list(input, &["}"], depth + 1)?;
                expect_keyword(input, "}", "expected } after group")?;
                Statement::Group(require_list(body, "empty group")?)
            }
            _ => while_loop(input, depth + 1, name == "until")?,
        }
    } else {
        return Ok(None);
    };
    Ok(Some(command))
}

fn condition_list(
    input: &mut Source<'_>,
    depth: usize,
    conjunction: bool,
) -> ParseResult<Condition> {
    let mut terms = Vec::new();
    loop {
        terms.push(if conjunction {
            condition_term(input, depth)?
        } else {
            condition_list(input, depth, true)?
        });
        skip_newlines(input)?;
        if !logical_sequence(input, if conjunction { "&&" } else { "||" })? {
            break;
        }
    }
    Ok(if terms.len() == 1 {
        terms.pop().unwrap()
    } else if conjunction {
        Condition::All(terms)
    } else {
        Condition::Any(terms)
    })
}

fn condition_term(input: &mut Source<'_>, depth: usize) -> ParseResult<Condition> {
    if depth >= 32 {
        return Err("conditional expression nested too deeply".into());
    }
    skip_newlines(input)?;
    let name = head(input)?;
    if name == "!" || input.clone().take(2).eq(['!', '(']) {
        input.next();
        return Ok(Condition::Not(Box::new(condition_term(input, depth + 1)?)));
    }
    if input.next_if_eq(&'(').is_some() {
        let condition = condition_list(input, depth + 1, false)?;
        if input.next_if_eq(&')').is_none() {
            return Err(if input.peek().is_none() {
                ParseError::Incomplete("expected ) in conditional expression")
            } else {
                "expected ) in conditional expression".into()
            });
        }
        return Ok(condition);
    }
    if matches!(
        name.as_str(),
        "-n" | "-z"
            | "-e"
            | "-a"
            | "-f"
            | "-d"
            | "-L"
            | "-h"
            | "-s"
            | "-r"
            | "-w"
            | "-x"
            | "-b"
            | "-c"
            | "-p"
            | "-S"
            | "-v"
    ) {
        take_head(input)?;
        return Ok(Condition::Unary(name, condition_word(input)?));
    }
    let left = condition_word(input)?;
    skip_newlines(input)?;
    let name = head(input)?;
    let operator = if matches!(input.peek(), Some('<' | '>')) {
        input.next().unwrap().to_string()
    } else if matches!(
        name.as_str(),
        "=" | "=="
            | "!="
            | "=~"
            | "-eq"
            | "-ne"
            | "-lt"
            | "-le"
            | "-gt"
            | "-ge"
            | "-ef"
            | "-nt"
            | "-ot"
    ) {
        take_head(input)?;
        name
    } else {
        return Ok(Condition::Value(left));
    };
    Ok(Condition::Binary(left, operator, condition_word(input)?))
}

fn condition_word(input: &mut Source<'_>) -> ParseResult<Word> {
    skip_newlines(input)?;
    if input.peek().is_none() {
        return Err(ParseError::Incomplete("expected conditional operand"));
    }
    if head(input)? == "]]" {
        return Err("expected conditional operand".into());
    }
    word(input)
}

fn compound_redirects(input: &mut Source<'_>, command: Statement) -> ParseResult<Statement> {
    let mut redirects = Vec::new();
    loop {
        skip_space(input)?;
        let Some(redirect) = redirect(input)? else {
            break;
        };
        redirects.push(redirect);
    }
    if redirects.is_empty() {
        Ok(command)
    } else {
        Ok(Statement::Redirected {
            command: Box::new(command),
            redirects,
        })
    }
}

fn array_header(input: &mut Source<'_>) -> ParseResult<Option<(String, bool)>> {
    let mut ahead = input.clone();
    let Some(mut name) = continued_name(&mut ahead)? else {
        return Ok(None);
    };
    let encoded = ahead.encoding.transports_bytes();
    let local = name == "local" && ahead.peek().is_some_and(|&ch| blank(ch, encoded));
    if local {
        skip_space(&mut ahead)?;
        let Some(local_name) = continued_name(&mut ahead)? else {
            return Ok(None);
        };
        name = local_name;
    }
    if !logical_sequence(&mut ahead, "=(")? {
        return Ok(None);
    }
    *input = ahead;
    Ok(Some((name, local)))
}

fn function_header(input: &mut Source<'_>) -> ParseResult<Option<String>> {
    let mut ahead = input.clone();
    let Some(name) = continued_name(&mut ahead)? else {
        return Ok(None);
    };
    if is_reserved_word(&name) {
        return Ok(None);
    }
    skip_space(&mut ahead)?;
    if ahead.next_if_eq(&'(').is_none() {
        return Ok(None);
    }
    skip_space(&mut ahead)?;
    if ahead.next_if_eq(&')').is_none() {
        return if ahead.peek().is_none() {
            Err(ParseError::Incomplete("expected ) in function header"))
        } else {
            Ok(None)
        };
    }
    *input = ahead;
    Ok(Some(name))
}

fn expect_keyword(
    input: &mut Source<'_>,
    keyword: &'static str,
    message: &'static str,
) -> ParseResult<()> {
    if input.peek().is_none() {
        return Err(ParseError::Incomplete(message));
    }
    if head(input)? != keyword {
        return Err(message.into());
    }
    take_head(input)?;
    Ok(())
}

fn require_list(script: Script, message: &'static str) -> ParseResult<Script> {
    if script.is_empty() {
        Err(message.into())
    } else {
        Ok(script)
    }
}

fn conditional(input: &mut Source<'_>, depth: usize) -> ParseResult<Statement> {
    let mut branches = Vec::new();
    loop {
        let condition = list(input, &["then"], depth)?;
        expect_keyword(input, "then", "expected then in if command")?;
        let condition = require_list(condition, "empty condition in if command")?;
        let body = list(input, &["elif", "else", "fi"], depth)?;
        if input.peek().is_none() {
            return Err(ParseError::Incomplete("expected fi in if command"));
        }
        branches.push((condition, require_list(body, "empty branch in if command")?));
        if head(input)? != "elif" {
            break;
        }
        take_head(input)?;
    }
    let otherwise = if head(input)? == "else" {
        take_head(input)?;
        let body = list(input, &["fi"], depth)?;
        if input.peek().is_none() {
            return Err(ParseError::Incomplete("expected fi in if command"));
        }
        require_list(body, "empty else branch in if command")?
    } else {
        Vec::new()
    };
    expect_keyword(input, "fi", "expected fi in if command")?;
    Ok(Statement::If {
        branches,
        otherwise,
    })
}

fn loop_body(input: &mut Source<'_>, depth: usize) -> ParseResult<Script> {
    expect_keyword(input, "do", "expected do in loop")?;
    let body = list(input, &["done"], depth)?;
    expect_keyword(input, "done", "expected done in loop")?;
    require_list(body, "empty loop body")
}

fn for_loop(input: &mut Source<'_>, depth: usize) -> ParseResult<Statement> {
    skip_space(input)?;
    if input.peek().is_none() {
        return Err(ParseError::Incomplete("expected for variable"));
    }
    let name = continued_name(input)?.ok_or("expected a variable name after for")?;
    let encoded = input.encoding.transports_bytes();
    if input
        .peek()
        .is_some_and(|&ch| !blank(ch, encoded) && !matches!(ch, ';' | '\n'))
    {
        return Err("invalid for variable name".into());
    }
    skip_space(input)?;
    let had_newline = input.peek() == Some(&'\n');
    skip_newlines(input)?;
    let explicit_words = head(input)? == "in";
    let words = if explicit_words {
        take_head(input)?;
        let mut words = Vec::new();
        loop {
            skip_space(input)?;
            match input.peek() {
                None | Some(';' | '\n') => break,
                _ => words.push(word(input)?),
            }
        }
        Some(words)
    } else {
        None
    };
    if explicit_words || (!had_newline && input.peek() == Some(&';')) {
        match input.next() {
            None => return Err(ParseError::Incomplete("expected do in for loop")),
            Some('\n') => input.read_here_documents()?,
            Some(';') => {}
            _ => return Err("expected a separator before do".into()),
        }
        skip_newlines(input)?;
    }
    Ok(Statement::For {
        name,
        words,
        body: loop_body(input, depth)?,
    })
}

fn while_loop(input: &mut Source<'_>, depth: usize, until: bool) -> ParseResult<Statement> {
    let condition = list(input, &["do"], depth)?;
    let body = loop_body(input, depth)?;
    Ok(Statement::While {
        until,
        condition: require_list(condition, "empty loop condition")?,
        body,
    })
}

fn case_statement(input: &mut Source<'_>, depth: usize) -> ParseResult<Statement> {
    skip_space(input)?;
    if input.peek().is_none() {
        return Err(ParseError::Incomplete("expected a case word"));
    }
    let subject = word(input)?;
    skip_newlines(input)?;
    expect_keyword(input, "in", "expected in after case word")?;
    let mut clauses = Vec::new();
    loop {
        skip_newlines(input)?;
        if head(input)? == "esac" {
            break;
        }
        if input.peek().is_none() {
            return Err(ParseError::Incomplete("expected esac in case command"));
        }
        input.next_if_eq(&'(');
        let mut patterns = Vec::new();
        loop {
            skip_space(input)?;
            patterns.push(word(input)?);
            skip_space(input)?;
            match input.next() {
                Some('|') => continue,
                Some(')') => break,
                None => return Err(ParseError::Incomplete("expected ) after case pattern")),
                _ => return Err("expected | or ) after case pattern".into()),
            }
        }
        let body = list(input, &[";;", ";&", "esac"], depth)?;
        let terminator = case_terminator(input)?;
        let fallthrough = terminator == Some(";&");
        clauses.push(CaseClause {
            patterns,
            body,
            fallthrough,
        });
        if terminator.is_none() {
            break;
        }
    }
    expect_keyword(input, "esac", "expected esac in case command")?;
    Ok(Statement::Case {
        word: subject,
        clauses,
    })
}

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

fn simple_command(input: &mut Source<'_>) -> ParseResult<Command> {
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

fn redirect(input: &mut Source<'_>) -> ParseResult<Option<Redirect>> {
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

fn word(input: &mut Source<'_>) -> ParseResult<Word> {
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
            '"' => double_quoted(input, &mut word, 0)?,
            '\\' => match input.next() {
                Some(ch) => escaped_character(input, &mut word, ch),
                None => return Err("trailing backslash".into()),
            },
            '$' if input.next_if_eq(&'\'').is_some() => {
                word.bare = false;
                word.push(Part::DollarQuoted(dollar_quoted(input)?), true);
            }
            '$' => parameter_at(input, &mut word, false, 0)?,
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

fn single_quoted(input: &mut Source<'_>) -> ParseResult<String> {
    let mut text = String::new();
    for ch in input.by_ref() {
        if ch == '\'' {
            return Ok(text);
        }
        text.push(ch);
    }
    Err(ParseError::Incomplete("unclosed single quote"))
}

fn dollar_quoted(input: &mut Source<'_>) -> ParseResult<String> {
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

fn double_quoted(input: &mut Source<'_>, word: &mut Word, depth: usize) -> ParseResult<()> {
    // Keep even an empty quoted word, but not an empty "$@".
    skip_continuations(input)?;
    if input.next_if_eq(&'"').is_some() {
        word.push(Part::Literal(String::new()), true);
        return Ok(());
    }
    while let Some(ch) = input.next() {
        match ch {
            '"' => return Ok(()),
            '$' => parameter_at(input, word, true, depth)?,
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
            '$' => parameter_at(&mut input, &mut word, false, 0)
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

fn parameter_at(
    input: &mut Source<'_>,
    word: &mut Word,
    quoted: bool,
    depth: usize,
) -> ParseResult<()> {
    if depth >= 32 {
        return Err("parameter expansion nested too deeply".into());
    }
    skip_continuations(input)?;
    let part = match input.peek() {
        Some('(') => {
            if logical_sequence(input, "((")? {
                let expression = arithmetic_word(input, depth + 1)?;
                word.push(Part::Arithmetic(expression), quoted);
                return Ok(());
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
        Some(ch) if matches!(ch, '#' | '-' | '$') || ch.is_ascii_digit() => Part::Variable {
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
                input
                    .next_if_eq(&'}')
                    .ok_or("unsupported braced parameter operator")?;
                word.push(
                    Part::Positional {
                        star: symbol == '*',
                    },
                    quoted,
                );
                return Ok(());
            }
            if input.next_if_eq(&'#').is_some() {
                skip_continuations(input)?;
                if input.next_if_eq(&'}').is_none() {
                    let name = parameter_name(input)?.ok_or("expected a parameter after ${#")?;
                    input
                        .next_if_eq(&'}')
                        .ok_or("expected } after parameter length")?;
                    word.push(Part::Length(name), quoted);
                } else {
                    word.push(
                        Part::Variable {
                            name: "#".into(),
                            default: None,
                            if_empty: false,
                            operator: ParameterOperator::Default,
                        },
                        quoted,
                    );
                }
                return Ok(());
            }
            let name = parameter_name(input)?.ok_or("unsupported braced parameter")?;
            if input.next_if_eq(&'[').is_some() {
                skip_continuations(input)?;
                let index = if input.next_if_eq(&'@').is_some() {
                    ArrayIndex::All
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
                if !logical_sequence(input, "]}")? {
                    return Err("expected ]} after array index".into());
                }
                word.push(Part::Array { name, index }, quoted);
                return Ok(());
            }
            if let Some(op) = input.next_if(|ch| matches!(ch, '#' | '%')) {
                skip_continuations(input)?;
                let longest = input.next_if_eq(&op).is_some();
                // Outer double quotes protect the result, not the pattern (2.6.2).
                let pattern = parameter_word(input, false, depth + 1)?;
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
                Some(parameter_word(input, quoted, depth + 1)?)
            } else if if_empty {
                return Err("unsupported braced parameter operator".into());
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

fn parameter_word(input: &mut Source<'_>, quoted: bool, depth: usize) -> ParseResult<Word> {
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
            '$' => parameter_at(input, &mut word, quoted, depth)?,
            '\'' if !quoted => word.push(Part::Literal(single_quoted(input)?), true),
            '"' => double_quoted(input, &mut word, depth)?,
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

fn arithmetic_word(input: &mut Source<'_>, depth: usize) -> ParseResult<Word> {
    let mut expression = Word::default();
    let mut parentheses = 0usize;
    while let Some(ch) = input.next() {
        match ch {
            ')' if parentheses == 0 => {
                skip_continuations(input)?;
                if input.next_if_eq(&')').is_some() {
                    return Ok(expression);
                }
                return Err("expected )) after arithmetic expression".into());
            }
            '(' => {
                parentheses += 1;
                literal(&mut expression, ch, true);
            }
            ')' => {
                parentheses -= 1;
                literal(&mut expression, ch, true);
            }
            '$' => parameter_at(input, &mut expression, true, depth)?,
            '`' => backquoted(input, &mut expression, true)?,
            '\\' if input.next_if_eq(&'\n').is_some() => {}
            _ => literal(&mut expression, ch, true),
        }
    }
    Err(ParseError::Incomplete("unclosed arithmetic expansion"))
}

fn backquoted(input: &mut Source<'_>, word: &mut Word, quoted: bool) -> ParseResult<()> {
    let depth = input
        .substitutions
        .ok_or("command substitution is not supported here")?;
    if depth >= 16 {
        return Err("command substitutions nested too deeply".into());
    }
    let mut source = String::new();
    while let Some(ch) = input.next() {
        match ch {
            '`' => {
                let mut nested = Source::new(&source, Some(depth + 1));
                nested.encoding = input.encoding.clone();
                nested.character_locale = input.character_locale;
                list(&mut nested, &[], 0)?;
                nested.require_here_documents()?;
                word.push(Part::Substitution(source), quoted);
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
    if depth >= 16 {
        return Err("command substitutions nested too deeply".into());
    }
    input.next(); // '('
    let start = input.clone();
    let alias_next = std::mem::take(&mut input.alias_next);
    input.substitutions = Some(depth + 1);
    let pending = std::mem::take(&mut input.pending_here);
    // Alias expansion must participate in delimiter detection: an alias may
    // introduce a here-document whose body contains a literal right parenthesis.
    list(input, &[")"], 0)?;
    input.require_here_documents()?;
    if input.peek().is_none() {
        return Err(ParseError::Incomplete("unclosed command substitution"));
    }
    if input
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
    let mut remaining = input.physical_offset - start.physical_offset;
    for before in &start.replacements {
        let after = input
            .replacements
            .iter()
            .find(|frame| frame.id == before.id);
        remaining += remaining_bytes(before) - after.map_or(0, remaining_bytes);
    }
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
    word.push(Part::Substitution(source), quoted);
    Ok(())
}

fn continued_name(input: &mut Source<'_>) -> ParseResult<Option<String>> {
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

#[cfg(test)]
mod continuation_tests {
    use super::*;

    #[test]
    fn compound_prefix_advances_only_past_complete_statements_and_here_documents() {
        let mut state = ParseContinuation::default();
        let mut source = String::new();
        for (line, saved_statements) in [
            ("{\n", 0),
            (":\n", 1),
            ("cat <<END\n", 1),
            (") }\n", 1),
            ("END\n", 2),
            ("printf '%s' \\\n", 2),
            ("  continued\n", 3),
        ] {
            source.push_str(line);
            assert!(matches!(
                parse_with_aliases(
                    &source,
                    None,
                    true,
                    Default::default(),
                    None,
                    1,
                    Some(&mut state)
                ),
                Err(ParseError::Incomplete(_))
            ));
            let prefixes = state.prefixes.get_mut();
            assert_eq!(prefixes.len(), 1);
            assert_eq!(
                prefixes.values().next().unwrap().script.len(),
                saved_statements
            );
        }
        source.push_str("}\n");
        let resumed = parse_with_aliases(
            &source,
            None,
            false,
            Default::default(),
            None,
            1,
            Some(&mut state),
        )
        .ok()
        .unwrap();
        assert_eq!(
            serde_json::to_value(resumed).unwrap(),
            serde_json::to_value(parse(&source).ok().unwrap()).unwrap()
        );
        assert!(state.prefixes.get_mut().is_empty());
    }
}
