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
        if standard_path {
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

#[derive(Default)]
struct WhenceOptions {
    verbose: bool,
    csh: bool,
    category: bool,
    path_only: bool,
    all: bool,
    pattern: bool,
    resolve_links: bool,
    link_steps: bool,
    function_source: bool,
    indent: Option<usize>,
}

impl Invocation<'_> {
    pub(super) fn whence(&self, args: &[OsString], fds: &Descriptors) -> u8 {
        let result = self.whence_query(args, &fds[1]);
        match result {
            Ok(found) => u8::from(!found),
            Err(error) => {
                self.report_utility(&fds[2], "whence", &error);
                1
            }
        }
    }

    fn whence_query(&self, args: &[OsString], output: &Descriptor) -> Result<bool, String> {
        let mut options = WhenceOptions::default();
        let mut args = args.iter().peekable();
        while let Some(option) = args.next_if(|arg| arg.as_bytes().starts_with(b"-")) {
            if option == "--" || option == "-" {
                break;
            }
            let mut flags = option.as_bytes()[1..].iter();
            while let Some(&flag) = flags.next() {
                match flag {
                    b'v' => options.verbose = true,
                    b'c' => options.csh = true,
                    b'w' => options.category = true,
                    b'p' => options.path_only = true,
                    b'a' => options.all = true,
                    b'm' => options.pattern = true,
                    b's' => options.resolve_links = true,
                    b'S' => options.link_steps = true,
                    b'f' => options.function_source = true,
                    b'x' => {
                        let attached = flags.as_slice();
                        let value = if attached.is_empty() {
                            args.next()
                                .ok_or("-x requires an indentation width")?
                                .as_bytes()
                        } else {
                            attached
                        };
                        options.indent = Some(
                            std::str::from_utf8(value)
                                .ok()
                                .and_then(|value| value.parse::<usize>().ok())
                                .filter(|&value| value <= 1024)
                                .ok_or("invalid indentation width")?,
                        );
                        break;
                    }
                    _ => return Err(format!("unsupported option: -{}", char::from(flag))),
                }
            }
        }
        let path = self.command_path();
        let names = if options.pattern {
            let mut names = std::collections::BTreeSet::new();
            for entry in std::env::split_paths(&path)
                .filter_map(|dir| {
                    std::fs::read_dir(if dir.as_os_str().is_empty() {
                        ".".into()
                    } else {
                        dir
                    })
                    .ok()
                })
                .flatten()
                .flatten()
            {
                if process::is_executable(&entry.path()) {
                    names.insert(entry.file_name());
                }
            }
            names.extend(self.hashed_paths.keys().cloned().map(OsString::from_vec));
            if !options.all && !options.path_only {
                names.extend(
                    self.aliases
                        .keys()
                        .chain(self.functions.keys())
                        .map(OsString::from),
                );
                names.extend(super::command::builtin_names().map(OsString::from));
            }
            let mut matches = Vec::new();
            for pattern in args {
                let pattern = crate::pattern::TextPattern::compile(
                    pattern.as_bytes().iter().map(|&b| (b, false)),
                )?;
                matches.extend(self.with_matching_locale(|| {
                    names
                        .iter()
                        .filter(|name| pattern.matches(name.as_bytes()))
                        .cloned()
                        .collect::<Vec<_>>()
                }));
            }
            matches
        } else {
            args.cloned().collect()
        };
        let mut success = !names.is_empty();
        for name in names {
            let mut found = false;
            if let Some(text) = name.to_str().filter(|_| !options.path_only) {
                let kind = if self.aliases.contains_key(text) {
                    Some("alias")
                } else if syntax::is_reserved_word(text) {
                    Some("reserved")
                } else if is_special_builtin(text) {
                    Some("builtin")
                } else if self.functions.contains_key(text) {
                    Some("function")
                } else if is_builtin(text) {
                    Some("builtin")
                } else {
                    None
                };
                if let Some(kind) = kind {
                    if kind == "function"
                        && !options.category
                        && (options.csh || options.function_source)
                    {
                        let mut line = format!("{text} () ").into_bytes();
                        write_function_source(
                            &mut line,
                            &self.functions[text].source,
                            options.indent,
                        );
                        line.push(b'\n');
                        output
                            .write_bytes(&line)
                            .map_err(|error| error.to_string())?;
                        if !options.all {
                            continue;
                        }
                        found = true;
                    } else {
                        let alias = self
                            .aliases
                            .get(text)
                            .map(|alias| self.source_encoding.decode(alias));
                        let description =
                            match (options.category, options.csh, options.verbose, kind) {
                                (true, _, _, _) => format!("{text}: {kind}"),
                                (_, true, _, "alias") => format!(
                                    "{text}: aliased to {}",
                                    String::from_utf8_lossy(alias.as_deref().unwrap_or_default())
                                ),
                                (_, true, _, "builtin") => {
                                    format!("{text}: shell built-in command")
                                }
                                (_, true, _, "reserved") => {
                                    format!("{text}: shell reserved word")
                                }
                                (_, _, true, "alias") => format!(
                                    "{text} is an alias for {}",
                                    String::from_utf8_lossy(alias.as_deref().unwrap_or_default())
                                ),
                                (_, _, true, "builtin") => format!("{text} is a shell builtin"),
                                (_, _, true, "reserved") => {
                                    format!("{text} is a reserved word")
                                }
                                (_, _, true, "function") => {
                                    format!("{text} is a shell function")
                                }
                                _ => alias.map_or_else(
                                    || text.to_owned(),
                                    |body| String::from_utf8_lossy(&body).into_owned(),
                                ),
                            };
                        output
                            .write(&format!("{description}\n"))
                            .map_err(|error| error.to_string())?;
                        found = true;
                    }
                }
            }
            if options.all || !found {
                let remembered = (!options.path_only)
                    .then(|| self.remembered_path(&name, false))
                    .flatten();
                let paths = remembered
                    .into_iter()
                    .map(std::path::PathBuf::from)
                    .chain(process::candidates(&name, &path));
                let mut seen = std::collections::HashSet::new();
                for candidate in paths.filter(|candidate| process::is_executable(candidate)) {
                    if !seen.insert(candidate.clone()) {
                        continue;
                    }
                    let mut line = Vec::new();
                    if options.category {
                        line.extend_from_slice(name.as_bytes());
                        line.extend_from_slice(if remembered == Some(candidate.as_os_str()) {
                            b": hashed"
                        } else {
                            b": command"
                        });
                    } else {
                        if options.verbose && !options.csh {
                            line.extend_from_slice(name.as_bytes());
                            line.extend_from_slice(b" is ");
                        }
                        line.extend_from_slice(candidate.as_os_str().as_bytes());
                        if options.link_steps {
                            for target in symlink_steps(&candidate) {
                                line.extend_from_slice(b" -> ");
                                line.extend_from_slice(target.as_os_str().as_bytes());
                            }
                        } else if options.resolve_links {
                            if let Ok(target) = candidate.canonicalize() {
                                if std::path::absolute(&candidate)
                                    .is_ok_and(|original| original != target)
                                {
                                    line.extend_from_slice(b" -> ");
                                    line.extend_from_slice(target.as_os_str().as_bytes());
                                }
                            }
                        }
                    }
                    line.push(b'\n');
                    output
                        .write_bytes(&line)
                        .map_err(|error| error.to_string())?;
                    found = true;
                    if !options.all {
                        break;
                    }
                }
            }
            if !found {
                success = false;
                let suffix: &[u8] = if options.category {
                    b": none\n"
                } else if options.verbose || options.csh {
                    b" not found\n"
                } else {
                    b""
                };
                if !suffix.is_empty() {
                    let mut line = name.into_vec();
                    line.extend_from_slice(suffix);
                    output
                        .write_bytes(&line)
                        .map_err(|error| error.to_string())?;
                }
            }
        }
        Ok(success)
    }
}

