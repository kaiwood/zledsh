use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::io::{self, BufRead};

use super::descriptors::{Descriptor, Descriptors, read_from};
use super::{
    Invocation, LoopControl, TrapError, builtin_short_options, listing_operands, quote_value,
    valid_name,
};
use crate::syntax::{Command, Redirect};

impl<'a> Invocation<'a> {
    pub(super) fn run_simple_command(
        &mut self,
        command: &Command,
        input: &mut dyn BufRead,
        original: &Descriptors,
        pipeline_stage: bool,
    ) {
        self.set_lineno(command.line);
        let mut substitution_status = None;
        let prefix_len = command
            .words
            .iter()
            .take_while(|word| word.assignment)
            .count();
        let (prefix, words) = command.words.split_at(prefix_len);
        if !prefix.is_empty() && !words.is_empty() && self.agent_command() {
            self.report(
                &original[2],
                "command assignment prefixes must be submitted by the user",
            );
            self.status = 2;
            return;
        }
        let argv = match self.expand_command_words(words, &mut substitution_status) {
            Ok(argv) => argv,
            Err(error) => {
                self.report(&original[2], &error);
                self.status = 2;
                return;
            }
        };
        let mut descriptors = original.clone();
        let direct_special = argv
            .first()
            .and_then(|name| name.to_str())
            .is_some_and(is_special_builtin);
        let mut applied = 0;
        let result = command.redirects.iter().try_for_each(|redirect| {
            self.redirect(
                std::slice::from_ref(redirect),
                &mut descriptors,
                &mut substitution_status,
            )?;
            applied += 1;
            Ok::<(), String>(())
        });
        if let Err(error) = result {
            self.report(&descriptors[2], &error);
            self.status = if self.exited { 2 } else { 1 };
            self.special_builtin_error(direct_special);
            if !self.exited
                && !self.agent_command()
                && direct_name(&argv, self.functions.contains_key("command")) == Some("exec")
            {
                self.commit_exec_redirects(&command.redirects[..applied], &descriptors);
            }
            return;
        }
        let temporary = !argv.is_empty() && !direct_special;
        let export_prefix = temporary || argv.first().is_some_and(|name| name == "exec");
        let mut saved = HashMap::new();
        let mut assignments = Vec::new();
        let result = (|| -> Result<(), String> {
            for word in prefix {
                let fields = self.expand_assignment(word, &mut substitution_status)?;
                let [field] = fields.as_slice() else {
                    return Err("assignment must expand to one value".into());
                };
                let (name, value) = assignment_parts(field)?;
                self.ensure_writable(name)?;
                if temporary {
                    saved
                        .entry(name.to_owned())
                        .or_insert_with(|| self.save_variable(name));
                }
                if export_prefix {
                    self.exported.insert(name.into());
                }
                self.assign_bytes(name, value.to_vec())?;
                if self.options.xtrace {
                    assignments.push(String::from_utf8_lossy(field).into_owned());
                }
            }
            Ok(())
        })();
        if let Err(error) = result {
            let error = self.parameter_error(error);
            self.report(&descriptors[2], &error);
            self.status = 2;
        } else {
            self.trace_command(&assignments, &argv, &descriptors[2]);
            self.execute_argv(
                &argv,
                input,
                descriptors,
                substitution_status,
                &command.redirects,
                pipeline_stage,
            );
        }
        self.restore_variables(saved);
    }

    pub(super) fn trace_command(
        &mut self,
        assignments: &[String],
        argv: &[impl AsRef<OsStr>],
        stderr: &Descriptor,
    ) {
        if !self.options.xtrace || (assignments.is_empty() && argv.is_empty()) {
            return;
        }
        let status = self.exited;
        let prefix = self
            .variable("PS4")
            .and_then(|template| self.parameter_text(&template).ok());
        self.exited = status;
        let mut trace = prefix.unwrap_or_else(|| "+ ".into());
        let mut first = true;
        for word in assignments
            .iter()
            .map(OsStr::new)
            .chain(argv.iter().map(AsRef::as_ref))
        {
            let word = word.to_string_lossy();
            if !std::mem::replace(&mut first, false) {
                trace.push(' ');
            }
            if !word.is_empty()
                && word
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_./=:+-".contains(&b))
            {
                trace.push_str(&word);
            } else {
                trace.push_str(&quote_value(&word));
            }
        }
        trace.push('\n');
        self.write_diagnostic(stderr, trace.as_bytes());
    }

