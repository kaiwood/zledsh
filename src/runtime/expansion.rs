use std::ffi::{CStr, CString, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};

use super::{DEFAULT_IFS, Invocation, direct_name, valid_name};
use crate::diagnostics::ParameterMessage;
use crate::syntax::{self, ArrayIndex, ParameterOperator, Part, Word};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Origin {
    Literal,
    Quoted,
    Expansion,
}

struct Fragment {
    text: Vec<u8>,
    origin: Origin,
}

type Field = Vec<Fragment>;

fn login_home(login: &str) -> Option<Vec<u8>> {
    let login = CString::new(login).ok()?;
    with_passwd_buffer(|buffer| {
        let mut entry = std::mem::MaybeUninit::<libc::passwd>::uninit();
        let mut found = std::ptr::null_mut();
        // SAFETY: all pointers reference writable storage or the live C string.
        let status = unsafe {
            libc::getpwnam_r(
                login.as_ptr(),
                entry.as_mut_ptr(),
                buffer.as_mut_ptr().cast(),
                buffer.len(),
                &mut found,
            )
        };
        if status != 0 {
            return Err(status);
        }
        if found.is_null() {
            return Ok(None);
        }
        // SAFETY: getpwnam_r succeeded and found points to the initialized entry.
        let home = unsafe { (*found).pw_dir };
        if home.is_null() {
            return Ok(None);
        }
        // SAFETY: pw_dir points into the live result buffer.
        Ok(Some(unsafe { CStr::from_ptr(home) }.to_bytes().to_vec()))
    })
}

fn with_passwd_buffer(
    mut lookup: impl FnMut(&mut [u8]) -> Result<Option<Vec<u8>>, libc::c_int>,
) -> Option<Vec<u8>> {
    let mut buffer = vec![0u8; 1024];
    loop {
        match lookup(&mut buffer) {
            Ok(home) => return home,
            Err(libc::ERANGE) => {
                let additional = buffer.len();
                buffer.try_reserve_exact(additional).ok()?;
                buffer.resize(buffer.len() + additional, 0);
            }
            Err(_) => return None,
        }
    }
}

fn field_bytes(field: Field) -> Vec<u8> {
    field.into_iter().flat_map(|part| part.text).collect()
}

fn field_text(field: Field) -> Result<String, String> {
    String::from_utf8(field_bytes(field)).map_err(|_| "expected UTF-8 text".into())
}

pub(super) fn ifs_delimiters<'a>(
    ifs: &'a [u8],
    locale: Option<&crate::locale::Locale>,
) -> Vec<&'a [u8]> {
    if let Some(locale) = locale {
        let mut offset = 0;
        locale
            .character_lengths(ifs)
            .into_iter()
            .filter_map(|length| {
                let start = offset;
                offset += length.max(1);
                (length != 0).then(|| &ifs[start..offset])
            })
            .collect()
    } else {
        ifs.iter()
            .filter(|byte| byte.is_ascii())
            .map(std::slice::from_ref)
            .collect()
    }
}

fn split_field(
    field: Field,
    delimiters: &[&[u8]],
    locale: Option<&crate::locale::Locale>,
) -> Vec<Field> {
    // POSIX.1-2024 2.6.5: IFS whitespace can precede a non-whitespace
    // delimiter as part of the same terminator. Only the latter forces a field.
    let mut output = Vec::new();
    let mut candidate = Field::new();
    let mut whitespace = false;
    for part in field {
        if part.origin != Origin::Expansion {
            if whitespace && !candidate.is_empty() {
                output.push(std::mem::take(&mut candidate));
            }
            whitespace = false;
            candidate.push(part);
            continue;
        }
        for bytes in crate::locale::characters(&part.text, locale) {
            if !delimiters.contains(&bytes) {
                if whitespace && !candidate.is_empty() {
                    output.push(std::mem::take(&mut candidate));
                }
                whitespace = false;
                if let Some(last) = candidate
                    .last_mut()
                    .filter(|last| last.origin == Origin::Expansion)
                {
                    last.text.extend_from_slice(bytes);
                } else {
                    candidate.push(Fragment {
                        text: bytes.to_vec(),
                        origin: Origin::Expansion,
                    });
                }
            } else if matches!(bytes, b" " | b"\t" | b"\n") {
                whitespace = true;
            } else {
                output.push(std::mem::take(&mut candidate));
                whitespace = false;
            }
        }
    }
    if !candidate.is_empty() {
        output.push(candidate);
    }
    output
}

