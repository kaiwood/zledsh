mod command;
mod command_lookup;
mod descriptors;
mod directory_builtins;
mod expansion;
mod lists;
mod pipeline;
mod print_builtin;
mod redirection;
mod worker;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ffi::{CString, OsStr, OsString};
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read};
use std::os::unix::ffi::{OsStrExt, OsStringExt};

use crate::diagnostics::{Messages, ParameterMessage};
use crate::options::ShellOptions;

use crate::syntax::{self, Command, ParseError, Script, Word};

pub(crate) use self::command::{builtin_names, is_builtin};
use self::command::{direct_name, is_special_builtin, text_operands};
use self::expansion::ifs_delimiters;

use self::descriptors::{Descriptor, Descriptors, inherited_descriptors};

const DEFAULT_PATH: &str = "/usr/bin:/bin";
const DEFAULT_IFS: &str = " \t\n";

pub(crate) struct Invocation<'a> {
    pub(crate) source_encoding: crate::locale::SourceEncoding,
    pub diagnostic_marker: Option<std::path::PathBuf>,
    directory_stack: Vec<String>,
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    pub interactive_history: Option<crate::history::History>,
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    pub listed_history: bool,
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    pub replayed_history: bool,
    name: &'a str,
    arg0: Vec<u8>,
    args: Vec<Vec<u8>>,
    getopts_offset: usize,
    lineno_disabled: bool,
    persistent_fds: Descriptors,
    fd_versions: [u64; crate::SHELL_FDS],
    expansion_fds: Option<(Descriptors, [u64; crate::SHELL_FDS])>,
    variables: HashMap<String, Vec<u8>>,
    arrays: HashMap<String, BTreeMap<usize, String>>,
    hashed_paths: BTreeMap<String, Vec<u8>>,
    aliases: HashMap<String, String>,
    functions: HashMap<String, Script>,
    completions: HashMap<String, String>,
    exported: HashSet<String>,
    readonly: HashSet<String>,
    unset: HashSet<String>,
    substitution_depth: u8,
    inherited_background_pid: Option<libc::pid_t>,
    shell_pid: u32,
    shell_worker: bool,
    relay_job_stops: bool,
    script_depth: u8,
    sourced_depth: u8,
    loop_depth: usize,
    loop_control: Option<LoopControl>,
    locals: Vec<HashMap<String, SavedVariable>>,
    returned: bool,
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    pub foreground: Option<crate::foreground::Foreground>,
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    running_agent_command: bool,
    pub status: u8,
    pub exited: bool,
    pub options: ShellOptions,
    traps: crate::traps::Traps,
    trap_entry: Option<TrapEntry>,
    ignore_errexit: bool,
}

enum TrapError {
    InvalidCondition(String),
    Utility(String),
}

struct TrapEntry {
    status: u8,
    functions: usize,
    sources: u8,
}

struct SavedVariable {
    value: Option<Vec<u8>>,
    array: Option<BTreeMap<usize, String>>,
    exported: bool,
    readonly: bool,
    getopts_offset: Option<usize>,
    unset: bool,
}

#[derive(Clone, Copy)]
enum LoopControl {
    Break(usize),
    Continue(usize),
}

impl<'a> Invocation<'a> {
    pub fn with_arg0(mut self, arg0: &OsStr) -> Self {
        self.arg0 = arg0.as_bytes().to_vec();
        self
    }

    pub fn new(name: &'a str, args: &[Vec<u8>]) -> Self {
        let inherited_pwd = std::env::var_os("PWD");
        let pwd = crate::directory::logical(inherited_pwd.as_deref().map(std::path::Path::new));
        let mut variables = HashMap::from([
            ("IFS".into(), DEFAULT_IFS.as_bytes().to_vec()),
            ("OPTIND".into(), b"1".to_vec()),
            (
                "PPID".into(),
                unsafe { libc::getppid() }.to_string().into_bytes(),
            ),
        ]);
        if let Ok(pwd) = pwd {
            variables.insert("PWD".into(), pwd.into_os_string().into_vec());
        }
        Self {
            source_encoding: crate::locale::SourceEncoding::startup(),
            diagnostic_marker: None,
            directory_stack: Vec::new(),
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            interactive_history: None,
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            listed_history: false,
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            replayed_history: false,
            name,
            arg0: name.as_bytes().to_vec(),
            args: args.to_vec(),
            getopts_offset: 0,
            lineno_disabled: false,
            persistent_fds: inherited_descriptors(),
            fd_versions: [0; crate::SHELL_FDS],
            expansion_fds: None,
            variables,
            arrays: HashMap::new(),
            hashed_paths: BTreeMap::new(),
            aliases: HashMap::new(),
            functions: HashMap::new(),
            completions: HashMap::new(),
            exported: HashSet::new(),
            readonly: HashSet::new(),
            unset: HashSet::new(),
            substitution_depth: 0,
            inherited_background_pid: None,
            shell_pid: std::process::id(),
            shell_worker: false,
            relay_job_stops: false,
            script_depth: 0,
            sourced_depth: 0,
            loop_depth: 0,
            loop_control: None,
            locals: Vec::new(),
            returned: false,
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            foreground: None,
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            running_agent_command: false,
            status: 0,
            exited: false,
            options: ShellOptions::default(),
            traps: crate::traps::Traps::with_entry_pipe(),
            trap_entry: None,
            ignore_errexit: false,
        }
    }