    fn execute_argv(
        &mut self,
        mut argv: &[OsString],
        input: &mut dyn BufRead,
        descriptors: Descriptors,
        substitution_status: Option<u8>,
        redirects: &[Redirect],
        pipeline_stage: bool,
    ) {
        let mut bypass_functions = false;
        let mut standard_path = false;
        while let [prefix, rest @ ..] = argv {
            if prefix != "command" || (!bypass_functions && self.functions.contains_key("command"))
            {
                break;
            }
            bypass_functions = true;
            let (options, operands) = match command_options(rest) {
                Ok(parsed) => parsed,
                Err(error) => {
                    self.report_utility(&descriptors[2], "command", error);
                    self.status = 2;
                    return;
                }
            };
            standard_path |= options.standard_path;
            if let Some(verbose) = options.query {
                self.status = match text_operands(operands) {
                    Ok(names) => self.describe_commands(
                        "command",
                        &names,
                        verbose,
                        standard_path,
                        &descriptors,
                    ),
                    Err(error) => {
                        let _ = descriptors[2]
                            .write(&self.messages().utility("command", &error, &error));
                        2
                    }
                };
                return;
            }
            argv = operands;
        }
        let Some((name, args)) = argv.split_first() else {
            self.status = substitution_status.unwrap_or(0);
            return;
        };
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        if name != "exit" {
            if let Some(jobs) = &mut self.foreground {
                jobs.reset_exit_warning();
            }
        }
        let Some(name) = name.to_str() else {
            self.status = self.external(argv, descriptors, pipeline_stage, standard_path);
            return;
        };
        if !is_builtin(name) && (bypass_functions || !self.functions.contains_key(name)) {
            self.status = self.external(argv, descriptors, pipeline_stage, standard_path);
            return;
        }
        if self.agent_command()
            && matches!(
                name,
                "exit"
                    | "fg"
                    | "bg"
                    | "wait"
                    | "eval"
                    | "exec"
                    | "."
                    | "source"
                    | "complete"
                    | "set"
                    | "readonly"
                    | "umask"
                    | "hash"
                    | "ulimit"
                    | "fc"
                    | "pushd"
                    | "popd"
                    | "dirs"
                    | "trap"
            )
        {
            self.report(
                &descriptors[2],
                &format!("{name} must be submitted by the user"),
            );
            self.status = 2;
            return;
        }
        if !bypass_functions && !is_special_builtin(name) && self.functions.contains_key(name) {
            if self.agent_command() {
                self.report(
                    &descriptors[2],
                    "shell functions must be submitted by the user",
                );
                self.status = 2;
            } else {
                self.call_function(name, args, input, &descriptors);
            }
            return;
        }
        let text_args = if matches!(
            name,
            "exec" | "export" | "cd" | "set" | "printf" | "readonly" | "read" | ":"
        ) {
            Vec::new()
        } else {
            match text_operands(args) {
                Ok(args) => args,
                Err(error) => {
                    if crate::diagnostics::has_utility_catalog(name) {
                        self.report_utility(&descriptors[2], name, &error);
                    } else {
                        self.report(&descriptors[2], &format!("{name}: {error}"));
                    }
                    self.status = 2;
                    self.special_builtin_error(!bypass_functions && is_special_builtin(name));
                    return;
                }
            }
        };
        let args = text_args.as_slice();
        let direct_special = !bypass_functions && is_special_builtin(name);
        match name {
            ":" | "true" => self.status = 0,
            "false" => self.status = 1,
            "break" | "continue" => {
                let count = match args {
                    [] => Some(1),
                    [arg] if !arg.is_empty() && arg.bytes().all(|byte| byte.is_ascii_digit()) => {
                        let count = arg.bytes().fold(0usize, |value, byte| {
                            value
                                .saturating_mul(10)
                                .saturating_add(usize::from(byte - b'0'))
                        });
                        (count != 0).then_some(count)
                    }
                    _ => None,
                };
                if let Some(levels) = count.filter(|_| self.loop_depth != 0) {
                    let levels = levels.min(self.loop_depth);
                    self.loop_control = Some(if name == "break" {
                        LoopControl::Break(levels)
                    } else {
                        LoopControl::Continue(levels)
                    });
                    self.status = 0;
                } else {
                    self.report(
                        &descriptors[2],
                        &format!("{name}: expected a valid enclosing loop level"),
                    );
                    self.status = 2;
                    self.special_builtin_error(direct_special);
                }
            }
            "local" => {
                self.status = self.set_locals(args, &descriptors[2]);
            }
            "set" => {
                self.status = match self.set(&argv[1..], &descriptors[1]) {
                    Ok(()) => 0,
                    Err(error) => {
                        self.report(&descriptors[2], &format!("set: {error}"));
                        self.special_builtin_error(direct_special);
                        2
                    }
                };
            }
            "shift" => {
                let count = match args {
                    [] => Some(1),
                    [arg] => arg.parse::<usize>().ok(),
                    _ => None,
                };
                if let Some(count) = count.filter(|&n| n <= self.args.len()) {
                    self.args.drain(..count);
                    self.status = 0;
                } else {
                    self.report(&descriptors[2], "shift: expected a valid argument count");
                    self.status = 1;
                    self.special_builtin_error(direct_special);
                }
            }
            "return" => {
                let code = match args {
                    [] => Some(
                        self.trap_entry
                            .as_ref()
                            .filter(|entry| {
                                entry.functions == self.locals.len()
                                    && entry.sources == self.sourced_depth
                            })
                            .map_or(self.status, |entry| entry.status),
                    ),
                    [arg] => arg.parse::<i64>().ok().map(|n| n as u8),
                    _ => None,
                };
                if let Some(code) =
                    code.filter(|_| self.sourced_depth > 0 || !self.locals.is_empty())
                {
                    self.status = code;
                    self.returned = true;
                } else {
                    self.report(
                        &descriptors[2],
                        "return: expected a function or sourced file and an optional numeric status",
                    );
                    self.status = 2;
                    self.special_builtin_error(direct_special);
                }
            }
            "eval" => {
                let text = args.join(" ");
                let encoded = self
                    .source_encoding
                    .encode(text.as_bytes())
                    .expect("UTF-8 eval arguments");
                if !self.run_nested(name, &encoded, input, &descriptors) {
                    self.special_builtin_error(direct_special);
                }
            }
            "." | "source" => {
                let args = if name == "." {
                    match builtin_short_options(args, b"") {
                        Ok((_, operands)) => operands,
                        Err(error) => {
                            self.report(&descriptors[2], &format!("{name}: {error}"));
                            self.status = 2;
                            self.special_builtin_error(direct_special);
                            return;
                        }
                    }
                } else {
                    match args {
                        [flag, rest @ ..] if flag == "--" => rest,
                        _ => args,
                    }
                };
                let Some((path, args)) = args.split_first() else {
                    self.report(&descriptors[2], &format!("{name}: expected a file"));
                    self.status = 2;
                    self.special_builtin_error(direct_special);
                    return;
                };
                match self.read_source_file(path, name == "source") {
                    Ok((path, source)) => {
                        let saved = (!args.is_empty()).then(|| {
                            std::mem::replace(
                                &mut self.args,
                                args.iter().map(|arg| arg.as_bytes().to_vec()).collect(),
                            )
                        });
                        self.sourced_depth += 1;
                        let ran = self.run_nested(
                            &format!("{name}: {}", path.display()),
                            &source,
                            input,
                            &descriptors,
                        );
                        self.sourced_depth -= 1;
                        self.returned = false;
                        if let Some(saved) = saved {
                            self.args = saved;
                        }
                        if !ran {
                            self.special_builtin_error(direct_special);
                        }
                    }
                    Err(error) => {
                        self.report(&descriptors[2], &format!("{name}: {path}: {error}"));
                        self.status = 1;
                        self.special_builtin_error(direct_special);
                    }
                }
            }
            "exec" => {
                let args = match builtin_short_options(&argv[1..], b"") {
                    Ok((_, operands)) => operands,
                    Err(error) => {
                        self.report(&descriptors[2], &format!("exec: {error}"));
                        self.status = 2;
                        self.special_builtin_error(direct_special);
                        return;
                    }
                };
                if args.is_empty() {
                    self.commit_exec_redirects(redirects, &descriptors);
                    self.status = 0;
                } else {
                    self.status = self.replace_shell(args, &descriptors, standard_path);
                    self.commit_exec_redirects(redirects, &descriptors);
                    self.special_builtin_error(true);
                }
            }
            "exit" => {
                let code = match args {
                    [] => Ok(self
                        .trap_entry
                        .as_ref()
                        .map_or(self.status, |entry| entry.status)),
                    [arg] => arg
                        .parse::<i64>()
                        .map(|value| value as u8)
                        .map_err(|_| "expected numeric status"),
                    _ => Err("too many arguments"),
                };
                match code {
                    Ok(code) => {
                        #[cfg(any(target_os = "macos", target_os = "linux"))]
                        if self.options.interactive
                            && !self.shell_worker
                            && self.options.monitor.unwrap_or(false)
                        {
                            if let Some(jobs) = &mut self.foreground {
                                match jobs.warn_before_exit() {
                                    Ok(true) => {
                                        self.report(
                                            &descriptors[2],
                                            "exit: there are stopped jobs",
                                        );
                                        self.status = 1;
                                        return;
                                    }
                                    Ok(false) => {}
                                    Err(error) => {
                                        self.report(&descriptors[2], &format!("exit: {error}"));
                                        self.status = 1;
                                        return;
                                    }
                                }
                            }
                        }
                        self.exited = true;
                        self.status = code;
                    }
                    Err(error) => {
                        self.report(&descriptors[2], &format!("exit: {error}"));
                        self.status = 2;
                        self.special_builtin_error(direct_special);
                    }
                }
            }
            "pushd" | "popd" | "dirs" => {
                self.status = match self.directory_stack_command(name, args, &descriptors[1]) {
                    Ok(()) => 0,
                    Err(error) => {
                        self.report(&descriptors[2], &format!("{name}: {error}"));
                        1
                    }
                };
            }
            "cd" | "pwd" => {
                let result = if name == "cd" {
                    self.change_directory(&argv[1..], Some(&descriptors[1]))
                } else {
                    self.print_directory(args, &descriptors[1])
                };
                self.status = match result {
                    Ok(()) => 0,
                    Err(error) => {
                        self.report_utility(&descriptors[2], name, &error.to_string());
                        1
                    }
                };
            }
            "kill" => self.kill(args, &descriptors),
            "trap" => {
                self.status = match self.trap(args, &descriptors[1]) {
                    Ok(()) => 0,
                    Err(TrapError::InvalidCondition(warning)) => {
                        self.report(&descriptors[2], &format!("trap: {warning}"));
                        2
                    }
                    Err(TrapError::Utility(error)) => {
                        self.report(&descriptors[2], &format!("trap: {error}"));
                        self.special_builtin_error(direct_special);
                        2
                    }
                };
            }
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            "fc" => {
                if let Err(error) = self.fc(args, input, &descriptors) {
                    self.report_utility(&descriptors[2], "fc", &error.to_string());
                    self.status = 1;
                }
            }
            "type" => {
                let names = match args {
                    [flag, rest @ ..] if flag == "--" => rest,
                    _ => args,
                };
                if names.is_empty() {
                    self.report_utility(&descriptors[2], "type", "expected a command name");
                    self.status = 1;
                } else {
                    self.status = self.describe_commands("type", names, true, false, &descriptors);
                }
            }
            "hash" => {
                self.status = match self.hash_commands(args, &descriptors[1]) {
                    Ok(()) => 0,
                    Err(error) => {
                        self.report_utility(&descriptors[2], "hash", &error.to_string());
                        1
                    }
                };
            }
            "ulimit" => {
                self.status = match crate::ulimit::run(args).and_then(|output| {
                    if output.is_empty() {
                        Ok(())
                    } else {
                        descriptors[1]
                            .write(&output)
                            .map_err(|error| error.to_string())
                    }
                }) {
                    Ok(()) => 0,
                    Err(error) => {
                        self.report_utility(&descriptors[2], "ulimit", &error.to_string());
                        1
                    }
                };
            }
            "times" => {
                let result = if args.is_empty() {
                    times(&descriptors[1])
                } else {
                    Err(io::Error::other("expected no operands"))
                };
                self.status = match result {
                    Ok(()) => 0,
                    Err(error) => {
                        self.report(&descriptors[2], &format!("times: {error}"));
                        self.special_builtin_error(direct_special);
                        1
                    }
                };
            }
            "umask" => {
                self.status = match umask(args, &descriptors[1]) {
                    Ok(()) => 0,
                    Err(error) => {
                        self.report_utility(&descriptors[2], "umask", &error.to_string());
                        1
                    }
                };
            }
            "getopts" => {
                self.status = match self.getopts(args, &descriptors[2]) {
                    Ok(status) => status,
                    Err(error) => {
                        self.report_utility(&descriptors[2], "getopts", &error);
                        2
                    }
                };
            }
            "readonly" => {
                self.status = match self.mark_readonly(&argv[1..], &descriptors[1]) {
                    Ok(()) => 0,
                    Err(error) => {
                        self.report(&descriptors[2], &format!("readonly: {error}"));
                        self.special_builtin_error(direct_special);
                        2
                    }
                };
            }
            "export" => {
                let operands = match listing_operands(&argv[1..]) {
                    Ok(Some(operands)) => operands,
                    Ok(None) => {
                        self.status = match self.list_exports(&descriptors[1]) {
                            Ok(()) => 0,
                            Err(error) => {
                                self.report(&descriptors[2], &format!("export: {error}"));
                                self.special_builtin_error(direct_special);
                                2
                            }
                        };
                        return;
                    }
                    Err(error) => {
                        self.report(&descriptors[2], &format!("export: {error}"));
                        self.special_builtin_error(direct_special);
                        self.status = 2;
                        return;
                    }
                };
                self.status = 0;
                for arg in operands {
                    let bytes = arg.as_encoded_bytes();
                    let boundary = bytes
                        .iter()
                        .position(|&byte| byte == b'=')
                        .unwrap_or(bytes.len());
                    let name = std::str::from_utf8(&bytes[..boundary]).unwrap_or_default();
                    if !valid_name(name) {
                        self.report(
                            &descriptors[2],
                            "export: expected a variable name or assignment",
                        );
                        self.status = 2;
                        break;
                    }
                    if let Some(value) = bytes.get(boundary + 1..) {
                        if let Err(error) = self.assign_bytes(name, value.to_vec()) {
                            self.report(&descriptors[2], &format!("export: {error}"));
                            self.status = 2;
                            break;
                        }
                    }
                    self.exported.insert(name.to_owned());
                }
                if self.status != 0 {
                    self.special_builtin_error(direct_special);
                }
            }
            "unset" => {
                self.status = 0;
                let (flags, operands) = match builtin_short_options(args, b"fv") {
                    Ok(options) => options,
                    Err(error) => {
                        self.report(&descriptors[2], &format!("unset: {error}"));
                        self.special_builtin_error(direct_special);
                        self.status = 2;
                        return;
                    }
                };
                let functions = flags.last() == Some(&b'f');
                for name in operands {
                    if functions {
                        if !valid_name(name) {
                            self.report(&descriptors[2], "unset: expected a function name");
                            self.status = 2;
                            break;
                        }
                        self.functions.remove(name);
                        continue;
                    }
                    if let Some((array, index)) =
                        name.strip_suffix(']').and_then(|name| name.split_once('['))
                    {
                        if let Ok(index) = index.parse::<usize>() {
                            if let Err(error) = self.ensure_writable(array) {
                                self.report(&descriptors[2], &format!("unset: {error}"));
                                self.status = 2;
                                break;
                            }
                            if let Some(values) = self.arrays.get_mut(array) {
                                values.remove(&index);
                            }
                            continue;
                        }
                    }
                    if !valid_name(name) {
                        self.report(&descriptors[2], "unset: expected a variable name");
                        self.status = 2;
                        break;
                    }
                    if let Err(error) = self.ensure_writable(name) {
                        self.report(&descriptors[2], &format!("unset: {error}"));
                        self.status = 2;
                        break;
                    }
                    if name == "OPTIND" {
                        self.getopts_offset = 0;
                    }
                    if name == "PATH" {
                        self.hashed_paths.clear();
                    }
                    if name == "LINENO" {
                        self.lineno_disabled = true;
                    }
                    self.arrays.remove(name);
                    self.variables.remove(name);
                    self.exported.remove(name);
                    self.unset.insert(name.clone());
                }
                if self.status != 0 {
                    self.special_builtin_error(direct_special);
                }
            }
            "complete" => {
                self.status = match args {
                    [flag, function, commands @ ..]
                        if flag == "-F" && valid_name(function) && !commands.is_empty() =>
                    {
                        for command in commands {
                            self.completions.insert(command.clone(), function.clone());
                        }
                        0
                    }
                    _ => {
                        self.report(
                            &descriptors[2],
                            "complete: expected -F function command ...",
                        );
                        2
                    }
                };
            }
            "compgen" => {
                let mut matched = false;
                self.status = match args {
                    [flag, words, sep, prefix] if flag == "-W" && sep == "--" => {
                        // The word list is data, not shell source.
                        let mut result = Ok(());
                        for word in words
                            .split_ascii_whitespace()
                            .filter(|word| word.starts_with(prefix))
                        {
                            matched = true;
                            result = descriptors[1].write(&format!("{word}\n"));
                            if result.is_err() {
                                break;
                            }
                        }
                        u8::from(result.is_err() || !matched)
                    }
                    _ => {
                        self.report(&descriptors[2], "compgen: expected -W wordlist -- prefix");
                        2
                    }
                };
            }
            "alias" | "unalias" => {
                if let Err(error) = self.update_aliases(name, args, &descriptors[1]) {
                    self.report_utility(&descriptors[2], name, &error.to_string());
                    self.status = 1;
                } else {
                    self.status = 0;
                }
            }
            "read" => {
                self.status = match read_from(&descriptors[0], input, |reader| {
                    self.read(&argv[1..], reader, &descriptors)
                }) {
                    Ok(complete) => u8::from(!complete),
                    Err(error) => {
                        self.report_utility(&descriptors[2], "read", &error.to_string());
                        2
                    }
                };
            }
            "print" | "printf" => {
                self.status = self.print_builtin(name, args, &argv[1..], &descriptors);
            }
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            "fg" | "bg" | "jobs" | "wait" => {
                let args = match args {
                    [flag, rest @ ..] if flag == "--" && matches!(name, "fg" | "bg") => rest,
                    _ => args,
                };
                if pipeline_stage && name != "jobs" {
                    self.report_utility(&descriptors[2], name, "not available in a pipeline stage");
                    self.status = 1;
                    return;
                }
                if matches!(name, "fg" | "bg") && !self.options.monitor.unwrap_or(false) {
                    self.report_utility(&descriptors[2], name, "job control is disabled");
                    self.status = 1;
                    return;
                }
                let messages = self.messages();
                let jobs = self
                    .foreground
                    .get_or_insert_with(crate::foreground::Foreground::noninteractive);
                if name == "bg" {
                    self.status = 0;
                    let selectors = args
                        .iter()
                        .map(|arg| Some(arg.as_str()))
                        .chain(args.is_empty().then_some(None));
                    for selector in selectors {
                        let result = jobs.background(selector).and_then(|announcement| {
                            announcement.map_or(Ok(()), |text| descriptors[1].write(&text))
                        });
                        if let Err(error) = result {
                            let detail = match selector {
                                Some(selector) => format!("{selector}: {error}"),
                                None => error.to_string(),
                            };
                            let _ = descriptors[2].write(&messages.utility(
                                "bg",
                                &detail,
                                &format!("bg: {detail}"),
                            ));
                            self.status = 1;
                        }
                    }
                    return;
                }
                let selector = args.first().map(String::as_str);
                let result = if name == "fg" && args.len() > 1 {
                    Err(io::Error::other("unexpected job arguments"))
                } else {
                    match name {
                        "fg" => jobs.resume(selector, self.options.notify, |text| {
                            descriptors[1].write(text)
                        }),
                        "wait" => jobs.wait_background(
                            args,
                            self.options.interactive
                                && self.options.notify
                                && self.options.monitor.unwrap_or(false),
                        ),
                        _ => jobs
                            .listing(args)
                            .and_then(|text| descriptors[1].write(&text))
                            .map(|()| 0),
                    }
                };
                self.status = result.unwrap_or_else(|error| {
                    self.report_utility(&descriptors[2], name, &error.to_string());
                    1
                });
            }
            _ => self.status = self.external(argv, descriptors, pipeline_stage, standard_path),
        }
    }