impl<'a> Invocation<'a> {
    pub(super) fn expand_pattern(
        &mut self,
        word: &Word,
        status: &mut Option<u8>,
    ) -> Result<crate::pattern::TextPattern, String> {
        let fields = self.expand_parts(word, status, false, false)?;
        let chars = fields.iter().enumerate().flat_map(|(index, field)| {
            (index != 0)
                .then_some((b' ', false))
                .into_iter()
                .chain(field.iter().flat_map(|part| {
                    let quoted = part.origin == Origin::Quoted;
                    part.text.iter().copied().map(move |ch| (ch, quoted))
                }))
        });
        crate::pattern::TextPattern::compile(chars)
    }

    pub(super) fn expand_regex(&mut self, word: &Word) -> Result<String, String> {
        let fields = self.expand_parts(word, &mut None, false, false)?;
        let mut regex = String::new();
        for (index, field) in fields.iter().enumerate() {
            if index != 0 {
                regex.push(' ');
            }
            for part in field {
                let text = std::str::from_utf8(&part.text).map_err(|_| "expected UTF-8 regex")?;
                if part.origin == Origin::Quoted {
                    regex.push_str(&crate::condition::quote_regex(text));
                } else {
                    regex.push_str(text);
                }
            }
        }
        Ok(regex)
    }

