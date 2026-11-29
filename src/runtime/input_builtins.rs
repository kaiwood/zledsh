use std::ffi::OsString;
use std::io::BufRead;
use std::os::unix::ffi::OsStrExt;

use super::descriptors::{Descriptor, Descriptors};
use super::expansion::ifs_delimiters;
use super::{DEFAULT_IFS, Invocation, text_operands, valid_name};

impl<'a> Invocation<'a> {
    pub(super) fn read(
        &mut self,
        args: &[OsString],
        input: &mut dyn BufRead,
        descriptors: &Descriptors,
    ) -> Result<bool, String> {
        let mut raw = false;
        let mut delimiter = b'\n';
        let mut names = args;
        while let [flag, rest @ ..] = names {
            let flag = flag.as_bytes();
            if flag == b"--" {
                names = rest;
                break;
            }
            let Some(mut group) = flag.strip_prefix(b"-").filter(|bytes| !bytes.is_empty()) else {
                break;
            };
            names = rest;
            while let [option, attached @ ..] = group {
                match option {
                    b'r' => raw = true,
                    b'd' => {
                        let value = if attached.is_empty() {
                            let (value, rest) =
                                names.split_first().ok_or("-d requires a delimiter")?;
                            names = rest;
                            value.as_bytes()
                        } else {
                            attached
                        };
                        delimiter = match value {
                            [] => 0,
                            [byte] => *byte,
                            _ => return Err("-d requires one byte or an empty delimiter".into()),
                        };
                        break;
                    }
                    _ => return Err("expected read [-r] [-d delimiter] name [name ...]".into()),
                }
                group = attached;
            }
        }
        let names = text_operands(names)?;
        if names.is_empty() || names.iter().any(|name| !valid_name(name)) {
            return Err("expected read [-r] [-d delimiter] name [name ...]".into());
        }
        let ifs = self.variable_os("IFS");
        let ifs = ifs
            .as_deref()
            .map_or(DEFAULT_IFS.as_bytes(), OsStrExt::as_bytes);
        let locale = self.character_locale();
        let mut bytes = Vec::new();
        let mut spans = Vec::new();
        let mut push = |character: &[u8], escaped| {
            spans.push((character.len(), escaped));
            bytes.extend_from_slice(character);
        };
        let mut line = Vec::new();
        let complete = 'lines: loop {
            line.clear();
            input
                .read_until(delimiter, &mut line)
                .map_err(|error| error.to_string())?;
            let terminated = line.last() == Some(&delimiter);
            if terminated {
                line.pop();
            }
            if line.contains(&0) {
                return Err("input contains a NUL byte".into());
            }
            let mut chars = crate::locale::characters(&line, locale.as_ref());
            while let Some(ch) = chars.next() {
                if ch == b"\\" && !raw {
                    match chars.next() {
                        Some(escaped) => {
                            if ifs.is_empty() {
                                push(ch, true);
                            }
                            push(escaped, true);
                        }
                        None if terminated => {
                            #[cfg(any(target_os = "macos", target_os = "linux"))]
                            if self.options.interactive
                                && delimiter == b'\n'
                                && descriptors[0].is_terminal()
                                && !self.agent_command()
                            {
                                let prompt = crate::prompt::render(self, true, 0);
                                let _ = descriptors[2].write(&prompt);
                            }
                            continue 'lines;
                        }
                        None => {
                            if ifs.is_empty() {
                                push(ch, true);
                            }
                            break 'lines false;
                        }
                    }
                } else {
                    push(ch, false);
                }
            }
            break terminated;
        };
        let delimiters = ifs_delimiters(ifs, locale.as_ref());
        let characters = spans
            .into_iter()
            .scan(bytes.as_slice(), |tail, (width, escaped)| {
                let (character, rest) = tail.split_at(width);
                *tail = rest;
                Some((character, escaped))
            })
            .collect::<Vec<_>>();
        let fields = crate::read_fields::split(&characters, &delimiters, names.len());
        for (name, value) in names.iter().zip(fields) {
            self.assign_bytes(name, value)?;
        }
        Ok(complete)
    }

    pub(super) fn getopts(&mut self, args: &[String], stderr: &Descriptor) -> Result<u8, String> {
        let args = match args {
            [delimiter, rest @ ..] if delimiter == "--" => rest,
            _ => args,
        };
        let [spec, name, explicit @ ..] = args else {
            return Err("expected getopts optstring name [arg ...]".into());
        };
        if !valid_name(name) {
            return Err("expected a variable name".into());
        }
        for target in [name.as_str(), "OPTARG", "OPTIND"] {
            self.ensure_writable(target)?;
        }
        let index = self
            .variable("OPTIND")
            .and_then(|value| value.parse::<usize>().ok())
            .filter(|index| *index > 0)
            .unwrap_or(1);
        let converted;
        let parameters = if explicit.is_empty() {
            converted = self
                .args
                .iter()
                .cloned()
                .map(String::from_utf8)
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| "expected UTF-8 option operands")?;
            &converted
        } else {
            explicit
        };
        let step = crate::getopts::next(spec, parameters, index, self.getopts_offset);
        self.assign_value("OPTIND", step.index.to_string())?;
        self.getopts_offset = step.offset;
        if let Some(argument) = step.argument {
            self.assign_value("OPTARG", argument)?;
        } else {
            self.hide_scalar("OPTARG");
            self.exported.remove("OPTARG");
        }
        self.assign_value(name, step.option.to_string())?;
        if let Some(diagnostic) = step.diagnostic {
            self.report_utility(stderr, "getopts", &diagnostic);
        }
        Ok(step.status)
    }
}
