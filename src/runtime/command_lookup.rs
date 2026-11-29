use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};

use super::descriptors::{Descriptor, Descriptors};
use super::{
    DEFAULT_PATH, Invocation, builtin_short_options, is_builtin, is_special_builtin,
    quote_native_source,
};
use crate::{process, syntax};

impl<'a> Invocation<'a> {
    pub(super) fn remembered_path(&self, name: &OsStr, standard_path: bool) -> Option<&OsStr> {
        if standard_path || self.agent_command() {
            return None;
        }
        self.hashed_paths
            .get(name.as_bytes())
            .map(|path| OsStr::from_bytes(path))
    }

    pub(super) fn hash_commands(
        &mut self,
        args: &[OsString],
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
                if !self.has_shell_command(OsStr::from_bytes(name)) {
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
            if self.has_shell_command(name) {
                continue;
            }
            match process::find_executable(name, &path)
                .and_then(|path| std::path::absolute(path).ok())
            {
                Some(path) if !name.as_bytes().contains(&b'/') => {
                    self.hashed_paths
                        .insert(name.as_bytes().to_vec(), path.into_os_string().into_vec());
                }
                _ => {
                    self.hashed_paths.remove(name.as_bytes());
                    missing.get_or_insert(name);
                }
            }
        }
        missing.map_or(Ok(()), |name| {
            Err(format!("{}: command not found", name.to_string_lossy()))
        })
    }

    fn has_shell_command(&self, name: &OsStr) -> bool {
        name.to_str()
            .is_some_and(|name| is_builtin(name) || self.functions.contains_key(name))
    }

    pub(super) fn describe_commands(
        &self,
        utility: &str,
        names: &[impl AsRef<OsStr>],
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
            let name = name.as_ref();
            let mut description = if let Some(text) = name
                .to_str()
                .and_then(|name| self.describe_shell_command(name, verbose))
            {
                text.into_bytes()
            } else if let Some(path) = self
                .remembered_path(name, standard_path)
                .map(std::path::Path::new)
                .filter(|path| process::is_executable(path))
                .map(std::path::Path::to_owned)
                .or_else(|| {
                    process::find_executable(name, &path)
                        .and_then(|path| std::path::absolute(path).ok())
                })
            {
                let mut text = Vec::new();
                if verbose {
                    text.extend_from_slice(name.as_bytes());
                    text.extend_from_slice(b" is ");
                }
                text.extend_from_slice(path.as_os_str().as_bytes());
                text
            } else {
                if utility == "type" {
                    self.report_utility(
                        &descriptors[2],
                        "type",
                        &format!("{}: not found", name.to_string_lossy()),
                    );
                }
                status = 1;
                continue;
            };
            description.push(b'\n');
            if let Err(error) = descriptors[1].write_bytes(&description) {
                self.report_utility(&descriptors[2], utility, &error.to_string());
                return 1;
            }
        }
        status
    }

    fn describe_shell_command(&self, name: &str, verbose: bool) -> Option<String> {
        if let Some(alias) = self.aliases.get(name) {
            let value = quote_native_source(&self.source_encoding.decode(alias));
            return Some(if verbose {
                format!("{name} is an alias for {value}")
            } else {
                format!("alias {name}={value}")
            });
        }
        let kind = if syntax::is_reserved_word(name) {
            "a reserved word"
        } else if is_special_builtin(name) {
            "a special builtin"
        } else if self.functions.contains_key(name) {
            "a shell function"
        } else if is_builtin(name) {
            "a shell builtin"
        } else {
            return None;
        };
        Some(if verbose {
            format!("{name} is {kind}")
        } else {
            name.to_owned()
        })
    }

    pub(super) fn command_path(&self) -> OsString {
        self.variable_os("PATH")
            .unwrap_or_else(|| OsString::from(DEFAULT_PATH))
    }
}