    pub fn parameter_text(&mut self, value: &str) -> Result<String, String> {
        let source = self
            .source_encoding
            .encode(value.as_bytes())
            .expect("UTF-8 parameter text");
        self.expand(&crate::syntax::parameter_text(&source)?, &mut None)
            .map(|fields| fields.join(" "))
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    pub(super) fn parameter_bytes(&mut self, value: &[u8]) -> Result<Vec<u8>, String> {
        let source = self
            .source_encoding
            .encode(value)
            .map_err(|err| err.to_string())?;
        self.expand_bytes(&crate::syntax::parameter_text(&source)?, &mut None)
            .map(|fields| fields.join(&b' '))
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    pub fn expand_prompt(&mut self, value: &str) -> Result<String, String> {
        let source = self
            .source_encoding
            .encode(value.as_bytes())
            .expect("UTF-8 prompt text");
        self.expand(
            &syntax::here_word(
                &source,
                self.source_encoding.clone(),
                self.character_locale().as_ref(),
            )?,
            &mut None,
        )
        .map(|fields| fields.join(" "))
    }

    pub(super) fn expand_words(
        &mut self,
        words: &[Word],
        status: &mut Option<u8>,
    ) -> Result<Vec<OsString>, String> {
        let mut fields = Vec::new();
        for word in words {
            self.expand_argument(word, status, &mut fields)?;
        }
        Ok(fields)
    }

    pub(super) fn expand_command_words(
        &mut self,
        words: &[Word],
        status: &mut Option<u8>,
    ) -> Result<Vec<OsString>, String> {
        let mut fields = Vec::new();
        for word in words {
            if word.assignment
                && matches!(
                    direct_name(&fields, self.functions.contains_key("command")),
                    Some("export" | "local" | "readonly")
                )
            {
                fields.extend(
                    self.expand_assignment(word, status)?
                        .into_iter()
                        .map(OsString::from_vec),
                );
            } else {
                self.expand_argument(word, status, &mut fields)?;
            }
        }
        Ok(fields)
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    pub(crate) fn expand_vi_word(&mut self, source: &[u8]) -> Result<Vec<OsString>, String> {
        let source = self
            .source_encoding
            .encode(source)
            .map_err(|err| err.to_string())?;
        let locale = self.character_locale();
        let word = syntax::editor_word(&source, self.source_encoding.clone(), locale.as_ref())
            .map_err(|err| err.message().to_owned())?;
        let mut output = Vec::new();
        self.expand_argument_fields(&word, &mut None, &mut output, true)?;
        Ok(output)
    }

    pub(super) fn expand_argument(
        &mut self,
        word: &Word,
        status: &mut Option<u8>,
        output: &mut Vec<OsString>,
    ) -> Result<(), String> {
        if let Some(alternatives) = crate::brace::alternatives(word)? {
            if self.agent_command() {
                return Err("brace expansion must be submitted by the user".into());
            }
            for alternative in alternatives {
                self.expand_argument_fields(&alternative, status, output, false)?;
            }
            return Ok(());
        }
        self.expand_argument_fields(word, status, output, false)
    }

    fn expand_argument_fields(
        &mut self,
        word: &Word,
        status: &mut Option<u8>,
        output: &mut Vec<OsString>,
        force_glob: bool,
    ) -> Result<(), String> {
        let fields = self.expand_parts(word, status, true, false)?;
        let ifs = self.variable_os("IFS");
        let ifs = ifs
            .as_deref()
            .map_or(DEFAULT_IFS.as_bytes(), OsStrExt::as_bytes);
        let locale = if ifs.is_empty() || ifs == DEFAULT_IFS.as_bytes() {
            None
        } else {
            self.character_locale()
        };
        let delimiters = ifs_delimiters(ifs, locale.as_ref());
        for field in fields {
            for field in split_field(field, &delimiters, locale.as_ref()) {
                if self.options.noglob && !force_glob && !self.agent_command() {
                    output.push(OsString::from_vec(field_bytes(field)));
                    continue;
                }
                let chars = field.iter().flat_map(|part| {
                    let quoted = part.origin == Origin::Quoted;
                    part.text.iter().copied().map(move |ch| (ch, quoted))
                });
                if let Some(pattern) = crate::pathname::pattern(chars, self.options.globstar)? {
                    if self.agent_command() {
                        return Err("pathname expansion must be submitted by the user".into());
                    }
                    let matches = self.with_matching_locale(|| crate::pathname::expand(pattern));
                    if !matches.is_empty() {
                        output.extend(matches);
                        continue;
                    }
                }
                output.push(OsString::from_vec(field_bytes(field)));
            }
        }
        Ok(())
    }

    pub(super) fn expand(
        &mut self,
        word: &Word,
        status: &mut Option<u8>,
    ) -> Result<Vec<String>, String> {
        self.expand_parts(word, status, false, false)?
            .into_iter()
            .map(field_text)
            .collect()
    }

    pub(super) fn expand_bytes(
        &mut self,
        word: &Word,
        status: &mut Option<u8>,
    ) -> Result<Vec<Vec<u8>>, String> {
        Ok(self
            .expand_parts(word, status, false, false)?
            .into_iter()
            .map(field_bytes)
            .collect())
    }

    pub(super) fn expand_assignment(
        &mut self,
        word: &Word,
        status: &mut Option<u8>,
    ) -> Result<Vec<Vec<u8>>, String> {
        Ok(self
            .expand_parts(word, status, false, true)?
            .into_iter()
            .map(field_bytes)
            .collect())
    }

    pub(super) fn evaluate_arithmetic(
        &mut self,
        expression: &Word,
        status: &mut Option<u8>,
    ) -> Result<i64, String> {
        let expression = self.expand(expression, status)?.join(" ");
        self.evaluate_arithmetic_text(&expression)
    }

    pub(super) fn evaluate_arithmetic_text(&mut self, expression: &str) -> Result<i64, String> {
        let mut unset = None;
        let result = crate::arithmetic::evaluate(expression, |name, assignment| {
            if let Some(value) = assignment {
                self.assign_value(name, value.to_string())
                    .map_err(|_| "assignment to a read-only variable")?;
                Ok(None)
            } else {
                let value = self.variable_os(name);
                if self.options.nounset && value.is_none() {
                    unset = Some(format!(
                        "{name}: {}",
                        self.parameter_message(ParameterMessage::Unset)
                    ));
                    return Err("unset arithmetic parameter");
                }
                value
                    .map(OsString::into_string)
                    .transpose()
                    .map_err(|_| "arithmetic variable is not an integer")
            }
        });
        if let Some(error) = unset {
            return Err(self.parameter_error(error));
        }
        result.map_err(str::to_owned)
    }

    fn parameter_value(&self, name: &str) -> Option<OsString> {
        if name == "-" {
            Some(self.options.letters().into())
        } else if name == "#" {
            Some(self.args.len().to_string().into())
        } else if name == "$" {
            Some(self.shell_pid.to_string().into())
        } else if name == "?" {
            Some(self.status.to_string().into())
        } else if name == "!" {
            self.last_background_pid().map(|pid| pid.to_string().into())
        } else if let Ok(index) = name.parse::<usize>() {
            if index == 0 {
                Some(OsString::from_vec(self.arg0.clone()))
            } else {
                self.args.get(index - 1).cloned().map(OsString::from_vec)
            }
        } else {
            self.variable_os(name)
        }
    }

    fn require_parameter<T>(&mut self, name: &str, value: Option<T>) -> Result<Option<T>, String> {
        if self.options.nounset && value.is_none() {
            let message = self.parameter_message(ParameterMessage::Unset);
            return Err(self.parameter_error(format!("{name}: {message}")));
        }
        Ok(value)
    }

    pub(super) fn parameter_error(&mut self, message: String) -> String {
        if (!self.options.interactive || self.shell_worker) && !self.agent_command() {
            self.exited = true;
        }
        message
    }

    fn expand_parts(
        &mut self,
        word: &Word,
        status: &mut Option<u8>,
        field_splitting: bool,
        assignment: bool,
    ) -> Result<Vec<Field>, String> {
        if !crate::stack::available() {
            return Err(crate::stack::EXHAUSTED.into());
        }
        let mut fields = Vec::new();
        let mut field = Field::new();
        for part in &word.parts {
            let origin = if part.quoted {
                Origin::Quoted
            } else {
                Origin::Expansion
            };
            let bytes = |text| Fragment { text, origin };
            let fragment = |text: String| bytes(text.into_bytes());
            let protected = |text: &str| Fragment {
                text: text.as_bytes().to_vec(),
                origin: Origin::Quoted,
            };
            match &part.kind {
                Part::Literal(text) => field.push(Fragment {
                    text: self.source_encoding.decode(text).into_owned(),
                    origin: if part.quoted {
                        Origin::Quoted
                    } else {
                        Origin::Literal
                    },
                }),
                Part::Verbatim(text) => field.push(protected(text)),
                Part::DollarQuoted(text) => field.push(Fragment {
                    text: syntax::decode_dollar_quote(
                        text,
                        &self.source_encoding,
                        |control, output| {
                            syntax::push_named_control(
                                self.character_locale().as_ref(),
                                control,
                                output,
                            )
                        },
                    )?,
                    origin: Origin::Quoted,
                }),
                Part::Tilde {
                    login,
                    assignment_only,
                    followed_by_slash,
                } => {
                    let home = if *assignment_only && !assignment {
                        None
                    } else if login.is_empty() {
                        self.variable_os("HOME").map(OsString::into_vec)
                    } else {
                        login_home(login)
                    };
                    if let Some(mut home) = home {
                        if *followed_by_slash && home.ends_with(b"/") {
                            home.pop();
                        }
                        field.push(Fragment {
                            text: home,
                            origin: Origin::Quoted,
                        });
                    } else {
                        field.push(Fragment {
                            text: format!("~{login}").into_bytes(),
                            origin: Origin::Literal,
                        });
                    }
                }
                Part::Name => field.push(bytes(self.arg0.clone())),
                Part::UnbracedPid => field.push(fragment(self.shell_pid.to_string())),
                Part::Status => field.push(fragment(self.status.to_string())),
                Part::LastBackground => {
                    let pid = self.require_parameter("!", self.last_background_pid())?;
                    field.push(fragment(pid.map(|pid| pid.to_string()).unwrap_or_default()));
                }
                Part::Positional { star } if *star && (part.quoted || !field_splitting) => {
                    // POSIX.1-2024 2.5.2: only join $* in a non-splitting context.
                    let ifs = self.variable_os("IFS");
                    let separator = ifs
                        .as_deref()
                        .map_or(DEFAULT_IFS.as_bytes(), OsStrExt::as_bytes);
                    let width = if separator.is_empty() {
                        0
                    } else {
                        self.character_locale().map_or(1, |locale| {
                            locale
                                .character_lengths(separator)
                                .first()
                                .copied()
                                .unwrap_or(0)
                        })
                    };
                    field.push(bytes(self.args.join(&separator[..width])));
                }
                Part::Positional { .. } => {
                    let Some((first, rest)) = self.args.split_first() else {
                        continue;
                    };
                    field.push(bytes(first.clone()));
                    for arg in rest {
                        fields.push(std::mem::take(&mut field));
                        field.push(bytes(arg.clone()));
                    }
                }
                Part::Array { name, index } => {
                    let array = self.arrays.get(name);
                    match index {
                        ArrayIndex::All => {
                            if let Some(array) = array {
                                let mut values = array.values();
                                let Some(first) = values.next() else { continue };
                                field.push(protected(first));
                                for value in values {
                                    fields.push(std::mem::take(&mut field));
                                    field.push(protected(value));
                                }
                            } else if let Some(value) = self.variable(name) {
                                field.push(protected(&value));
                            } else {
                                continue;
                            }
                        }
                        _ => {
                            let mut text = String::new();
                            let index = match index {
                                ArrayIndex::Number(index) => Some(*index),
                                ArrayIndex::Variable(name) => {
                                    self.variable(name).and_then(|value| value.parse().ok())
                                }
                                ArrayIndex::All => unreachable!(),
                            };
                            if let Some(index) = index {
                                if let Some(value) = array.and_then(|array| array.get(&index)) {
                                    text.push_str(value);
                                } else if index == 0 && array.is_none() {
                                    text = self.variable(name).unwrap_or_default();
                                }
                            }
                            field.push(fragment(text));
                        }
                    }
                }
                Part::Arithmetic(expression) => {
                    let value = self
                        .evaluate_arithmetic(expression, status)
                        .map_err(|error| {
                            self.parameter_error(format!("arithmetic expansion: {error}"))
                        })?;
                    field.push(fragment(value.to_string()));
                }
                Part::Substitution(source) => {
                    let (text, code) = self.substitute(source)?;
                    *status = Some(code);
                    field.push(bytes(text));
                }
                Part::Trim {
                    name,
                    pattern,
                    prefix,
                    longest,
                } => {
                    let value = self
                        .require_parameter(name, self.parameter_value(name))?
                        .unwrap_or_default();
                    let value = value.into_vec();
                    let pattern = self.expand_pattern(pattern, status)?;
                    let locale = self.matching_locale();
                    let trimmed = match &locale {
                        Some(locale) => {
                            // Keep the C/POSIX UTF-8 compatibility policy even
                            // on hosts whose C locale accepts high bytes.
                            let boundaries = (!matches!(
                                self.locale_setting("LC_CTYPE").as_str(),
                                "C" | "POSIX"
                            ))
                            .then_some(locale);
                            locale.with(|| pattern.trim(&value, *prefix, *longest, boundaries))
                        }
                        None => pattern.trim(&value, *prefix, *longest, None),
                    };
                    field.push(bytes(trimmed.to_vec()));
                }
                Part::Length(name) => {
                    let length = self
                        .require_parameter(name, self.parameter_value(name))?
                        .map_or(0, |value| {
                            let bytes = value.as_bytes();
                            self.character_locale()
                                .map_or(bytes.len(), |locale| locale.character_lengths(bytes).len())
                        });
                    field.push(fragment(length.to_string()));
                }
                Part::Variable {
                    name,
                    default,
                    if_empty,
                    operator,
                } => {
                    let value = self.parameter_value(name);
                    let value = if default.is_none() {
                        self.require_parameter(name, value)?
                    } else {
                        value
                    };
                    let value = value.filter(|value| !if_empty || !value.is_empty());
                    let alternate = *operator == ParameterOperator::Alternate;
                    if value.is_some() == alternate {
                        if matches!(
                            operator,
                            ParameterOperator::Assign | ParameterOperator::Error
                        ) {
                            let expanded = match default {
                                Some(word) => self
                                    .expand_parts(word, status, false, false)?
                                    .into_iter()
                                    .map(field_bytes)
                                    .collect::<Vec<_>>()
                                    .join(&b' '),
                                None => Vec::new(),
                            };
                            if *operator == ParameterOperator::Error {
                                let description = if expanded.is_empty() {
                                    self.parameter_message(ParameterMessage::UnsetOrNull)
                                } else {
                                    String::from_utf8_lossy(&expanded).into_owned()
                                };
                                return Err(self.parameter_error(format!("{name}: {description}")));
                            }
                            if !valid_name(name) {
                                let message =
                                    self.parameter_message(ParameterMessage::CannotAssign);
                                return Err(self.parameter_error(format!("{name}: {message}")));
                            }
                            if let Err(error) = self.assign_bytes(name, expanded.clone()) {
                                return Err(self.parameter_error(error));
                            }
                            field.push(bytes(expanded));
                            continue;
                        }
                        if let Some(default) =
                            default.as_ref().filter(|word| !word.parts.is_empty())
                        {
                            let expanded =
                                self.expand_parts(default, status, field_splitting, false)?;
                            if !field_splitting && expanded.len() > 1 {
                                let text = expanded
                                    .into_iter()
                                    .map(field_bytes)
                                    .collect::<Vec<_>>()
                                    .join(&b' ');
                                field.push(bytes(text));
                                continue;
                            }
                            let mut expanded = expanded.into_iter();
                            if let Some(first) = expanded.next() {
                                let append = |field: &mut Field, parts: Field| {
                                    field.extend(parts.into_iter().map(|mut part| {
                                        if part.origin == Origin::Literal {
                                            part.origin = origin;
                                        }
                                        part
                                    }));
                                };
                                append(&mut field, first);
                                for next in expanded {
                                    fields.push(std::mem::take(&mut field));
                                    append(&mut field, next);
                                }
                            }
                            continue;
                        }
                        field.push(fragment(String::new()));
                    } else {
                        field.push(bytes(
                            value
                                .filter(|_| !alternate)
                                .map(OsString::into_vec)
                                .unwrap_or_default(),
                        ));
                    }
                }
            }
        }
        if !field.is_empty() {
            fields.push(field);
        }
        Ok(fields)
    }
}

#[cfg(test)]
mod login_tests {
    use super::with_passwd_buffer;

    #[test]
    fn retries_passwd_records_larger_than_one_mib() {
        let home = with_passwd_buffer(|buffer| {
            if buffer.len() < 1_100_000 {
                Err(libc::ERANGE)
            } else {
                Ok(Some(b"/home/fixture".to_vec()))
            }
        });
        assert_eq!(home.as_deref(), Some(b"/home/fixture".as_slice()));
    }
}