    fn special_builtin_error(&mut self, direct: bool) {
        if direct && (!self.options.interactive || self.shell_worker) && !self.agent_command() {
            self.exited = true;
        }
    }
}

fn times(output: &Descriptor) -> io::Result<()> {
    let mut usage = std::mem::MaybeUninit::<libc::tms>::uninit();
    // SAFETY: times writes to a valid tms buffer on success.
    if unsafe { libc::times(usage.as_mut_ptr()) } == (0 as libc::clock_t).wrapping_sub(1) {
        return Err(io::Error::last_os_error());
    }
    let usage = unsafe { usage.assume_init() };
    let ticks = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    if ticks <= 0 {
        return Err(io::Error::other("cannot determine clock ticks per second"));
    }
    let ticks = i128::from(ticks);
    let format_time = |value: libc::clock_t| {
        let value = i128::from(value);
        let seconds = value / ticks;
        let millionths = (value % ticks) * 1_000_000 / ticks;
        format!("{}m{}.{millionths:06}s", seconds / 60, seconds % 60)
    };
    output.write(&format!(
        "{} {}\n{} {}\n",
        format_time(usage.tms_utime),
        format_time(usage.tms_stime),
        format_time(usage.tms_cutime),
        format_time(usage.tms_cstime)
    ))
}