    pub fn parse(&self, source: &str, more_input: bool) -> Result<Script, ParseError> {
        self.parse_at(source, more_input, 1, None)
    }

    pub(crate) fn parse_at(
        &self,
        source: &str,
        more_input: bool,
        first_line: usize,
        continuation: Option<&mut syntax::ParseContinuation>,
    ) -> Result<Script, ParseError> {
        syntax::parse_with_aliases(
            source,
            Some(&self.aliases),
            more_input,
            self.source_encoding.clone(),
            self.character_locale().as_ref(),
            first_line,
            continuation,
        )
    }

    pub fn run_source(&mut self, source: &str, input: &mut impl BufRead) -> Result<(), String> {
        self.run_source_with_descriptors(source, input, &self.persistent_fds.clone(), false, false)
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    pub(crate) fn run_vi_edit(&mut self, source: &str, input: &mut impl BufRead) {
        self.status = 0;
        let descriptors = self.persistent_fds.clone();
        if let Err(error) =
            self.run_source_with_descriptors(source, input, &descriptors, false, true)
        {
            self.report(&descriptors[2], &format!("vi edit: {error}"));
            self.status = 2;
        }
    }

    pub fn run_command_string(
        &mut self,
        source: &str,
        input: &mut impl BufRead,
    ) -> Result<(), String> {
        self.run_source_with_descriptors(
            source,
            input,
            &self.persistent_fds.clone(),
            self.options.interactive,
            false,
        )
    }

    fn run_source_with_descriptors(
        &mut self,
        source: &str,
        input: &mut dyn BufRead,
        descriptors: &Descriptors,
        recover_syntax: bool,
        record_history: bool,
    ) -> Result<(), String> {
        let versions = self.fd_versions;
        let mut pending = String::new();
        let mut continuation = syntax::ParseContinuation::default();
        let mut first_line = 1;
        let mut lines = source.split_inclusive('\n').peekable();
        while let Some(line) = lines.next() {
            let more_input = lines.peek().is_some();
            self.verbose_input_to(line, &self.updated_descriptors(descriptors, versions)[2]);
            pending.push_str(line);
            match self.parse_at(&pending, more_input, first_line, Some(&mut continuation)) {
                Ok(commands) => {
                    #[cfg(any(target_os = "macos", target_os = "linux"))]
                    if record_history && !commands.is_empty() {
                        let bytes = self.source_encoding.decode(&pending);
                        if let Some(history) = &mut self.interactive_history {
                            history.record(&String::from_utf8_lossy(&bytes));
                        }
                    }
                    let current = self.updated_descriptors(descriptors, versions);
                    self.run_with_descriptors(&commands, input, &current);
                    if self.script_depth == 0 {
                        self.clear_suspension();
                    }
                }
                Err(ParseError::Incomplete(_)) if more_input => continue,
                Err(error) if recover_syntax => {
                    self.report_input_error(&self.syntax_diagnostic(error.message()));
                    self.status = 2;
                }
                Err(error) => return Err(self.syntax_diagnostic(error.message()).into_owned()),
            }
            if self.exited || self.returned || self.loop_control.is_some() {
                return Ok(());
            }
            first_line += pending.bytes().filter(|&byte| byte == b'\n').count();
            pending.clear();
        }
        Ok(())
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    pub fn aliases(&self) -> impl Iterator<Item = &str> {
        self.aliases.keys().map(String::as_str)
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    pub(crate) fn editor_alias(&self, name: &str) -> Option<&str> {
        self.aliases.get(name).map(String::as_str)
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    pub fn run_agent_command(&mut self, pipeline: Vec<Command>) {
        self.running_agent_command = true;
        self.run_pipeline(&pipeline, &mut io::empty());
        self.running_agent_command = false;
    }

    fn agent_command(&self) -> bool {
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        {
            self.running_agent_command
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        {
            false
        }
    }

    pub(crate) fn start_interactive_signals(&mut self) -> io::Result<()> {
        self.traps.start_interactive()
    }

    fn inherit_traps(&mut self, snapshot: BTreeMap<libc::c_int, String>) {
        let pipe_ignored = snapshot.get(&libc::SIGPIPE).is_some_and(String::is_empty);
        crate::traps::inherit_pipe_ignore(pipe_ignored);
        self.traps.inherited_pipe_ignore = pipe_ignored;
        self.traps.inherited = Some(snapshot);
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    pub(crate) fn watches_input_signals(&self) -> bool {
        self.traps.has_signal_actions()
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    pub(crate) fn dispatch_idle_traps(&mut self, input: &mut dyn BufRead) {
        self.dispatch_traps(input, &self.persistent_fds.clone());
    }

    fn dispatch_traps(&mut self, input: &mut dyn BufRead, descriptors: &Descriptors) {
        if self.trap_entry.is_some() || self.exited || self.agent_command() {
            return;
        }
        for signal in crate::traps::take_pending() {
            if let Some(action) = self.traps.get(signal).map(str::to_owned) {
                self.run_trap_action(&action, input, descriptors);
                if self.exited || self.returned {
                    break;
                }
            }
        }
    }

    fn run_trap_action(
        &mut self,
        action: &str,
        input: &mut dyn BufRead,
        descriptors: &Descriptors,
    ) {
        let status = self.status;
        self.trap_entry = Some(TrapEntry {
            status,
            functions: self.locals.len(),
            sources: self.sourced_depth,
        });
        let encoded = self
            .source_encoding
            .encode(action.as_bytes())
            .expect("UTF-8 trap argument");
        if let Err(error) =
            self.run_source_with_descriptors(&encoded, input, descriptors, false, false)
        {
            self.report(&descriptors[2], &format!("trap: {error}"));
        }
        self.trap_entry = None;
        if !self.exited && !self.returned {
            self.status = status;
        }
    }

    pub fn finish(&mut self, input: &mut dyn BufRead, result: Result<u8, String>) -> u8 {
        self.status = match result {
            Ok(status) => status,
            Err(error) => {
                self.report(&self.persistent_fds[2], &error);
                2
            }
        };
        if self.parse_only() {
            return self.status;
        }
        self.dispatch_traps(input, &self.persistent_fds.clone());
        if let Some(action) = self.traps.take_exit() {
            self.exited = false;
            self.run_trap_action(&action, input, &self.persistent_fds.clone());
            self.exited = true;
        }
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        if let Some(foreground) = &mut self.foreground {
            foreground.detach_background();
        }
        self.status
    }

    fn kill(&mut self, args: &[String], descriptors: &Descriptors) {
        let usage = match crate::kill::parse(args) {
            Ok(crate::kill::Action::List(status)) => {
                crate::kill::listing(status).and_then(|text| {
                    descriptors[1]
                        .write(&text)
                        .map_err(|error| error.to_string())
                })
            }
            Ok(crate::kill::Action::Send(signal, targets)) => {
                self.status = 0;
                for target in targets {
                    let result = self.kill_target(target).and_then(|pid| {
                        crate::kill::send(pid, signal).map_err(|error| error.to_string())
                    });
                    if let Err(error) = result {
                        self.report_utility(&descriptors[2], "kill", &format!("{target}: {error}"));
                        self.status = 1;
                    }
                }
                return;
            }
            Err(error) => Err(error),
        };
        self.status = if let Err(error) = usage {
            self.report_utility(&descriptors[2], "kill", &error.to_string());
            1
        } else {
            0
        };
    }

    fn kill_target(&mut self, target: &str) -> Result<libc::pid_t, String> {
        if target.starts_with('%') {
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            if !self.agent_command() {
                return self
                    .foreground
                    .as_mut()
                    .ok_or_else(|| "no matching job".into())
                    .and_then(|jobs| {
                        jobs.signal_target(target)
                            .map_err(|error| error.to_string())
                    });
            }
            return Err("no matching job".into());
        }
        target.parse().map_err(|_| "invalid process ID".into())
    }

    fn trap(&mut self, args: &[String], output: &Descriptor) -> Result<(), TrapError> {
        let (flags, args) = builtin_short_options(args, b"p").map_err(TrapError::Utility)?;
        let defaults = !flags.is_empty();
        if defaults || args.is_empty() {
            let conditions = args
                .iter()
                .map(|name| crate::traps::condition(name))
                .collect::<Result<Vec<_>, _>>()
                .map_err(TrapError::InvalidCondition)?;
            for (name, action) in self.traps.listing(defaults, &conditions) {
                output
                    .write(&format!("trap -- {} {name}\n", quote_value(&action)))
                    .map_err(|error| TrapError::Utility(error.to_string()))?;
            }
            return Ok(());
        }
        let (action, names) =
            if args[0].bytes().all(|byte| byte.is_ascii_digit()) && !args[0].is_empty() {
                ("-", args)
            } else {
                (args[0].as_str(), &args[1..])
            };
        if names.is_empty() {
            return Err(TrapError::Utility(
                "expected an action and at least one condition".into(),
            ));
        }
        let conditions = names
            .iter()
            .map(|name| crate::traps::condition(name))
            .collect::<Result<Vec<_>, _>>()
            .map_err(TrapError::InvalidCondition)?;
        self.traps.inherited = None;
        for signal in conditions {
            self.traps
                .set(
                    signal,
                    action,
                    self.options.interactive && !self.shell_worker,
                )
                .map_err(|error| TrapError::Utility(error.to_string()))?;
        }
        Ok(())
    }

    pub fn verbose_input(&self, text: &str) {
        self.verbose_input_to(text, &self.persistent_fds[2]);
    }

    fn verbose_input_to(&self, text: &str, stderr: &Descriptor) {
        if self.options.verbose && !text.is_empty() {
            self.write_diagnostic(stderr, &self.source_encoding.decode(text));
        }
    }

    fn write_diagnostic(&self, stderr: &Descriptor, text: &[u8]) {
        let _ = crate::diagnostics::write(self.diagnostic_marker.as_deref(), || {
            stderr.write_bytes(text)
        });
    }

    fn report(&self, output: &Descriptor, message: &str) {
        let _ = output.write(&self.messages().render(message));
    }

    fn report_utility(&self, output: &Descriptor, name: &str, detail: &str) {
        let fallback = if name == "getopts" {
            format!("{}: {name}: {detail}", self.name)
        } else {
            format!("{name}: {detail}")
        };
        let _ = output.write(&self.messages().utility(name, detail, &fallback));
    }

    pub(crate) fn messages(&self) -> Messages {
        Messages::new(
            self.locale_setting("LC_MESSAGES"),
            self.variable_os("NLSPATH"),
        )
    }

    pub(crate) fn syntax_diagnostic<'b>(&self, detail: &'b str) -> std::borrow::Cow<'b, str> {
        self.messages().syntax(detail)
    }

    pub fn report_input_error(&self, message: &str) {
        self.report(&self.persistent_fds[2], message);
    }

    pub fn command_read_failed(&mut self, message: &str) -> u8 {
        self.report_input_error(message);
        // finish() must run the EXIT action, but no pending signal actions.
        self.exited = true;
        128
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    pub fn reads_inherited_stdin(&self) -> bool {
        matches!(self.persistent_fds[0], Descriptor::Inherited(0))
    }

    pub fn read_stdin_line(&self, input: &mut dyn BufRead, text: &mut String) -> io::Result<usize> {
        if matches!(self.persistent_fds[0], Descriptor::Inherited(0)) {
            return self.source_encoding.read_line(input, text);
        }
        if matches!(self.persistent_fds[0], Descriptor::Closed) {
            return Ok(0);
        }
        let fd = self.persistent_fds[0].duplicate()?;
        self.source_encoding
            .read_line(&mut BufReader::with_capacity(1, File::from(fd)), text)
    }

    fn last_background_pid(&self) -> Option<libc::pid_t> {
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        if let Some(pid) = self
            .foreground
            .as_ref()
            .and_then(|jobs| jobs.last_background)
        {
            return Some(pid);
        }
        self.inherited_background_pid
    }

    fn parameter_message(&self, message: ParameterMessage) -> String {
        self.messages().parameter(message)
    }

    fn locale_setting(&self, category: &str) -> String {
        ["LC_ALL", category, "LANG"]
            .iter()
            .find_map(|name| self.variable(name).filter(|value| !value.is_empty()))
            .unwrap_or_else(|| "C".into())
    }

    fn character_locale(&self) -> Option<crate::locale::Locale> {
        crate::locale::Locale::new(&self.locale_setting("LC_CTYPE"), "C")
    }

    pub(crate) fn matching_locale(&self) -> Option<crate::locale::Locale> {
        crate::locale::Locale::new(
            &self.locale_setting("LC_CTYPE"),
            &self.locale_setting("LC_COLLATE"),
        )
    }

    fn with_matching_locale<T>(&self, operation: impl FnOnce() -> T) -> T {
        match self.matching_locale() {
            Some(locale) => locale.with(operation),
            None => operation(),
        }
    }

    fn parse_only(&self) -> bool {
        self.options.noexec && !self.options.interactive
    }

    fn set_lineno(&mut self, line: usize) {
        if line != 0 && !self.lineno_disabled {
            self.variables
                .insert("LINENO".into(), line.to_string().into_bytes());
        }
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    fn fc(
        &mut self,
        args: &[String],
        input: &mut dyn BufRead,
        descriptors: &Descriptors,
    ) -> Result<(), String> {
        if !self.options.interactive || self.shell_worker || self.agent_command() {
            return Err("requires interactive shell history".into());
        }
        if self.interactive_history.is_none() {
            self.interactive_history = Some(crate::history::History::new(self));
        }
        match self.interactive_history.as_mut().unwrap().fc(args)? {
            crate::history::Fc::List(listing) => {
                self.listed_history = true;
                descriptors[1]
                    .write(&listing)
                    .map_err(|error| error.to_string())?;
                self.status = 0;
            }
            crate::history::Fc::Replay { mut source, editor } => {
                self.listed_history = true;
                self.replayed_history = true;
                if let Some(editor) = editor {
                    let editor = match editor {
                        Some(editor) => editor,
                        None => {
                            let template = self.variable("FCEDIT").unwrap_or_default();
                            let value = self.parameter_text(&template)?;
                            if value.is_empty() { "ed".into() } else { value }
                        }
                    };
                    let directory = tempfile::tempdir().map_err(|error| error.to_string())?;
                    let path = directory.path().join("commands");
                    std::fs::write(&path, &source).map_err(|error| error.to_string())?;
                    self.status = self.external(
                        &[editor.into(), path.clone().into_os_string()],
                        descriptors.clone(),
                        false,
                        false,
                    );
                    if self.status != 0 {
                        return Ok(());
                    }
                    use std::os::unix::fs::OpenOptionsExt;
                    let mut file = std::fs::OpenOptions::new()
                        .read(true)
                        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
                        .open(path)
                        .map_err(|error| error.to_string())?;
                    if !file
                        .metadata()
                        .map_err(|error| error.to_string())?
                        .is_file()
                    {
                        return Err("editor output is not a regular file".into());
                    }
                    source.clear();
                    std::io::Read::read_to_string(&mut file, &mut source)
                        .map_err(|error| error.to_string())?;
                }
                let encoded = self
                    .source_encoding
                    .encode(source.as_bytes())
                    .map_err(|error| error.to_string())?;
                self.run_nested("fc", &encoded, input, descriptors);
            }
        }
        Ok(())
    }

    fn call_function(
        &mut self,
        name: &str,
        args: &[impl AsRef<OsStr>],
        input: &mut dyn BufRead,
        descriptors: &Descriptors,
    ) {
        if self.script_depth >= 32 {
            self.report(&descriptors[2], &format!("{name}: nesting too deep"));
            self.status = 2;
            return;
        }
        let body = self.functions[name].clone();
        let previous = std::mem::replace(
            &mut self.args,
            args.iter()
                .map(|arg| arg.as_ref().as_bytes().to_vec())
                .collect(),
        );
        self.locals.push(HashMap::new());
        self.script_depth += 1;
        self.run_with_descriptors(&body, input, descriptors);
        self.script_depth -= 1;
        let locals = self.locals.pop().unwrap();
        self.restore_variables(locals);
        self.returned = false;
        self.args = previous;
    }

    fn restore_variables(&mut self, variables: HashMap<String, SavedVariable>) {
        for (name, saved) in variables {
            if name == "PATH" {
                self.hashed_paths.clear();
            }
            if let Some(offset) = saved.getopts_offset {
                self.getopts_offset = offset;
            }
            if let Some(value) = saved.value {
                self.variables.insert(name.clone(), value);
            } else {
                self.variables.remove(&name);
            }
            if let Some(array) = saved.array {
                self.arrays.insert(name.clone(), array);
            } else {
                self.arrays.remove(&name);
            }
            if saved.unset {
                self.unset.insert(name.clone());
            } else {
                self.unset.remove(&name);
            }
            if saved.readonly {
                self.readonly.insert(name.clone());
            } else {
                self.readonly.remove(&name);
            }
            if saved.exported {
                self.exported.insert(name);
            } else {
                self.exported.remove(&name);
            }
        }
    }

    fn assign_array(&mut self, name: &str, words: &[Word], local: bool) -> Result<u8, String> {
        self.ensure_writable(name)?;
        let mut status = None;
        let values = text_operands(&self.expand_words(words, &mut status)?)?;
        if local {
            self.save_local(name)?;
        }
        self.hide_scalar(name);
        self.arrays
            .insert(name.into(), values.into_iter().enumerate().collect());
        Ok(status.unwrap_or(0))
    }

    fn save_local(&mut self, name: &str) -> Result<(), String> {
        let saved = self.save_variable(name);
        let frame = self
            .locals
            .last_mut()
            .ok_or("local: only available in a function")?;
        frame.entry(name.into()).or_insert(saved);
        Ok(())
    }

    fn save_variable(&self, name: &str) -> SavedVariable {
        SavedVariable {
            value: self.variables.get(name).cloned(),
            array: self.arrays.get(name).cloned(),
            exported: self.exported.contains(name),
            readonly: self.readonly.contains(name),
            getopts_offset: (name == "OPTIND").then_some(self.getopts_offset),
            unset: self.unset.contains(name),
        }
    }

    fn set_locals(&mut self, args: &[String], output: &Descriptor) -> u8 {
        if self.locals.is_empty() {
            self.report(output, "local: only available in a function");
            return 2;
        }
        for arg in args {
            let (name, value) = arg.split_once('=').unwrap_or((arg, ""));
            if !valid_name(name) {
                self.report(output, "local: expected a variable name or assignment");
                return 2;
            }
            if let Err(error) = self.ensure_writable(name) {
                self.report(output, &format!("local: {error}"));
                return 2;
            }
            self.save_local(name).expect("local frame checked above");
            self.arrays.remove(name);
            self.assign_value(name, value.into())
                .expect("writable variable checked above");
            self.unset.remove(name);
        }
        0
    }

    fn run_nested(
        &mut self,
        name: &str,
        source: &str,
        input: &mut dyn BufRead,
        descriptors: &Descriptors,
    ) -> bool {
        if self.script_depth >= 32 {
            self.report(&descriptors[2], &format!("{name}: nesting too deep"));
            self.status = 2;
            return false;
        }
        self.script_depth += 1;
        self.status = 0;
        let result =
            self.run_source_with_descriptors(source, input, descriptors, false, name == "fc");
        self.script_depth -= 1;
        if let Err(error) = result {
            if name == "fc" {
                self.report_utility(&descriptors[2], name, &error);
            } else {
                self.report(&descriptors[2], &format!("{name}: {error}"));
            }
            self.status = 2;
            return false;
        }
        true
    }

    fn update_aliases(
        &mut self,
        builtin: &str,
        args: &[String],
        output: &Descriptor,
    ) -> Result<(), String> {
        let args = if builtin == "unalias" {
            let (flags, operands) = builtin_short_options(args, b"a")?;
            if !flags.is_empty() {
                if !operands.is_empty() {
                    return Err("-a does not take operands".into());
                }
                self.aliases.clear();
                return Ok(());
            }
            operands
        } else {
            match args {
                [flag, operands @ ..] if flag == "--" => operands,
                _ => args,
            }
        };
        if builtin == "unalias" {
            if args.is_empty() {
                return Err("expected an alias name".into());
            }
            let mut missing = None;
            for name in args {
                if self.aliases.remove(name).is_none() && missing.is_none() {
                    missing = Some(name);
                }
            }
            return match missing {
                Some(name) => Err(format!("{name}: alias not found")),
                None => Ok(()),
            };
        }
        let print = |name: &str, value: &str| {
            let decoded = self.source_encoding.decode(value);
            let value = String::from_utf8_lossy(&decoded);
            output
                .write(&format!("{name}='{}'\n", value.replace('\'', "'\\''")))
                .map_err(|error| error.to_string())
        };
        if args.is_empty() {
            let mut aliases: Vec<_> = self.aliases.iter().collect();
            aliases.sort_unstable();
            for (name, value) in aliases {
                print(name, value)?;
            }
        }
        let mut missing = None;
        for arg in args {
            if let Some((name, value)) = arg.split_once('=') {
                if name.is_empty()
                    || !name
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"_-.!%,@".contains(&c))
                {
                    return Err("invalid alias name".into());
                }
                let encoded = self
                    .source_encoding
                    .encode(value.as_bytes())
                    .expect("UTF-8 alias argument");
                self.aliases.insert(name.to_owned(), encoded.into_owned());
            } else if let Some(value) = self.aliases.get(arg) {
                print(arg, value)?;
            } else if missing.is_none() {
                missing = Some(arg);
            }
        }
        match missing {
            Some(name) => Err(format!("{name}: alias not found")),
            None => Ok(()),
        }
    }

    fn read_source_file(
        &self,
        path: &str,
        cwd_fallback: bool,
    ) -> io::Result<(std::path::PathBuf, String)> {
        if !path.contains('/') {
            for candidate in std::env::split_paths(&self.command_path()).map(|dir| dir.join(path)) {
                if let Ok(mut file) = File::open(&candidate) {
                    if file.metadata()?.is_dir() {
                        continue;
                    }
                    let mut bytes = Vec::new();
                    file.read_to_end(&mut bytes)?;
                    let source = self
                        .source_encoding
                        .encode(&bytes)
                        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?
                        .into_owned();
                    return Ok((candidate, source));
                }
            }
            if !cwd_fallback {
                return Err(io::Error::from(io::ErrorKind::NotFound));
            }
        }
        let bytes = std::fs::read(path)?;
        let source = self
            .source_encoding
            .encode(&bytes)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?
            .into_owned();
        Ok((path.into(), source))
    }

    fn set(&mut self, args: &[OsString], output: &Descriptor) -> Result<(), String> {
        if args.is_empty() {
            let mut variables: BTreeMap<_, _> = std::env::vars_os()
                .filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_vec())))
                .filter(|(name, _)| valid_name(name) && !self.unset.contains(name))
                .collect();
            variables.extend(self.variables.clone());
            let mut entries: Vec<_> = variables
                .into_iter()
                .map(|(name, value)| {
                    let key =
                        CString::new(name.as_bytes()).expect("variable names do not contain NUL");
                    (name, value, key)
                })
                .collect();
            self.with_matching_locale(|| {
                entries.sort_unstable_by(|(left, _, lkey), (right, _, rkey)| {
                    crate::locale::Locale::collate(lkey, rkey).then_with(|| left.cmp(right))
                });
            });
            for (name, value, _) in entries {
                let quoted = quote_scalar(&value);
                output
                    .write(&format!("{name}={quoted}\n"))
                    .map_err(|error| error.to_string())?;
            }
            return Ok(());
        }
        let mut remaining = args;
        let mut options = self.options;
        while let [flag, rest @ ..] = remaining {
            match flag.to_str() {
                Some("-o" | "+o") if rest.is_empty() => {
                    for (name, active) in options.named() {
                        let line = if flag == "-o" {
                            format!("{name} {}\n", if active { "on" } else { "off" })
                        } else {
                            format!("set {}o {name}\n", if active { '-' } else { '+' })
                        };
                        output.write(&line).map_err(|error| error.to_string())?;
                    }
                    break;
                }
                Some("--") => {
                    self.args = rest.iter().map(|arg| arg.as_bytes().to_vec()).collect();
                    break;
                }
                Some(value) if value.len() > 1 && value.starts_with(['-', '+']) => {
                    let (enabled, short, named) = crate::options::split_group(value);
                    for letter in short.chars() {
                        options.set_short(letter, enabled)?;
                    }
                    remaining = rest;
                    if let Some(name) = named {
                        let name = if name.is_empty() {
                            let (name, tail) = rest
                                .split_first()
                                .ok_or("expected an option name after o")?;
                            remaining = tail;
                            name.to_str().ok_or("expected UTF-8 option name")?
                        } else {
                            name
                        };
                        options.set_named(name, enabled)?;
                    }
                }
                None if flag.as_bytes().len() > 1 && flag.as_bytes().starts_with(b"-") => {
                    return Err("expected UTF-8 option flags".into());
                }
                _ => {
                    self.args = remaining
                        .iter()
                        .map(|arg| arg.as_bytes().to_vec())
                        .collect();
                    break;
                }
            }
        }
        self.options = options;
        Ok(())
    }

    fn list_exports(&self, output: &Descriptor) -> Result<(), String> {
        let mut names: BTreeSet<_> = self.exported.iter().cloned().collect();
        names.extend(
            std::env::vars_os()
                .filter_map(|(name, _)| name.into_string().ok())
                .filter(|name| valid_name(name) && self.inherits_export(name)),
        );
        let mut listing = String::new();
        for name in names {
            listing.push_str("export ");
            listing.push_str(&name);
            if let Some(value) = self.variable_os(&name) {
                listing.push('=');
                listing.push_str(&quote_scalar(value.as_bytes()));
            }
            listing.push('\n');
        }
        output.write(&listing).map_err(|error| error.to_string())
    }

    fn inherits_export(&self, name: &str) -> bool {
        !self.unset.contains(name)
            && (!matches!(name, "OPTIND" | "OPTARG") || self.exported.contains(name))
    }

    fn execution_environment(&self) -> (OsString, HashMap<OsString, OsString>) {
        let path = self.command_path();
        let mut env: HashMap<OsString, OsString> = std::env::vars_os()
            .filter(|(name, _)| name.to_str().is_none_or(|name| self.inherits_export(name)))
            .collect();
        for (name, value) in &self.variables {
            if self.exported.contains(name) || env.contains_key(OsStr::new(name)) {
                env.insert(name.into(), OsString::from_vec(value.clone()));
            }
        }
        (path, env)
    }

    fn read(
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

    fn getopts(&mut self, args: &[String], stderr: &Descriptor) -> Result<u8, String> {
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

    fn mark_readonly(&mut self, args: &[OsString], output: &Descriptor) -> Result<(), String> {
        let operands = listing_operands(args)?;
        if operands.is_none() || args.is_empty() {
            let mut names: Vec<_> = self.readonly.iter().collect();
            names.sort_unstable();
            for name in names {
                let binding = match self.variable_os(name) {
                    Some(value) => format!("{name}={}", quote_scalar(value.as_bytes())),
                    None => name.clone(),
                };
                output
                    .write(&format!("readonly {binding}\n"))
                    .map_err(|error| error.to_string())?;
            }
            return Ok(());
        }
        for arg in operands.unwrap_or_default() {
            let bytes = arg.as_bytes();
            let boundary = bytes
                .iter()
                .position(|&byte| byte == b'=')
                .unwrap_or(bytes.len());
            let name = std::str::from_utf8(&bytes[..boundary]).unwrap_or_default();
            if !valid_name(name) {
                return Err("expected a variable name or assignment".into());
            }
            if let Some(value) = bytes.get(boundary + 1..) {
                self.assign_bytes(name, value.to_vec())?;
            }
            self.readonly.insert(name.into());
        }
        Ok(())
    }

    fn ensure_writable(&self, name: &str) -> Result<(), String> {
        if self.readonly.contains(name) {
            Err(format!(
                "{name}: {}",
                self.parameter_message(ParameterMessage::ReadOnly)
            ))
        } else {
            Ok(())
        }
    }

    fn assign_value(&mut self, name: &str, value: String) -> Result<(), String> {
        self.assign_bytes(name, value.into_bytes())
    }

    fn assign_bytes(&mut self, name: &str, value: Vec<u8>) -> Result<(), String> {
        self.ensure_writable(name)?;
        self.note_scalar_assignment_or_unset(name);
        self.variables.insert(name.into(), value);
        if self.options.allexport {
            self.exported.insert(name.into());
        }
        Ok(())
    }

    fn unset_variable(&mut self, name: &str) -> Result<(), String> {
        self.ensure_writable(name)?;
        self.note_scalar_assignment_or_unset(name);
        self.arrays.remove(name);
        self.hide_scalar(name);
        self.exported.remove(name);
        Ok(())
    }

    // Hide both a shell scalar and any inherited environment value, without
    // touching an array of the same name or its variable attributes.
    fn hide_scalar(&mut self, name: &str) {
        self.variables.remove(name);
        self.unset.insert(name.into());
    }

    fn note_scalar_assignment_or_unset(&mut self, name: &str) {
        if name == "LINENO" {
            self.lineno_disabled = true;
        }
        if name == "PATH" {
            self.hashed_paths.clear();
        }
        if name == "OPTIND" {
            self.getopts_offset = 0;
        }
    }

    pub(crate) fn variable_os(&self, name: &str) -> Option<OsString> {
        self.variables
            .get(name)
            .cloned()
            .map(OsString::from_vec)
            .or_else(|| {
                if self.unset.contains(name) {
                    None
                } else {
                    std::env::var_os(name)
                }
            })
    }

    pub fn variable(&self, name: &str) -> Option<String> {
        self.variable_os(name)
            .and_then(|value| value.into_string().ok())
    }
}

// Only utilities that cite XBD 12.2 use this prefix parser. A bare
// hyphen is an operand (notably the reset action of trap).
fn builtin_short_options<'a, T: AsRef<OsStr>>(
    mut args: &'a [T],
    allowed: &[u8],
) -> Result<(Vec<u8>, &'a [T]), String> {
    let mut flags = Vec::new();
    while let [arg, rest @ ..] = args {
        let bytes = arg.as_ref().as_bytes();
        if bytes == b"--" {
            return Ok((flags, rest));
        }
        let Some(group) = bytes.strip_prefix(b"-").filter(|group| !group.is_empty()) else {
            break;
        };
        for &flag in group {
            if !allowed.contains(&flag) {
                return Err(format!(
                    "unsupported option: {}",
                    arg.as_ref().to_string_lossy()
                ));
            }
            flags.push(flag);
        }
        args = rest;
    }
    Ok((flags, args))
}

fn listing_operands(args: &[OsString]) -> Result<Option<&[OsString]>, String> {
    let (flags, operands) = builtin_short_options(args, b"p")?;
    if flags.is_empty() {
        Ok(Some(operands))
    } else if operands.is_empty() {
        Ok(None)
    } else {
        Err("-p does not take operands".into())
    }
}

pub(crate) fn quote_value(value: &str) -> String {
    quote_scalar(value.as_bytes())
}

fn quote_scalar(value: &[u8]) -> String {
    if let Ok(text) = std::str::from_utf8(value) {
        return format!("'{}'", text.replace('\'', "'\\''"));
    }

    use std::fmt::Write as _;
    let mut quoted = String::from("$'");
    // Fixed-width octal escapes cannot consume digits from the next byte.
    for byte in value {
        write!(quoted, "\\{byte:03o}").expect("writing to a String cannot fail");
    }
    quoted.push('\'');
    quoted
}

fn valid_name(name: &str) -> bool {
    let mut chars = name.bytes();
    chars
        .next()
        .is_some_and(|ch| ch == b'_' || ch.is_ascii_alphabetic())
        && chars.all(|ch| ch == b'_' || ch.is_ascii_alphanumeric())
}

#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
mod tests {
    use super::*;

    const CHILD: &str = "ZLEDSH_TEST_AGENT_FOREGROUND_CHILD";
    const TEST: &str =
        "runtime::tests::agent_external_command_keeps_terminal_handoff_with_null_stdin";

    #[test]
    fn agent_external_command_keeps_terminal_handoff_with_null_stdin() {
        if std::env::var_os(CHILD).is_some() {
            let mut invocation = Invocation::new("zledsh", &[]);
            invocation.foreground = Some(crate::foreground::Foreground::new().unwrap());
            let mut run = |source| {
                let mut commands = crate::syntax::parse(source).ok().unwrap();
                let Some(syntax::Statement::Pipeline(pipeline)) = commands.pop() else {
                    panic!("expected a pipeline")
                };
                invocation.run_agent_command(pipeline);
                assert_eq!(invocation.status, 0, "{source}");
            };
            if std::env::var_os(CHILD).as_deref() == Some(std::ffi::OsStr::new("long")) {
                run("/bin/sleep 31");
            }
            run("/usr/bin/touch foo.txt");
            run("/bin/test ! -t 0 > output 2>&1");
            assert!(crate::foreground::Foreground::new().is_ok());
            return;
        }

        check_agent_foreground("short");
    }

    #[test]
    #[ignore = "waits 31 seconds to cross the former command timeout"]
    fn agent_external_command_runs_past_former_timeout() {
        check_agent_foreground("long");
    }

    fn check_agent_foreground(mode: &str) {
        // Re-exec the child test on a controlling PTY, not Cargo's stdin.
        let work = tempfile::tempdir().unwrap();
        let output = crate::test_terminal::test_command(TEST, false)
            .env(CHILD, mode)
            .current_dir(work.path())
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        assert!(
            output.status.success()
                && String::from_utf8_lossy(&output.stdout).contains("1 passed")
                && std::fs::metadata(work.path().join("foo.txt")).is_ok_and(|file| file.len() == 0),
            "{}{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
            std::fs::read_to_string(work.path().join("output")).unwrap_or_default(),
        );
    }
}