fn write_function_source(output: &mut Vec<u8>, source: &[u8], indent: Option<usize>) {
    let Some(indent) = indent else {
        output.extend_from_slice(source);
        return;
    };
    for (index, line) in source.split(|&byte| byte == b'\n').enumerate() {
        if index != 0 {
            output.push(b'\n');
        }
        let tabs = line.iter().take_while(|&&byte| byte == b'\t').count();
        output.extend(std::iter::repeat_n(b' ', tabs * indent));
        output.extend_from_slice(&line[tabs..]);
    }
}

fn symlink_steps(path: &std::path::Path) -> Vec<std::path::PathBuf> {
    use std::path::{Component, PathBuf};
    let Ok(mut path) = std::path::absolute(path) else {
        return Vec::new();
    };
    let mut steps = Vec::new();
    // Resolve the leftmost link on each pass, including links in directories.
    for _ in 0..40 {
        let mut prefix = PathBuf::new();
        let mut components = path.components();
        let mut next = None;
        while let Some(component) = components.next() {
            match component {
                Component::ParentDir => {
                    prefix.pop();
                }
                Component::Normal(name) => {
                    prefix.push(name);
                    if let Ok(link) = std::fs::read_link(&prefix) {
                        prefix.pop();
                        let mut target = prefix.join(link);
                        if !components.as_path().as_os_str().is_empty() {
                            target.push(components.as_path());
                        }
                        next = Some(target);
                        break;
                    }
                }
                component => prefix.push(component),
            }
        }
        let Some(next) = next else {
            break;
        };
        if next == path || steps.contains(&next) {
            break;
        }
        steps.push(next.clone());
        path = next;
    }
    steps
}