fn umask(args: &[String], output: &Descriptor) -> Result<(), String> {
    let (symbolic, args) = match args {
        [flag, rest @ ..] if flag == "-S" => (true, rest),
        _ => (false, args),
    };
    let operands = args.strip_prefix(&[String::from("--")]);
    match operands.unwrap_or(args) {
        [] => {
            let mask = crate::umask::current();
            let value = if symbolic {
                crate::umask::symbolic(mask)
            } else {
                format!("{mask:04o}")
            };
            output
                .write(&format!("{value}\n"))
                .map_err(|error| error.to_string())
        }
        [value] if operands.is_some() || !value.starts_with('-') => {
            let mask = crate::umask::parse(value, crate::umask::current()).ok_or("invalid mask")?;
            unsafe { libc::umask(mask) };
            Ok(())
        }
        _ => Err("expected umask [-S] [mask]".into()),
    }
}

#[derive(Clone, Copy)]
enum Builtin {
    Regular(&'static str),
    Special(&'static str),
}

impl Builtin {
    fn name(self) -> &'static str {
        match self {
            Self::Regular(name) | Self::Special(name) => name,
        }
    }
}

use Builtin::{Regular, Special};

const BUILTINS: &[Builtin] = &[
    Special("exit"),
    Special("exec"),
    Regular("cd"),
    Regular("pwd"),
    Regular("pushd"),
    Regular("popd"),
    Regular("dirs"),
    Special("export"),
    Special("readonly"),
    Special("unset"),
    Regular("read"),
    Regular("print"),
    Regular("printf"),
    Regular("fg"),
    Regular("alias"),
    Regular("unalias"),
    Regular("jobs"),
    Regular("bg"),
    Regular("wait"),
    Regular("command"),
    Special(":"),
    Regular("true"),
    Regular("false"),
    Special("eval"),
    Special("break"),
    Special("continue"),
    Special("."),
    Regular("source"),
    Regular("local"),
    Special("set"),
    Special("shift"),
    Regular("getopts"),
    Regular("umask"),
    Special("times"),
    Special("trap"),
    Regular("kill"),
    Special("return"),
    Regular("complete"),
    Regular("compgen"),
    Regular("hash"),
    Regular("type"),
    Regular("ulimit"),
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    Regular("fc"),
];

pub(crate) fn builtin_names() -> impl Iterator<Item = &'static str> {
    BUILTINS.iter().copied().map(Builtin::name)
}

