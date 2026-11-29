use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};

use super::descriptors::{Descriptor, Descriptors};
use super::{
    DEFAULT_PATH, Invocation, builtin_short_options, is_builtin, is_special_builtin, quote_scalar,
};
use crate::{process, syntax};

impl<'a> Invocation<'a> {
    pub(super) fn remembered_path(&self, name: &OsStr, standard_path: bool) -> Option<&OsStr> {
        if standard_path || self.agent_command() {
            return None;
        }
        self.hashed_paths
            .get(name.to_str()?)
            .map(|path| OsStr::from_bytes(path))
    }

    pub(super) fn hash_commands(
        &mut self,
        args: &[String],
        output: &Descriptor,
    ) -> Result<(), String> {
        let (flags, args) = builtin_short_options(args, b"r")?;
        if !flags.is_empty() {
            if !args.is_empty() {
                return Err("-r does not take operands".into());
            }
            self.hashed_paths.clear();
            return Ok(());
        }
        if args.is_empty() {
            for (name, path) in &self.hashed_paths {
                if !is_builtin(name) && !self.functions.contains_key(name) {
                    output
                        .write_bytes(path)
                        .and_then(|()| output.write("\n"))
                        .map_err(|error| error.to_string())?;
                }
            }
            return Ok(());
        }
        let path = self.command_path();
        let mut missing = None;
        for name in args {
            if is_builtin(name) || self.functions.contains_key(name) {
                continue;
            }
            match process::find_executable(name, &path)
                .and_then(|path| std::path::absolute(path).ok())
            {
                Some(path) if !name.contains('/') => {
                    self.hashed_paths
                        .insert(name.clone(), path.into_os_string().into_vec());
                }
                _ => {
                    self.hashed_paths.remove(name);
                    missing.get_or_insert(name);
                }
            }
        }
        missing.map_or(Ok(()), |name| Err(format!("{name}: command not found")))
    }

    pub(super) fn describe_commands(
        &self,
        utility: &str,
        names: &[String],
        verbose: bool,
        standard_path: bool,
        descriptors: &Descriptors,
    ) -> u8 {
        let path = if standard_path {
            OsString::from(DEFAULT_PATH)
        } else {
            self.command_path()
        };
        let mut status = u8::from(names.is_empty());
        for name in names {
            let description = if let Some(alias) = self.aliases.get(name) {
                let value = quote_scalar(&self.source_encoding.decode(alias));
                if verbose {
                    format!("{name} is an alias for {value}")
                } else {
                    format!("alias {name}={value}")
                }
            } else if syntax::is_reserved_word(name) {
                if verbose {
                    format!("{name} is a reserved word")
                } else {
                    name.clone()
                }
            } else if is_special_builtin(name) {
                if verbose {
                    format!("{name} is a special builtin")
                } else {
                    name.clone()
                }
            } else if self.functions.contains_key(name) {
                if verbose {
                    format!("{name} is a shell function")
                } else {
                    name.clone()
                }
            } else if is_builtin(name) {
                if verbose {
                    format!("{name} is a shell builtin")
                } else {
                    name.clone()
                }
            } else if let Some(path) = self
                .remembered_path(OsStr::new(name), standard_path)
                .map(std::path::Path::new)
                .filter(|path| process::is_executable(path))
                .map(std::path::Path::to_owned)
                .or_else(|| {
                    process::find_executable(name, &path)
                        .and_then(|path| std::path::absolute(path).ok())
                })
            {
                if verbose {
                    format!("{name} is {}", path.display())
                } else {
                    path.to_string_lossy().into_owned()
                }
            } else {
                if utility == "type" {
                    self.report_utility(&descriptors[2], "type", &format!("{name}: not found"));
                }
                status = 1;
                continue;
            };
            if let Err(error) = descriptors[1].write(&format!("{description}\n")) {
                self.report_utility(&descriptors[2], utility, &error.to_string());
                return 1;
            }
        }
        status
    }

    pub(super) fn command_path(&self) -> OsString {
        self.variable_os("PATH")
            .unwrap_or_else(|| OsString::from(DEFAULT_PATH))
    }
}
