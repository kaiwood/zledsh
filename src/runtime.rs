mod command;
mod command_lookup;
mod descriptors;
mod directory_builtins;
mod expansion;
mod input_builtins;
mod lists;
mod output_builtins;
mod pipeline;
mod print_builtin;
mod redirection;
mod test_builtin;
mod variables;
mod worker;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read};
use std::os::unix::ffi::{OsStrExt, OsStringExt};

use crate::diagnostics::{Messages, ParameterMessage};
use crate::options::ShellOptions;

use crate::syntax::{self, ParseError, Script};

pub(crate) use self::command::{builtin_names, is_builtin};
use self::command::{direct_name, is_special_builtin, text_operands};

use self::redirection::DescriptorState;
use self::variables::{NumericAttribute, SavedVariable, Scalar, TiedParameter};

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
    descriptors: DescriptorState,
    variables: HashMap<String, std::rc::Rc<Scalar>>,
    numeric_attributes: HashMap<String, NumericAttribute>,
    tied_parameters: HashMap<String, TiedParameter>,
    arrays: HashMap<String, BTreeMap<usize, String>>,
    associative_arrays: HashMap<String, BTreeMap<String, String>>,
    hashed_paths: BTreeMap<Vec<u8>, Vec<u8>>,
    aliases: HashMap<String, String>,
    functions: HashMap<String, syntax::FunctionDefinition>,
    trace_current_function_only: bool,
    completions: HashMap<String, String>,
    exported: HashSet<String>,
    readonly: HashSet<String>,
    unset: HashSet<String>,
    inherited_background_pid: Option<libc::pid_t>,
    shell_pid: u32,
    shell_worker: bool,
    relay_job_stops: bool,
    script_depth: usize,
    sourced_depth: usize,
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
    sources: usize,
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
            (
                "IFS".into(),
                Scalar::shared(DEFAULT_IFS.as_bytes().to_vec()),
            ),
            ("OPTIND".into(), Scalar::shared(b"1".to_vec())),
            (
                "PPID".into(),
                Scalar::shared(unsafe { libc::getppid() }.to_string().into_bytes()),
            ),
        ]);
        if let Ok(pwd) = pwd {
            variables.insert(
                "PWD".into(),
                Scalar::shared(pwd.into_os_string().into_vec()),
            );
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
            descriptors: DescriptorState::new(inherited_descriptors()),
            variables,
            numeric_attributes: HashMap::new(),
            tied_parameters: HashMap::new(),
            arrays: HashMap::new(),
            associative_arrays: HashMap::new(),
            hashed_paths: BTreeMap::new(),
            aliases: HashMap::new(),
            functions: HashMap::new(),
            trace_current_function_only: false,
            completions: HashMap::new(),
            exported: HashSet::new(),
            readonly: HashSet::new(),
            unset: HashSet::new(),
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
        self.run_source_with_descriptors(
            source,
            input,
            &self.descriptors.persistent().clone(),
            false,
            false,
        )
        .map(|_| ())
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    pub(crate) fn run_vi_edit(&mut self, source: &str, input: &mut impl BufRead) {
        self.status = 0;
        let descriptors = self.descriptors.persistent().clone();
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
    ) -> Result<u8, String> {
        self.run_source_with_descriptors(
            source,
            input,
            &self.descriptors.persistent().clone(),
            self.options.interactive,
            false,
        )
        .map(|had_commands| if had_commands { self.status } else { 0 })
    }

    fn run_source_with_descriptors(
        &mut self,
        source: &str,
        input: &mut dyn BufRead,
        descriptors: &Descriptors,
        recover_syntax: bool,
        record_history: bool,
    ) -> Result<bool, String> {
        let versions = self.descriptors.versions();
        let mut had_commands = false;
        let mut pending = String::new();
        let mut continuation = syntax::ParseContinuation::default();
        let mut first_line = 1;
        let mut lines = source.split_inclusive('\n').peekable();
        while let Some(line) = lines.next() {
            let more_input = lines.peek().is_some();
            self.verbose_input_to(line, &self.descriptors.resolve(descriptors, versions)[2]);
            pending.push_str(line);
            match self.parse_at(&pending, more_input, first_line, Some(&mut continuation)) {
                Ok(commands) => {
                    had_commands |= !commands.is_empty();
                    #[cfg(any(target_os = "macos", target_os = "linux"))]
                    if record_history && !commands.is_empty() {
                        let bytes = self.source_encoding.decode(&pending);
                        if let Some(history) = &mut self.interactive_history {
                            history.record(&bytes);
                        }
                    }
                    let current = self.descriptors.resolve(descriptors, versions);
                    self.run_with_descriptors(&commands, input, &current);
                    if self.script_depth == 0 {
                        self.clear_suspension();
                    }
                }
                Err(ParseError::Incomplete(_)) if more_input => continue,
                Err(error) if recover_syntax => {
                    had_commands = true;
                    self.report_input_error(&self.syntax_diagnostic(error.message()));
                    self.status = 2;
                }
                Err(error) => return Err(self.syntax_diagnostic(error.message()).into_owned()),
            }
            if self.exited || self.returned || self.loop_control.is_some() {
                return Ok(had_commands);
            }
            first_line += pending.bytes().filter(|&byte| byte == b'\n').count();
            pending.clear();
        }
        Ok(had_commands)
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
    pub fn run_agent_command(&mut self, script: &[syntax::Statement], input: &mut impl BufRead) {
        self.running_agent_command = true;
        self.run(script, input);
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

    fn inherit_traps(&mut self, snapshot: BTreeMap<libc::c_int, Vec<u8>>) {
        let pipe_ignored = snapshot.get(&libc::SIGPIPE).is_some_and(Vec::is_empty);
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
        self.dispatch_traps(input, &self.descriptors.persistent().clone());
    }

    fn dispatch_traps(&mut self, input: &mut dyn BufRead, descriptors: &Descriptors) {
        if self.trap_entry.is_some() || self.exited {
            return;
        }
        for signal in crate::traps::take_pending() {
            if let Some(action) = self.traps.get(signal).map(<[u8]>::to_vec) {
                self.run_trap_action(&action, input, descriptors);
                if self.exited || self.returned {
                    break;
                }
            }
        }
    }

    fn run_trap_action(
        &mut self,
        action: &[u8],
        input: &mut dyn BufRead,
        descriptors: &Descriptors,
    ) {
        let status = self.status;
        self.trap_entry = Some(TrapEntry {
            status,
            functions: self.locals.len(),
            sources: self.sourced_depth,
        });
        let result = self
            .source_encoding
            .encode(action)
            .map_err(|_| "source must be UTF-8".to_owned())
            .and_then(|encoded| {
                self.run_source_with_descriptors(&encoded, input, descriptors, false, false)
            });
        if let Err(error) = result {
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
                self.report(&self.descriptors.persistent()[2], &error);
                2
            }
        };
        if self.parse_only() {
            return self.status;
        }
        self.dispatch_traps(input, &self.descriptors.persistent().clone());
        if let Some(action) = self.traps.take_exit() {
            self.exited = false;
            self.run_trap_action(&action, input, &self.descriptors.persistent().clone());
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
            {
                return self
                    .foreground
                    .as_mut()
                    .ok_or_else(|| "no matching job".into())
                    .and_then(|jobs| {
                        jobs.signal_target(target)
                            .map_err(|error| error.to_string())
                    });
            }
            #[cfg(not(any(target_os = "macos", target_os = "linux")))]
            return Err("no matching job".into());
        }
        target.parse().map_err(|_| "invalid process ID".into())
    }

    fn trap(&mut self, args: &[OsString], output: &Descriptor) -> Result<(), TrapError> {
        let (flags, args) = builtin_short_options(args, b"p").map_err(TrapError::Utility)?;
        let defaults = !flags.is_empty();
        if defaults || args.is_empty() {
            let conditions = args
                .iter()
                .map(|name| crate::traps::condition(name.as_bytes()))
                .collect::<Result<Vec<_>, _>>()
                .map_err(TrapError::InvalidCondition)?;
            for (name, action) in self.traps.listing(defaults, &conditions) {
                output
                    .write(&format!(
                        "trap -- {} {name}\n",
                        quote_native_source(&action)
                    ))
                    .map_err(|error| TrapError::Utility(error.to_string()))?;
            }
            return Ok(());
        }
        let (action, names) =
            if args[0].as_bytes().iter().all(u8::is_ascii_digit) && !args[0].is_empty() {
                (b"-".as_slice(), args)
            } else {
                (args[0].as_bytes(), &args[1..])
            };
        if names.is_empty() {
            return Err(TrapError::Utility(
                "expected an action and at least one condition".into(),
            ));
        }
        let conditions = names
            .iter()
            .map(|name| crate::traps::condition(name.as_bytes()))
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
        self.verbose_input_to(text, &self.descriptors.persistent()[2]);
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
        self.report(&self.descriptors.persistent()[2], message);
    }

    pub fn command_read_failed(&mut self, message: &str) -> u8 {
        self.report_input_error(message);
        // finish() must run the EXIT action, but no pending signal actions.
        self.exited = true;
        128
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    pub fn reads_inherited_stdin(&self) -> bool {
        matches!(self.descriptors.persistent()[0], Descriptor::Inherited(0))
    }

    pub fn read_stdin_line(&self, input: &mut dyn BufRead, text: &mut String) -> io::Result<usize> {
        if matches!(self.descriptors.persistent()[0], Descriptor::Inherited(0)) {
            return self.source_encoding.read_line(input, text);
        }
        if matches!(self.descriptors.persistent()[0], Descriptor::Closed) {
            return Ok(0);
        }
        let fd = self.descriptors.persistent()[0].duplicate()?;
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

    pub(crate) fn with_matching_locale<T>(&self, operation: impl FnOnce() -> T) -> T {
        match self.matching_locale() {
            Some(locale) => locale.with(operation),
            None => operation(),
        }
    }

    fn parse_only(&self) -> bool {
        self.options.noexec && !self.options.interactive
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    fn fc(
        &mut self,
        args: &[OsString],
        list: bool,
        input: &mut dyn BufRead,
        descriptors: &Descriptors,
    ) -> Result<(), String> {
        if !self.options.interactive || self.shell_worker {
            return Err("requires interactive shell history".into());
        }
        if self.interactive_history.is_none() {
            self.interactive_history = Some(crate::history::History::new(self));
        }
        let locale = self.matching_locale();
        match self
            .interactive_history
            .as_mut()
            .unwrap()
            .fc(args, list, locale.as_ref())?
        {
            crate::history::Fc::List(listing) => {
                self.listed_history = true;
                descriptors[1]
                    .write_bytes(&listing)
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
                            let template = self.variable_os("FCEDIT").unwrap_or_default();
                            let value = self.parameter_bytes(template.as_bytes())?;
                            if value.is_empty() {
                                "ed".into()
                            } else {
                                OsString::from_vec(value)
                            }
                        }
                    };
                    let directory = tempfile::tempdir().map_err(|error| error.to_string())?;
                    let path = directory.path().join("commands");
                    std::fs::write(&path, &source).map_err(|error| error.to_string())?;
                    self.status = self.external(
                        &[editor, path.clone().into_os_string()],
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
                    std::io::Read::read_to_end(&mut file, &mut source)
                        .map_err(|error| error.to_string())?;
                }
                let encoded = self
                    .source_encoding
                    .encode(&source)
                    .map_err(|error| error.to_string())?;
                self.run_nested("fc", &encoded, input, descriptors);
            }
        }
        Ok(())
    }

    fn load_function(&mut self, name: &str) -> Result<(), String> {
        let path = self.variable_os("FPATH").ok_or("FPATH is unset")?;
        use std::os::unix::fs::OpenOptionsExt;
        let mut file = std::env::split_paths(&path)
            .map(|dir| dir.join(name))
            .filter_map(|path| {
                std::fs::OpenOptions::new()
                    .read(true)
                    .custom_flags(libc::O_NONBLOCK)
                    .open(path)
                    .ok()
            })
            .find(|file| file.metadata().is_ok_and(|metadata| metadata.is_file()))
            .ok_or("no readable autoload file on FPATH")?;
        // Parse the entire file before running any of its commands.
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)
            .map_err(|error| error.to_string())?;
        let source = self
            .source_encoding
            .encode(&bytes)
            .map_err(|error| error.to_string())?;
        let body = self
            .parse(&source, false)
            .map_err(|error| error.message().to_string())?;
        let definition = self.functions.get_mut(name).expect("registered autoload");
        definition.body = body;
        definition.autoload = false;
        let mut source = b"{\n".to_vec();
        source.extend_from_slice(&bytes);
        if !source.ends_with(b"\n") {
            source.push(b'\n');
        }
        source.push(b'}');
        definition.source = source;
        Ok(())
    }

    fn call_function(
        &mut self,
        name: &str,
        args: &[impl AsRef<OsStr>],
        input: &mut dyn BufRead,
        descriptors: &Descriptors,
    ) {
        if !crate::stack::available() {
            self.report(
                &descriptors[2],
                &format!("{name}: {}", crate::stack::EXHAUSTED),
            );
            self.status = 2;
            return;
        }
        if self.functions[name].autoload {
            if let Err(error) = self.load_function(name) {
                self.report(&descriptors[2], &format!("{name}: {error}"));
                self.status = 1;
                return;
            }
        }
        let definition = &self.functions[name];
        let body = definition.body.clone();
        let trace = definition.trace;
        let previous_local_trace = self.trace_current_function_only;
        let saved_trace = self.options.xtrace;
        if trace.is_some() || previous_local_trace {
            self.options.xtrace = trace.is_some();
        }
        self.trace_current_function_only = trace == Some(false);
        let previous = std::mem::replace(
            &mut self.args,
            args.iter()
                .map(|arg| arg.as_ref().as_bytes().to_vec())
                .collect(),
        );
        self.locals.push(HashMap::new());
        self.script_depth += 1;
        self.run_with_descriptors(&body, input, descriptors);
        self.trace_current_function_only = previous_local_trace;
        if trace.is_some() || previous_local_trace {
            self.options.xtrace = saved_trace;
        }
        self.script_depth -= 1;
        let locals = self.locals.pop().unwrap();
        self.restore_variables(locals);
        self.returned = false;
        self.args = previous;
    }

    fn run_nested(
        &mut self,
        name: &str,
        source: &str,
        input: &mut dyn BufRead,
        descriptors: &Descriptors,
    ) -> bool {
        if !crate::stack::available() {
            self.report(
                &descriptors[2],
                &format!("{name}: {}", crate::stack::EXHAUSTED),
            );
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

    fn unalias(&mut self, args: &[String]) -> Result<(), String> {
        let (flags, args) = builtin_short_options(args, b"a")?;
        if !flags.is_empty() {
            if !args.is_empty() {
                return Err("-a does not take operands".into());
            }
            self.aliases.clear();
            return Ok(());
        }
        if args.is_empty() {
            return Err("expected an alias name".into());
        }
        let mut missing = None;
        for name in args {
            if self.aliases.remove(name).is_none() && missing.is_none() {
                missing = Some(name);
            }
        }
        match missing {
            Some(name) => Err(format!("{name}: alias not found")),
            None => Ok(()),
        }
    }

    fn alias(&mut self, args: &[OsString], output: &Descriptor) -> Result<(), String> {
        let args = match args {
            [flag, operands @ ..] if flag == "--" => operands,
            _ => args,
        };
        let print = |name: &str, value: &str| {
            let decoded = self.source_encoding.decode(value);
            output
                .write(&format!("{name}={}\n", quote_native_source(&decoded)))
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
            let bytes = arg.as_bytes();
            if let Some(split) = bytes.iter().position(|&byte| byte == b'=') {
                let name = std::str::from_utf8(&bytes[..split])
                    .ok()
                    .filter(|name| {
                        !name.is_empty()
                            && name
                                .bytes()
                                .all(|c| c.is_ascii_alphanumeric() || b"_-.!%,@".contains(&c))
                    })
                    .ok_or("invalid alias name")?;
                let encoded = self.source_encoding.encode(&bytes[split + 1..]).map_err(
                    |_| "alias replacement must be valid in the startup source encoding",
                )?;
                self.aliases.insert(name.to_owned(), encoded.into_owned());
            } else if let Some((name, value)) = arg
                .to_str()
                .and_then(|name| self.aliases.get_key_value(name))
            {
                print(name, value)?;
            } else if missing.is_none() {
                missing = Some(arg);
            }
        }
        match missing {
            Some(name) => Err(format!("{}: alias not found", name.to_string_lossy())),
            None => Ok(()),
        }
    }

    fn read_source_file(
        &self,
        path: &OsStr,
        cwd_fallback: bool,
    ) -> io::Result<(std::path::PathBuf, String)> {
        if !path.as_bytes().contains(&b'/') {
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

pub(crate) fn quote_value(value: &str) -> String {
    quote_scalar(value.as_bytes())
}

fn quote_scalar(value: &[u8]) -> String {
    if let Ok(text) = std::str::from_utf8(value) {
        return format!("'{}'", text.replace('\'', "'\\''"));
    }

    quote_octal(value)
}

// Replay source operands without requiring these bytes to be valid in the
// startup encoding used to parse the listing itself.
fn quote_native_source(value: &[u8]) -> String {
    if value.is_ascii() {
        quote_scalar(value)
    } else {
        quote_octal(value)
    }
}

pub(crate) fn quote_octal(value: &[u8]) -> String {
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
    const TEST: &str = "runtime::tests::agent_external_command_keeps_terminal_handoff";

    #[test]
    fn agent_external_command_keeps_terminal_handoff() {
        if std::env::var_os(CHILD).is_some() {
            let mut invocation = Invocation::new("zledsh", &[]);
            invocation.foreground = Some(crate::foreground::Foreground::new().unwrap());
            let mut run = |source| {
                let script = crate::syntax::parse(source).ok().unwrap();
                invocation.run_agent_command(&script, &mut io::empty());
                assert_eq!(invocation.status, 0, "{source}");
            };
            if std::env::var_os(CHILD).as_deref() == Some(std::ffi::OsStr::new("long")) {
                run("/bin/sleep 31");
            }
            run("/usr/bin/touch foo.txt");
            run("/bin/test -t 1");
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