pub(crate) fn is_builtin(name: &str) -> bool {
    builtin_names().any(|candidate| candidate == name)
}

pub(super) fn is_special_builtin(name: &str) -> bool {
    BUILTINS
        .iter()
        .any(|builtin| matches!(builtin, Special(candidate) if *candidate == name))
}

fn assignment_parts(field: &[u8]) -> Result<(&str, &[u8]), String> {
    let boundary = field
        .iter()
        .position(|&byte| byte == b'=')
        .ok_or("expected an assignment")?;
    let name = std::str::from_utf8(&field[..boundary]).map_err(|_| "invalid assignment name")?;
    Ok((name, &field[boundary + 1..]))
}

pub(super) fn text_operands(args: &[OsString]) -> Result<Vec<String>, String> {
    args.iter()
        .map(|arg| {
            arg.to_str()
                .map(str::to_owned)
                .ok_or_else(|| "expected UTF-8 operands".into())
        })
        .collect()
}

#[derive(Default)]
struct CommandOptions {
    standard_path: bool,
    query: Option<bool>,
}

fn command_options<T: AsRef<OsStr>>(
    mut args: &[T],
) -> Result<(CommandOptions, &[T]), &'static str> {
    let mut options = CommandOptions::default();
    while let [arg, rest @ ..] = args {
        let bytes = arg.as_ref().as_encoded_bytes();
        match bytes {
            b"--" => return Ok((options, rest)),
            [b'-', letters @ ..] if !letters.is_empty() => {
                for letter in letters {
                    match letter {
                        b'p' => options.standard_path = true,
                        b'v' | b'V' => options.query = Some(*letter == b'V'),
                        _ => return Err("expected -p, -v, or -V"),
                    }
                }
                args = rest;
            }
            _ => break,
        }
    }
    Ok((options, args))
}

pub(super) fn direct_name<T: AsRef<OsStr>>(mut argv: &[T], command_shadowed: bool) -> Option<&str> {
    if command_shadowed && argv.first().is_some_and(|name| name.as_ref() == "command") {
        return Some("command");
    }
    while let [name, rest @ ..] = argv {
        let name = name.as_ref().to_str()?;
        if name != "command" {
            return Some(name);
        }
        match command_options(rest) {
            Ok((options, operands)) if options.query.is_none() => argv = operands,
            _ => return Some("command"),
        }
    }
    None
}
