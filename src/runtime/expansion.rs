use std::ffi::{CStr, CString, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};

use super::variables::Scalar;
use std::rc::Rc;

use super::{DEFAULT_IFS, Invocation, direct_name, valid_name};
use crate::diagnostics::ParameterMessage;
use crate::syntax::{self, ArrayIndex, ParameterOperator, Part, Substring, SubstringTarget, Word};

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

fn append_values(
    fields: &mut Vec<Field>,
    field: &mut Field,
    values: impl IntoIterator<Item = Vec<u8>>,
    origin: Origin,
) {
    let mut values = values.into_iter();
    if let Some(text) = values.next() {
        field.push(Fragment { text, origin });
        for text in values {
            fields.push(std::mem::take(field));
            field.push(Fragment { text, origin });
        }
    }
}

fn substring_start(offset: i64, end: i128) -> Option<i128> {
    let offset = i128::from(offset);
    let start = if offset < 0 { end + offset } else { offset };
    (0..=end).contains(&start).then_some(start)
}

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
                    Some("export" | "local" | "readonly" | "typeset" | "declare")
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
                if self.options.noglob && !force_glob {
                    output.push(OsString::from_vec(field_bytes(field)));
                    continue;
                }
                let chars = field.iter().flat_map(|part| {
                    let quoted = part.origin == Origin::Quoted;
                    part.text.iter().copied().map(move |ch| (ch, quoted))
                });
                if let Some(pattern) = crate::pathname::pattern(chars, self.options.globstar)? {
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

    pub(super) fn let_builtin(
        &mut self,
        args: &[OsString],
        stderr: &super::descriptors::Descriptor,
    ) -> u8 {
        let args = if args.first().is_some_and(|arg| arg == "--") {
            &args[1..]
        } else {
            args
        };
        let result = if args.is_empty() {
            Err("expected an arithmetic expression".into())
        } else {
            args.iter().try_fold(true, |_, arg| {
                self.evaluate_arithmetic_mode(
                    arg.to_str().ok_or("arithmetic operand is not text")?,
                    true,
                )
                .map(crate::arithmetic::Number::is_zero)
            })
        };
        match result {
            Ok(zero) => u8::from(zero),
            Err(error) => {
                self.report_utility(stderr, "let", &error);
                2
            }
        }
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
        self.evaluate_arithmetic_mode(expression, false)?
            .integer()
            .map_err(str::to_owned)
    }

    pub(super) fn evaluate_arithmetic_mode(
        &mut self,
        expression: &str,
        extended: bool,
    ) -> Result<crate::arithmetic::Number, String> {
        let mut unset = None;
        let result = crate::arithmetic::evaluate_mode(expression, extended, |name, assignment| {
            if let Some(value) = assignment {
                self.assign_value(name, value.to_string())
                    .map_err(|_| "assignment to a read-only variable")?;
                Ok(None)
            } else {
                let value = self.raw_variable_os(name);
                if self.options.nounset && value.is_none() {
                    unset = Some(format!(
                        "{name}: {}",
                        self.parameter_message(ParameterMessage::Unset)
                    ));
                    return Err("unset arithmetic parameter");
                }
                value.map(OsString::into_string).transpose().map_err(|_| {
                    if extended {
                        "arithmetic variable is not text"
                    } else {
                        "arithmetic variable is not an integer"
                    }
                })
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

    fn parameter_snapshot(&self, name: &str) -> Option<Rc<Scalar>> {
        if !self.numeric_attributes.contains_key(name) {
            if let Some(value) = self.variables.get(name) {
                return Some(Rc::clone(value));
            }
        }
        self.parameter_value(name)
            .map(|value| Scalar::shared(value.into_vec()))
    }

    // None means byte indices are character indices. Consult the current shell
    // locale, not the startup source encoding: LC_CTYPE can change mid-script.
    fn scalar_widths(&self, value: &Scalar) -> Option<Vec<usize>> {
        let ctype = self.locale_setting("LC_CTYPE");
        if matches!(ctype.as_str(), "C" | "POSIX") {
            return None;
        }
        let locale = crate::locale::Locale::new(&ctype, "C")?;
        if value.is_ascii() && locale.is_utf8() {
            None
        } else {
            Some(locale.character_lengths(&value.bytes))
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
        if !self.options.interactive || self.shell_worker {
            self.exited = true;
        }
        message
    }

    fn array_element(&self, name: &str, index: &ArrayIndex) -> Option<OsString> {
        if let Some(array) = self.associative_arrays.get(name) {
            return match index {
                ArrayIndex::Number(index) => array.get(&index.to_string()),
                ArrayIndex::Variable(key) => array.get(key),
                ArrayIndex::All { .. } => None,
            }
            .map(OsString::from);
        }
        let index = match index {
            ArrayIndex::Number(index) => *index,
            ArrayIndex::Variable(name) => self.variable(name)?.parse().ok()?,
            ArrayIndex::All { .. } => unreachable!(),
        };
        match self.arrays.get(name) {
            Some(array) => array.get(&index).map(OsString::from),
            None if index == 0 => self.variable_os(name),
            None => None,
        }
    }

    fn join_values(&self, values: &[Vec<u8>]) -> Vec<u8> {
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
        values.join(&separator[..width])
    }

    fn substring_bound(&mut self, word: &Word, status: &mut Option<u8>) -> Result<i64, String> {
        let result = self.expand(word, status).and_then(|parts| {
            let expression = parts.join(" ");
            if expression.trim().is_empty() {
                Ok(0)
            } else {
                self.evaluate_arithmetic_text(&expression)
            }
        });
        result.map_err(|error| self.parameter_error(format!("substring expansion: {error}")))
    }

    fn substring_length(
        &mut self,
        slice: &Substring,
        status: &mut Option<u8>,
    ) -> Result<Option<i64>, String> {
        slice
            .length
            .as_ref()
            .map(|word| self.substring_bound(word, status))
            .transpose()
    }

    fn substring_list_bounds(
        &mut self,
        slice: &Substring,
        end: i128,
        status: &mut Option<u8>,
    ) -> Result<Option<(usize, usize)>, String> {
        let offset = self.substring_bound(&slice.offset, status)?;
        let Some(start) = substring_start(offset, end) else {
            return Ok(None);
        };
        let count = match self.substring_length(slice, status)? {
            Some(length) if length < 0 => {
                return Err(
                    self.parameter_error("substring expansion: negative list length".into())
                );
            }
            Some(length) => usize::try_from(length).unwrap_or(usize::MAX),
            None => usize::MAX,
        };
        Ok((start < end).then_some((start as usize, count)))
    }

    fn expand_substring(
        &mut self,
        slice: &Substring,
        status: &mut Option<u8>,
    ) -> Result<Vec<Vec<u8>>, String> {
        let (name, value) = match &slice.target {
            SubstringTarget::Positional { .. } => {
                let bounds =
                    self.substring_list_bounds(slice, self.args.len() as i128 + 1, status)?;
                return Ok(match bounds {
                    Some((start, count)) => std::iter::once(&self.arg0)
                        .chain(&self.args)
                        .skip(start)
                        .take(count)
                        .cloned()
                        .collect(),
                    None => Vec::new(),
                });
            }
            SubstringTarget::Array {
                name,
                index: ArrayIndex::All { .. },
            } => {
                let scalar = if self.arrays.contains_key(name) {
                    None
                } else {
                    self.variable_os(name)
                };
                let last = self
                    .arrays
                    .get(name)
                    .and_then(|array| array.last_key_value().map(|(&key, _)| key))
                    .or_else(|| scalar.as_ref().map(|_| 0));
                let Some(last) = last else {
                    return Ok(Vec::new());
                };
                let Some((start, count)) =
                    self.substring_list_bounds(slice, last as i128 + 1, status)?
                else {
                    return Ok(Vec::new());
                };
                return Ok(match scalar {
                    Some(value) => std::iter::once(value.into_vec()).take(count).collect(),
                    None => self
                        .arrays
                        .get(name)
                        .into_iter()
                        .flat_map(|array| array.range(start..))
                        .take(count)
                        .map(|(_, value)| value.as_bytes().to_vec())
                        .collect(),
                });
            }
            SubstringTarget::Scalar(name) => {
                let value = if self.arrays.contains_key(name) {
                    self.array_element(name, &ArrayIndex::Number(0))
                        .map(|value| Scalar::shared(value.into_vec()))
                } else {
                    self.parameter_snapshot(name)
                };
                (name, value)
            }
            SubstringTarget::Array { name, index } => (
                name,
                self.array_element(name, index)
                    .map(|value| Scalar::shared(value.into_vec())),
            ),
        };
        let Some(value) = self.require_parameter(name, value)? else {
            return Ok(vec![Vec::new()]);
        };
        Ok(vec![self.substring_scalar(slice, &value, status)?])
    }

    fn substring_scalar(
        &mut self,
        slice: &Substring,
        value: &Scalar,
        status: &mut Option<u8>,
    ) -> Result<Vec<u8>, String> {
        let offset = self.substring_bound(&slice.offset, status)?;
        let widths = self.scalar_widths(value);
        let end = widths.as_ref().map_or(value.bytes.len(), Vec::len) as i128;
        let Some(start) = substring_start(offset, end) else {
            return Ok(Vec::new());
        };
        let stop = match self.substring_length(slice, status)? {
            Some(length) if length < 0 => end + i128::from(length),
            Some(length) => (start + i128::from(length)).min(end),
            None => end,
        };
        if stop < start {
            return Err(self.parameter_error("substring expansion: end precedes offset".into()));
        }
        let (start, stop) = (start as usize, stop as usize);
        let (first, last) = match widths {
            Some(widths) => {
                let first = widths[..start]
                    .iter()
                    .map(|&width| width.max(1))
                    .sum::<usize>();
                let len = widths[start..stop]
                    .iter()
                    .map(|&width| width.max(1))
                    .sum::<usize>();
                (first, first + len)
            }
            None => (start, stop),
        };
        Ok(value.bytes[first..last].to_vec())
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
                    field.push(bytes(self.join_values(&self.args)));
                }
                Part::Positional { .. } => {
                    append_values(&mut fields, &mut field, self.args.iter().cloned(), origin);
                }
                Part::Substring(slice) => {
                    let values = self.expand_substring(slice, status)?;
                    let star = matches!(
                        slice.target,
                        SubstringTarget::Positional { star: true }
                            | SubstringTarget::Array {
                                index: ArrayIndex::All { star: true },
                                ..
                            }
                    );
                    if star && (part.quoted || !field_splitting) {
                        field.push(bytes(self.join_values(&values)));
                    } else {
                        append_values(&mut fields, &mut field, values, origin);
                    }
                }
                Part::Array { name, index } => {
                    let array = self.arrays.get(name);
                    match index {
                        ArrayIndex::All { .. } => {
                            if let Some(array) = array {
                                let mut values = array.values();
                                let Some(first) = values.next() else { continue };
                                field.push(protected(first));
                                for value in values {
                                    fields.push(std::mem::take(&mut field));
                                    field.push(protected(value));
                                }
                            } else if let Some(array) = self.associative_arrays.get(name) {
                                if let ArrayIndex::All { star: true } = index {
                                    let values = array
                                        .values()
                                        .map(|value| value.as_bytes().to_vec())
                                        .collect::<Vec<_>>();
                                    field.push(bytes(self.join_values(&values)));
                                } else {
                                    append_values(
                                        &mut fields,
                                        &mut field,
                                        array.values().map(|value| value.as_bytes().to_vec()),
                                        Origin::Quoted,
                                    );
                                }
                            } else if let Some(value) = self.variable(name) {
                                field.push(protected(&value));
                            } else {
                                continue;
                            }
                        }
                        _ => {
                            let text = self
                                .array_element(name, index)
                                .and_then(|value| value.into_string().ok())
                                .unwrap_or_default();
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
                Part::Substitution {
                    source,
                    file_candidate,
                } => {
                    let (text, code) = self.substitute(source, *file_candidate)?;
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
                    if let Some(array) = self.associative_arrays.get(name) {
                        field.push(fragment(array.len().to_string()));
                        continue;
                    }
                    let length = self
                        .require_parameter(name, self.parameter_snapshot(name))?
                        .map_or(0, |value| {
                            self.scalar_widths(&value)
                                .map_or(value.bytes.len(), |widths| widths.len())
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
