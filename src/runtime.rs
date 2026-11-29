mod descriptors;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ffi::{CStr, CString, OsStr, OsString};
use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, BufReader, BufWriter, Read, Seek, Write};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::process::Stdio;
use std::rc::Rc;

use crate::diagnostics::{Messages, ParameterMessage};
use crate::{options::ShellOptions, process};

use crate::syntax::{
    self, ArrayIndex, CaseClause, Command, ParameterOperator, ParseError, Part, Redirect,
    RedirectKind, Script, Statement, Word,
};

use self::descriptors::{
    Descriptor, Descriptors, closed_stdio, here_input, inherited_descriptors, open_noclobber,
    read_from, stage, worker_descriptors, write_path,
};

const DEFAULT_PATH: &str = "/usr/bin:/bin";
const DEFAULT_IFS: &str = " \t\n";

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
    let mut buffer = vec![0u8; 1024];
    loop {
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
        if status == libc::ERANGE && buffer.len() < 1024 * 1024 {
            buffer.resize(buffer.len() * 2, 0);
        } else if status != 0 || found.is_null() {
            return None;
        } else {
            // SAFETY: getpwnam_r succeeded and found points to the initialized entry.
            let home = unsafe { (*found).pw_dir };
            if home.is_null() {
                return None;
            }
            // SAFETY: pw_dir points into the live result buffer.
            return Some(unsafe { CStr::from_ptr(home) }.to_bytes().to_vec());
        }
    }
}

fn field_bytes(field: Field) -> Vec<u8> {
    field.into_iter().flat_map(|part| part.text).collect()
}

fn field_text(field: Field) -> Result<String, String> {
    String::from_utf8(field_bytes(field)).map_err(|_| "expected UTF-8 text".into())
}

fn ifs_delimiters<'a>(ifs: &'a [u8], locale: Option<&crate::locale::Locale>) -> Vec<&'a [u8]> {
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

// State inherited by both native workers and checked assistant builtin stages.
#[derive(serde::Serialize, serde::Deserialize)]
struct WorkerContext {
    source_encoding: crate::locale::SourceEncoding,
    arg0: Vec<u8>,
    hashed_paths: BTreeMap<String, Vec<u8>>,
    shell_pid: u32,
    args: Vec<Vec<u8>>,
    getopts_offset: usize,
    lineno_disabled: bool,
    options: ShellOptions,
    trap_snapshot: BTreeMap<libc::c_int, String>,
    directory_stack: Vec<String>,
    ignore_errexit: bool,
    variables: HashMap<String, Vec<u8>>,
    exported: HashSet<String>,
    readonly: HashSet<String>,
    unset: HashSet<String>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct PipelineWorkerState {
    name: String,
    context: WorkerContext,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct WorkerState {
    name: String,
    context: WorkerContext,
    diagnostic_marker: Option<std::path::PathBuf>,
    task: WorkerTask,
    arrays: HashMap<String, BTreeMap<usize, String>>,
    aliases: HashMap<String, String>,
    functions: HashMap<String, Script>,
    depth: u8,
    status: u8,
    last_background_pid: Option<libc::pid_t>,
}

#[derive(serde::Serialize, serde::Deserialize)]
enum WorkerTask {
    Script(String),
    List(Script),
    Stage(Command),
    Complete {
        function: String,
        words: Vec<String>,
    },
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
        self.parse_at(source, more_input, 1)
    }

    pub(crate) fn parse_at(
        &self,
        source: &str,
        more_input: bool,
        first_line: usize,
    ) -> Result<Script, ParseError> {
        syntax::parse_with_aliases(
            source,
            Some(&self.aliases),
            more_input,
            self.source_encoding.clone(),
            self.character_locale().as_ref(),
            first_line,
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
        let mut first_line = 1;
        let mut lines = source.split_inclusive('\n').peekable();
        while let Some(line) = lines.next() {
            let more_input = lines.peek().is_some();
            self.verbose_input_to(line, &self.updated_descriptors(descriptors, versions)[2]);
            pending.push_str(line);
            match self.parse_at(&pending, more_input, first_line) {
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

    pub fn run(&mut self, script: &[Statement], input: &mut impl BufRead) {
        self.run_with_descriptors(script, input, &self.persistent_fds.clone());
        self.clear_suspension();
    }

    fn clear_suspension(&mut self) {
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        if let Some(jobs) = &mut self.foreground {
            jobs.suspended_foreground = false;
        }
    }

    fn run_with_descriptors(
        &mut self,
        script: &[Statement],
        input: &mut dyn BufRead,
        descriptors: &Descriptors,
    ) {
        let previous = self
            .expansion_fds
            .replace((descriptors.clone(), self.fd_versions));
        self.run_list(script, input, descriptors);
        self.expansion_fds = previous;
    }

    fn run_list(
        &mut self,
        script: &[Statement],
        input: &mut dyn BufRead,
        descriptors: &Descriptors,
    ) {
        let versions = self.fd_versions;
        for statement in script {
            if self.interrupted() {
                break;
            }
            let base = descriptors;
            let current = self.updated_descriptors(base, versions);
            self.dispatch_traps(input, &current);
            if self.interrupted() {
                break;
            }
            let descriptors = &current;
            let statement = if let Statement::Located(line, inner) = statement {
                self.set_lineno(*line);
                inner.as_ref()
            } else {
                statement
            };
            match statement {
                Statement::Located(..) => unreachable!("command location already unwrapped"),
                Statement::Pipeline(pipeline) => {
                    self.run_pipeline_with_descriptors(pipeline, input, descriptors);
                    self.dispatch_traps(input, &self.updated_descriptors(base, versions));
                    self.check_errexit();
                }
                Statement::Conditional(condition) => {
                    self.status = match self.evaluate_condition(condition) {
                        Ok(matched) => u8::from(!matched),
                        Err(error) => {
                            self.report(&descriptors[2], &format!("[[: {error}"));
                            2
                        }
                    };
                    self.check_errexit();
                }
                Statement::Arithmetic(expression) => {
                    self.status = match self.evaluate_arithmetic(expression, &mut None) {
                        Ok(value) => u8::from(value == 0),
                        Err(error) => {
                            self.report(&descriptors[2], &format!("arithmetic command: {error}"));
                            if self.exited { 2 } else { 1 }
                        }
                    };
                    self.check_errexit();
                }
                Statement::Group(body) => self.run_with_descriptors(body, input, descriptors),
                Statement::Redirected { command, redirects } => {
                    let mut local = descriptors.clone();
                    if let Err(error) = self.redirect(redirects, &mut local, &mut None) {
                        self.report(&local[2], &error);
                        self.status = if self.exited { 2 } else { 1 };
                        self.check_errexit();
                    } else {
                        self.run_with_descriptors(
                            std::slice::from_ref(command.as_ref()),
                            input,
                            &local,
                        );
                    }
                }
                Statement::Subshell(body) => {
                    self.status = match self
                        .subshell_stage(body, descriptors)
                        .and_then(|stage| self.start_stages(vec![stage], false))
                    {
                        Ok(status) => status,
                        Err(error) => {
                            self.report(&descriptors[2], &format!("subshell: {error}"));
                            2
                        }
                    };
                    self.check_errexit();
                }
                Statement::Negated(inner) => {
                    self.run_tested_list(std::slice::from_ref(inner.as_ref()), input, descriptors);
                    if !self.interrupted() {
                        self.status = u8::from(self.status == 0);
                    }
                }
                Statement::Async(inner, label) => {
                    self.status = match self.start_async(inner, label, descriptors) {
                        Ok(status) => status,
                        Err(error) => {
                            self.report(&descriptors[2], &format!("background list: {error}"));
                            1
                        }
                    };
                }
                Statement::AndOr { first, rest } => {
                    self.run_tested_list(std::slice::from_ref(first.as_ref()), input, descriptors);
                    for (index, (on_success, statement)) in rest.iter().enumerate() {
                        if self.interrupted() {
                            break;
                        }
                        if (self.status == 0) == *on_success {
                            let current = self.updated_descriptors(base, versions);
                            let descriptors = &current;
                            let command = std::slice::from_ref(statement);
                            if index + 1 == rest.len() {
                                self.run_with_descriptors(command, input, descriptors);
                            } else {
                                self.run_tested_list(command, input, descriptors);
                            }
                        }
                    }
                }
                Statement::Array { name, words, local } => {
                    self.status = match self.assign_array(name, words, *local) {
                        Ok(status) => status,
                        Err(error) => {
                            self.report(&descriptors[2], &error);
                            2
                        }
                    };
                    self.check_errexit();
                }
                Statement::Function { name, body } => {
                    self.functions.insert(name.clone(), body.clone());
                    self.status = 0;
                }
                Statement::For { name, words, body } => {
                    let items = match words {
                        Some(words) => match self.expand_words(words, &mut None) {
                            Ok(items) => items.into_iter().map(OsString::into_vec).collect(),
                            Err(error) => {
                                self.report(&descriptors[2], &error);
                                self.status = 2;
                                self.check_errexit();
                                continue;
                            }
                        },
                        None => self.args.clone(),
                    };
                    if items.is_empty() {
                        self.status = 0;
                        continue;
                    }
                    self.loop_depth += 1;
                    for item in items {
                        if let Err(error) = self.assign_bytes(name, item) {
                            let error = self.parameter_error(error);
                            self.report(&descriptors[2], &error);
                            self.status = 2;
                            self.check_errexit();
                            break;
                        }
                        self.run_with_descriptors(
                            body,
                            input,
                            &self.updated_descriptors(base, versions),
                        );
                        if !self.next_iteration() {
                            break;
                        }
                    }
                    self.loop_depth -= 1;
                }
                Statement::While {
                    until,
                    condition,
                    body,
                } => {
                    let mut last = 0;
                    self.loop_depth += 1;
                    loop {
                        self.run_tested_list(
                            condition,
                            input,
                            &self.updated_descriptors(base, versions),
                        );
                        if self.interrupted() {
                            last = self.status;
                            if self.next_iteration() {
                                continue;
                            }
                            break;
                        }
                        if (self.status != 0) != *until {
                            break;
                        }
                        self.run_with_descriptors(
                            body,
                            input,
                            &self.updated_descriptors(base, versions),
                        );
                        last = self.status;
                        if !self.next_iteration() {
                            break;
                        }
                    }
                    self.loop_depth -= 1;
                    self.status = last;
                }
                Statement::Case { word, clauses } => match self.select_case(word, clauses) {
                    Ok(Some(index)) => {
                        let mut ran_body = false;
                        for clause in &clauses[index..] {
                            if !clause.body.is_empty() {
                                self.run_with_descriptors(
                                    &clause.body,
                                    input,
                                    &self.updated_descriptors(base, versions),
                                );
                                ran_body = true;
                            }
                            if !clause.fallthrough || self.interrupted() {
                                break;
                            }
                        }
                        if !ran_body {
                            self.status = 0;
                        }
                    }
                    Ok(_) => self.status = 0,
                    Err(error) => {
                        self.report(&descriptors[2], &error);
                        self.status = 2;
                        self.check_errexit();
                    }
                },
                Statement::If {
                    branches,
                    otherwise,
                } => {
                    let mut selected = otherwise;
                    for (condition, body) in branches {
                        self.run_tested_list(
                            condition,
                            input,
                            &self.updated_descriptors(base, versions),
                        );
                        if self.interrupted() {
                            return;
                        }
                        if self.status == 0 {
                            selected = body;
                            break;
                        }
                    }
                    if selected.is_empty() {
                        self.status = 0;
                    } else {
                        self.run_with_descriptors(
                            selected,
                            input,
                            &self.updated_descriptors(base, versions),
                        );
                    }
                }
            }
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

    fn updated_descriptors(
        &self,
        base: &Descriptors,
        versions: [u64; crate::SHELL_FDS],
    ) -> Descriptors {
        // Keep command-local redirects except where exec has since replaced a descriptor.
        std::array::from_fn(|fd| {
            if self.fd_versions[fd] == versions[fd] {
                base[fd].clone()
            } else {
                self.persistent_fds[fd].clone()
            }
        })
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

    fn run_tested_list(
        &mut self,
        script: &[Statement],
        input: &mut dyn BufRead,
        descriptors: &Descriptors,
    ) {
        let previous = std::mem::replace(&mut self.ignore_errexit, true);
        self.run_with_descriptors(script, input, descriptors);
        self.ignore_errexit = previous;
    }

    fn check_errexit(&mut self) {
        if self.options.errexit && !self.ignore_errexit && self.status != 0 && !self.agent_command()
        {
            self.exited = true;
        }
    }

    fn evaluate_condition(&mut self, condition: &syntax::Condition) -> Result<bool, String> {
        use syntax::Condition;
        let value =
            |shell: &mut Self, word| shell.expand(word, &mut None).map(|fields| fields.join(" "));
        match condition {
            Condition::Not(inner) => Ok(!self.evaluate_condition(inner)?),
            Condition::All(terms) => {
                for term in terms {
                    if !self.evaluate_condition(term)? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            Condition::Any(terms) => {
                for term in terms {
                    if self.evaluate_condition(term)? {
                        return Ok(true);
                    }
                }
                Ok(false)
            }
            Condition::Value(word) => Ok(!value(self, word)?.is_empty()),
            Condition::Unary(operator, word) => {
                let text = value(self, word)?;
                if operator == "-v" {
                    Ok(self.variable_os(&text).is_some())
                } else {
                    Ok(crate::condition::unary(operator, &text))
                }
            }
            Condition::Binary(left, operator, right) => {
                let left = value(self, left)?;
                match operator.as_str() {
                    "=" | "==" | "!=" => {
                        let pattern = self.expand_pattern(right, &mut None)?;
                        let matched =
                            self.with_matching_locale(|| pattern.matches(left.as_bytes()));
                        Ok(matched != (operator == "!="))
                    }
                    "=~" => {
                        let fields = self.expand_parts(right, &mut None, false, false)?;
                        let mut regex = String::new();
                        for (index, field) in fields.iter().enumerate() {
                            if index != 0 {
                                regex.push(' ');
                            }
                            for part in field {
                                let text = std::str::from_utf8(&part.text)
                                    .map_err(|_| "expected UTF-8 regex")?;
                                if part.origin == Origin::Quoted {
                                    regex.push_str(&crate::condition::quote_regex(text));
                                } else {
                                    regex.push_str(text);
                                }
                            }
                        }
                        crate::condition::regex(&left, &regex)
                    }
                    "-eq" | "-ne" | "-lt" | "-le" | "-gt" | "-ge" => {
                        let right = value(self, right)?;
                        let a = self.evaluate_arithmetic_text(&left)?;
                        let b = self.evaluate_arithmetic_text(&right)?;
                        Ok(match operator.as_str() {
                            "-eq" => a == b,
                            "-ne" => a != b,
                            "-lt" => a < b,
                            "-le" => a <= b,
                            "-gt" => a > b,
                            _ => a >= b,
                        })
                    }
                    _ => Ok(crate::condition::binary(
                        operator,
                        &left,
                        &value(self, right)?,
                    )),
                }
            }
        }
    }

    fn select_case(
        &mut self,
        word: &Word,
        clauses: &[CaseClause],
    ) -> Result<Option<usize>, String> {
        let word = self
            .expand_parts(word, &mut None, false, false)?
            .into_iter()
            .map(field_bytes)
            .collect::<Vec<_>>()
            .join(&b' ');
        for (index, clause) in clauses.iter().enumerate() {
            for pattern in &clause.patterns {
                let pattern = self.expand_pattern(pattern, &mut None)?;
                if self.with_matching_locale(|| pattern.matches(&word)) {
                    return Ok(Some(index));
                }
            }
        }
        Ok(None)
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

    fn expand_pattern(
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

    fn parse_only(&self) -> bool {
        self.options.noexec && !self.options.interactive
    }

    fn foreground_suspended(&self) -> bool {
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        {
            self.foreground
                .as_ref()
                .is_some_and(|jobs| jobs.suspended_foreground)
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        {
            false
        }
    }

    fn interrupted(&self) -> bool {
        self.parse_only()
            || self.exited
            || self.returned
            || self.loop_control.is_some()
            || self.foreground_suspended()
    }

    fn next_iteration(&mut self) -> bool {
        if self.parse_only() || self.exited || self.returned || self.foreground_suspended() {
            return false;
        }
        match self.loop_control.take() {
            None | Some(LoopControl::Continue(1)) => true,
            Some(LoopControl::Break(1)) => false,
            Some(LoopControl::Break(levels)) => {
                self.loop_control = Some(LoopControl::Break(levels - 1));
                false
            }
            Some(LoopControl::Continue(levels)) => {
                self.loop_control = Some(LoopControl::Continue(levels - 1));
                false
            }
        }
    }

    pub fn run_pipeline(&mut self, pipeline: &[Command], input: &mut impl BufRead) {
        self.run_pipeline_with_descriptors(pipeline, input, &self.persistent_fds.clone());
    }

    pub fn run_pipeline_builtin(
        command: &Command,
        input: &mut impl BufRead,
        closed: u8,
        state: File,
    ) -> serde_json::Result<u8> {
        // Consume and close the private descriptor before evaluating any commands.
        let state: PipelineWorkerState = serde_json::from_reader(BufReader::new(state))?;
        let mut shell = Invocation::from_worker_context(&state.name, state.context);
        let descriptors = worker_descriptors(closed);
        shell.persistent_fds = descriptors.clone();
        shell.run_pipeline_with_descriptors(std::slice::from_ref(command), input, &descriptors);
        Ok(shell.finish(input, Ok(shell.status)))
    }

    fn run_pipeline_with_descriptors(
        &mut self,
        pipeline: &[Command],
        input: &mut dyn BufRead,
        original: &Descriptors,
    ) {
        let background = pipeline.last().is_some_and(|command| command.background);
        if background || pipeline.len() != 1 {
            self.status = match self.pipeline(pipeline, background, original) {
                Ok(status) => status,
                Err(error) => {
                    self.report(&original[2], &format!("pipeline: {error}"));
                    1
                }
            };
            return;
        }
        self.run_simple_command(&pipeline[0], input, original, false);
    }

    fn set_lineno(&mut self, line: usize) {
        if line != 0 && !self.lineno_disabled {
            self.variables
                .insert("LINENO".into(), line.to_string().into_bytes());
        }
    }

    fn run_simple_command(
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

    fn trace_command(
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
                let text = if name == "print" {
                    print(args).map(String::into_bytes)
                } else {
                    let operands = &argv[1..];
                    let operands = match operands {
                        [flag, rest @ ..] if flag == "--" => rest,
                        _ => operands,
                    };
                    printf(operands)
                };
                self.status = match text
                    .and_then(|text| descriptors[1].write_bytes(&text).map_err(|e| e.to_string()))
                {
                    Ok(()) => 0,
                    Err(error) => {
                        if name == "printf" {
                            self.report_utility(&descriptors[2], name, &error.to_string());
                        } else {
                            self.report(&descriptors[2], &format!("{name}: {error}"));
                        }
                        1
                    }
                };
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
        self.variables.remove(name);
        self.unset.insert(name.into());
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

    fn special_builtin_error(&mut self, direct: bool) {
        if direct && (!self.options.interactive || self.shell_worker) && !self.agent_command() {
            self.exited = true;
        }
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

    fn print_directory(&self, args: &[String], output: &Descriptor) -> Result<(), String> {
        let (physical, _, operands) = directory_options(args, false)?;
        if !operands.is_empty() {
            return Err("expected pwd [-L|-P]".into());
        }
        self.working_directory(physical)
            .and_then(|path| write_path(output, &path))
            .map_err(|error| error.to_string())
    }

    fn working_directory(&self, physical: bool) -> io::Result<std::path::PathBuf> {
        if physical {
            std::env::current_dir()
        } else {
            crate::directory::logical(self.variable_os("PWD").as_deref().map(std::path::Path::new))
        }
    }

    fn change_directory(
        &mut self,
        args: &[OsString],
        output: Option<&Descriptor>,
    ) -> Result<(), String> {
        use std::path::{Path, PathBuf};

        let (physical, require_pwd, operands) = directory_options(args, true)?;
        let print_previous = operands == ["-"];
        let destination = match operands {
            [] => self.variable_os("HOME").ok_or("HOME is not set")?,
            [_] if print_previous => self.variable_os("OLDPWD").ok_or("OLDPWD is not set")?,
            [path] => path.into(),
            _ => return Err("expected at most one directory".into()),
        };
        if destination.is_empty() {
            return Err("empty directory name".into());
        }
        self.ensure_writable("PWD")?;
        self.ensure_writable("OLDPWD")?;
        let previous = self
            .working_directory(false)
            .map_err(|error| error.to_string())?;
        let operand = Path::new(&destination);
        let mut path = PathBuf::from(operand);
        let mut print = print_previous;
        if !operand.is_absolute() && !operand.starts_with(".") && !operand.starts_with("..") {
            if let Some(cdpath) = self.variable_os("CDPATH") {
                for entry in cdpath.as_bytes().split(|&byte| byte == b':') {
                    let candidate = Path::new(OsStr::from_bytes(entry)).join(operand);
                    if candidate.is_dir() {
                        path = candidate;
                        print |= !entry.is_empty();
                        break;
                    }
                }
            }
        }
        let chdir_error = |error| format!("{}: {error}", path.display());
        let logical = if physical {
            None
        } else {
            Some(crate::directory::normalize(&previous.join(&path)).map_err(chdir_error)?)
        };
        std::env::set_current_dir(logical.as_deref().unwrap_or(&path)).map_err(chdir_error)?;
        self.hashed_paths.clear();
        self.assign_bytes("OLDPWD", previous.into_os_string().into_vec())?;
        self.exported.insert("OLDPWD".into());
        let current = match logical.map_or_else(std::env::current_dir, Ok) {
            Ok(path) => path,
            Err(error) if require_pwd && physical => return Err(error.to_string()),
            Err(_) => return Ok(()),
        };
        self.assign_bytes("PWD", current.as_os_str().as_bytes().to_vec())?;
        self.exported.insert("PWD".into());
        if let Some(output) = output.filter(|_| print) {
            write_path(output, &current).map_err(|error| error.to_string())?;
        }
        Ok(())
    }

    fn directory_stack_command(
        &mut self,
        name: &str,
        args: &[String],
        output: &Descriptor,
    ) -> Result<(), String> {
        let (stay, args) = match args {
            [flag, rest @ ..] if flag == "-n" && name != "dirs" => (true, rest),
            _ => (false, args),
        };
        let quoted_path = args.first().is_some_and(|arg| arg == "--");
        let args = if quoted_path { &args[1..] } else { args };
        let cwd = self
            .working_directory(false)
            .map_err(|error| error.to_string())?
            .into_os_string()
            .into_string()
            .map_err(|_| "directory is not UTF-8")?;
        let mut stack = vec![cwd.clone()];
        stack.extend(self.directory_stack.iter().cloned());
        let index = |arg: &str| -> Result<usize, String> {
            let number = arg
                .get(1..)
                .and_then(|n| n.parse::<usize>().ok())
                .filter(|&n| n < stack.len())
                .ok_or("invalid stack index")?;
            Ok(if arg.starts_with('-') {
                stack.len() - number - 1
            } else {
                number
            })
        };
        match (name, args) {
            ("dirs", []) => {}
            ("pushd", []) if stay => {}
            ("pushd", []) if stack.len() > 1 => stack.swap(0, 1),
            ("pushd", [arg]) if !quoted_path && arg.starts_with(['+', '-']) => {
                let index = index(arg)?;
                if !stay {
                    stack.rotate_left(index);
                }
            }
            ("pushd", [path]) if stay => {
                let absolute = std::path::Path::new(&cwd).join(path);
                stack.insert(1, absolute.to_string_lossy().into_owned());
            }
            ("pushd", [path]) => {
                self.change_directory(&["--".into(), path.into()], None)?;
                stack.insert(
                    0,
                    self.working_directory(false)
                        .map_err(|error| error.to_string())?
                        .to_string_lossy()
                        .into_owned(),
                );
            }
            ("popd", [] | [_]) if stack.len() > 1 => {
                let index = match args {
                    [arg] if arg.starts_with(['+', '-']) => index(arg)?,
                    [] => 0,
                    _ => return Err("expected a stack index".into()),
                };
                stack.remove(if stay && index == 0 { 1 } else { index });
            }
            ("pushd" | "popd", []) => return Err("directory stack is empty".into()),
            _ => return Err("unexpected directory stack arguments".into()),
        }
        if self
            .working_directory(false)
            .map_err(|error| error.to_string())?
            != std::path::Path::new(&stack[0])
        {
            self.change_directory(&["--".into(), stack[0].as_str().into()], None)?;
        }
        self.directory_stack = stack[1..].to_vec();
        output
            .write(&format!("{}\n", stack.join(" ")))
            .map_err(|error| error.to_string())
    }

    fn remembered_path(&self, name: &OsStr, standard_path: bool) -> Option<&OsStr> {
        if standard_path || self.agent_command() {
            return None;
        }
        self.hashed_paths
            .get(name.to_str()?)
            .map(|path| OsStr::from_bytes(path))
    }

    fn hash_commands(&mut self, args: &[String], output: &Descriptor) -> Result<(), String> {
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

    fn describe_commands(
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
                Some("-o" | "+o") => {
                    let enabled = flag == "-o";
                    if let Some((name, rest)) = rest.split_first() {
                        options.set_named(
                            name.to_str().ok_or("expected UTF-8 option name")?,
                            enabled,
                        )?;
                        remaining = rest;
                    } else {
                        for (name, active) in options.named() {
                            let line = if enabled {
                                format!("{name} {}\n", if active { "on" } else { "off" })
                            } else {
                                format!("set {}o {name}\n", if active { '-' } else { '+' })
                            };
                            output.write(&line).map_err(|error| error.to_string())?;
                        }
                        break;
                    }
                }
                Some("--") => {
                    self.args = rest.iter().map(|arg| arg.as_bytes().to_vec()).collect();
                    break;
                }
                Some(value) if value.len() > 1 && value.starts_with(['-', '+']) => {
                    let enabled = value.starts_with('-');
                    let mut group = value[1..].chars();
                    while let Some(letter) = group.next() {
                        if letter == 'o' {
                            let attached = group.as_str();
                            let option = if attached.is_empty() {
                                rest.first()
                                    .ok_or("expected an option name after o")?
                                    .to_str()
                                    .ok_or("expected UTF-8 option name")?
                            } else {
                                attached
                            };
                            options.set_named(option, enabled)?;
                            remaining = if attached.is_empty() {
                                &rest[1..]
                            } else {
                                rest
                            };
                            break;
                        }
                        options.set_short(letter, enabled)?;
                        remaining = rest;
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

    fn command_path(&self) -> OsString {
        self.variable_os("PATH")
            .unwrap_or_else(|| OsString::from(DEFAULT_PATH))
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

    fn pipeline(
        &mut self,
        commands: &[Command],
        background: bool,
        original: &Descriptors,
    ) -> io::Result<u8> {
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        if background {
            return Err(io::Error::other(
                "background jobs are not supported on this platform",
            ));
        }
        if background && self.agent_command() {
            return Err(io::Error::other("agent cannot start background jobs"));
        }
        let agent_env = self.agent_command().then(|| self.execution_environment());
        let mut stdin =
            if (background && !self.options.monitor.unwrap_or(false)) || agent_env.is_some() {
                Descriptor::File(Rc::new(File::open("/dev/null")?))
            } else {
                original[0].clone()
            };
        let mut stages = Vec::new();
        for (index, command) in commands.iter().enumerate() {
            let (stdout, next_stdin) = if index + 1 == commands.len() {
                (original[1].clone(), Descriptor::Closed)
            } else {
                let (read, write) = process::pipe()?;
                (
                    Descriptor::File(Rc::new(File::from(write))),
                    Descriptor::File(Rc::new(File::from(read))),
                )
            };
            let mut descriptors = original.clone();
            descriptors[0] = stdin;
            descriptors[1] = stdout;
            stdin = next_stdin;
            let Some((path, env)) = &agent_env else {
                let child = if let Some(compound) = &command.compound {
                    self.subshell_stage(std::slice::from_ref(compound.as_ref()), &descriptors)?
                } else {
                    self.worker_stage(WorkerTask::Stage(command.clone()), &descriptors)?
                };
                stages.push(child);
                continue;
            };
            // Assistant commands must pass the existing checks before launch;
            // never send an unchecked assistant command to a shell worker.
            if command.compound.is_some() {
                return Err(io::Error::other(
                    "compound commands must be submitted by the user",
                ));
            }
            if command.words.first().is_some_and(|word| word.assignment) {
                return Err(io::Error::other(
                    "command assignment prefixes must be submitted by the user",
                ));
            }
            let mut status = None;
            let argv = match self
                .expand_command_words(&command.words, &mut status)
                .and_then(|argv| text_operands(&argv))
            {
                Err(error) => {
                    self.report(&descriptors[2], &error);
                    vec!["exit".into(), "2".into()]
                }
                Ok(argv) => {
                    if let Err(error) =
                        self.redirect(&command.redirects, &mut descriptors, &mut status)
                    {
                        self.report(&descriptors[2], &error);
                        vec!["exit".into(), "1".into()]
                    } else if argv.is_empty() {
                        vec!["exit".into(), status.unwrap_or(0).to_string()]
                    } else {
                        argv
                    }
                }
            };
            if self.exited {
                return Ok(2);
            }
            if matches!(
                direct_name(&argv, self.functions.contains_key("command")),
                Some(
                    "eval"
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
            ) {
                return Err(io::Error::other(
                    "this builtin must be submitted by the user",
                ));
            }
            let name = argv[0].clone();
            if !is_special_builtin(&name) && self.functions.contains_key(&name) {
                return Err(io::Error::other(
                    "shell functions must be submitted by the user",
                ));
            }
            self.trace_command(&[], &argv, &descriptors[2]);
            let (exec, worker_state) = if is_builtin(&name) {
                let executable = std::env::current_exe()?;
                let mut context = self.worker_context();
                context.options.xtrace = false; // The parent already traced this argv.
                let state = worker_payload(&PipelineWorkerState {
                    name: self.name.into(),
                    context,
                })?;
                let state_fd = process::duplicate(state.as_raw_fd())?;
                let mut args = vec![
                    executable
                        .to_str()
                        .ok_or_else(|| io::Error::other("shell path must be UTF-8"))?
                        .to_owned(),
                    crate::PIPELINE_BUILTIN.into(),
                    // Some runtimes reopen closed standard descriptors at startup.
                    closed_stdio(&descriptors).to_string(),
                    state_fd.as_raw_fd().to_string(),
                ];
                args.extend(argv);
                (
                    process::Exec::new(&args, path, env.clone())?,
                    Some(state_fd),
                )
            } else {
                (process::Exec::new(&argv, path, env.clone())?, None)
            };
            let mut child = stage(exec, &name, &descriptors, self.messages())?;
            child.worker_state = worker_state;
            stages.push(child);
        }
        if let Some(label) = commands
            .last()
            .map(|command| &command.job_label)
            .filter(|label| !label.is_empty())
        {
            for stage in &mut stages {
                stage.label.clear();
            }
            if let Some(stage) = stages.first_mut() {
                stage.label.clone_from(label);
            }
        }
        self.start_stages(stages, background)
    }

    fn start_async(
        &mut self,
        statement: &Statement,
        label: &str,
        original: &Descriptors,
    ) -> io::Result<u8> {
        if self.agent_command() {
            return Err(io::Error::other("agent cannot start background jobs"));
        }
        let mut descriptors = original.clone();
        if !self.options.monitor.unwrap_or(false) {
            descriptors[0] = Descriptor::File(Rc::new(File::open("/dev/null")?));
        }
        let mut worker = self.subshell_stage(std::slice::from_ref(statement), &descriptors)?;
        worker.label = label.to_owned();
        self.start_stages(vec![worker], true)
    }

    fn start_stages(&mut self, stages: Vec<process::Stage>, background: bool) -> io::Result<u8> {
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        {
            let agent_command = self.agent_command();
            if background {
                return self
                    .foreground
                    .get_or_insert_with(crate::foreground::Foreground::noninteractive)
                    .run_background(
                        stages,
                        self.options.pipefail,
                        self.options.interactive && !self.shell_worker,
                        self.options.monitor.unwrap_or(false),
                    );
            }
            if self.options.monitor.unwrap_or(false) {
                if let Some(tty) = self.foreground.as_mut().filter(|tty| tty.has_terminal()) {
                    return tty.run_pipeline(
                        stages,
                        self.options.pipefail,
                        agent_command,
                        self.options.notify,
                    );
                }
            }
        }
        let (mut job, gate) = process::Pipeline::start(stages, false, self.options.pipefail)?;
        drop(gate);
        let outcome = if self.relay_job_stops {
            job.wait_relaying_stops()?
        } else {
            job.wait()?
        };
        match outcome {
            process::Outcome::Exited { code, .. } | process::Outcome::Stopped(code) => Ok(code),
        }
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    pub fn run_editor(&mut self, argv: &[String]) -> bool {
        self.external(argv, inherited_descriptors(), false, false) == 0
    }

    fn commit_exec_redirects(&mut self, redirects: &[Redirect], descriptors: &Descriptors) {
        for redirect in redirects {
            let fd = match redirect {
                Redirect::File { fd, .. }
                | Redirect::Here { fd, .. }
                | Redirect::HereString { fd, .. } => *fd,
            };
            self.fd_versions[fd] += 1;
            self.persistent_fds[fd] = descriptors[fd].clone();
        }
    }

    fn replace_shell(
        &self,
        argv: &[OsString],
        descriptors: &Descriptors,
        standard_path: bool,
    ) -> u8 {
        let (path, env) = self.execution_environment();
        let path = if standard_path {
            OsStr::new(DEFAULT_PATH)
        } else {
            &path
        };
        let name = argv[0].to_string_lossy();
        let error = match process::Exec::new(argv, path, env)
            .and_then(|exec| exec.prefer(self.remembered_path(&argv[0], standard_path)))
            .and_then(|exec| stage(exec, &name, descriptors, self.messages()))
        {
            Ok(mut stage) => process::replace(&mut stage),
            Err(error) => error,
        };
        if error.raw_os_error() == Some(libc::ENOENT) {
            self.report(
                &descriptors[2],
                &format!("exec: {}", self.messages().execution(&name, true)),
            );
            127
        } else {
            self.report(&descriptors[2], &format!("exec: {name}: {error}"));
            126
        }
    }

    fn external(
        &mut self,
        argv: &[impl AsRef<OsStr>],
        mut descriptors: Descriptors,
        pipeline_stage: bool,
        standard_path: bool,
    ) -> u8 {
        let (path, env) = self.execution_environment();
        let path = if standard_path {
            OsStr::new(DEFAULT_PATH)
        } else {
            &path
        };
        let name = argv[0].as_ref().to_string_lossy();
        let exec = match process::Exec::new(argv, path, env)
            .and_then(|exec| exec.prefer(self.remembered_path(argv[0].as_ref(), standard_path)))
        {
            Ok(exec) => exec,
            Err(error) => {
                self.report(&descriptors[2], &format!("{name}: {error}"));
                return 126;
            }
        };
        if self.agent_command() {
            match File::open("/dev/null") {
                Ok(file) => descriptors[0] = Descriptor::File(Rc::new(file)),
                Err(error) => {
                    self.report(&descriptors[2], &format!("{name}: {error}"));
                    return 1;
                }
            }
        }
        let mut child = match stage(exec, &name, &descriptors, self.messages()) {
            Ok(child) => child,
            Err(error) => {
                self.report(&descriptors[2], &format!("{name}: {error}"));
                return 1;
            }
        };
        if pipeline_stage {
            // The stage PID is already registered with the parent job. Keep it
            // when launching an external command instead of waiting on a child.
            let error = process::replace(&mut child);
            let missing = error.raw_os_error() == Some(libc::ENOENT);
            self.report(&descriptors[2], &self.messages().execution(&name, missing));
            return if missing { 127 } else { 126 };
        }
        child.label = argv
            .iter()
            .map(|arg| arg.as_ref().to_string_lossy())
            .collect::<Vec<_>>()
            .join(" ");
        self.start_stages(vec![child], false)
            .unwrap_or_else(|error| {
                self.report(&descriptors[2], &format!("{name}: {error}"));
                126
            })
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
            self.variables.remove("OPTARG");
            self.exported.remove("OPTARG");
            self.unset.insert("OPTARG".into());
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
        if name == "LINENO" {
            self.lineno_disabled = true;
        }
        if name == "PATH" {
            self.hashed_paths.clear();
        }
        if name == "OPTIND" {
            self.getopts_offset = 0;
        }
        self.variables.insert(name.into(), value);
        if self.options.allexport {
            self.exported.insert(name.into());
        }
        Ok(())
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

    pub fn parameter_text(&mut self, value: &str) -> Result<String, String> {
        let source = self
            .source_encoding
            .encode(value.as_bytes())
            .expect("UTF-8 parameter text");
        self.expand(&crate::syntax::parameter_text(&source)?, &mut None)
            .map(|fields| fields.join(" "))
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

    fn expand_words(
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

    fn expand_command_words(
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

    fn expand_argument(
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
                self.expand_argument_fields(&alternative, status, output)?;
            }
            return Ok(());
        }
        self.expand_argument_fields(word, status, output)
    }

    fn expand_argument_fields(
        &mut self,
        word: &Word,
        status: &mut Option<u8>,
        output: &mut Vec<OsString>,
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
                if self.options.noglob && !self.agent_command() {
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

    pub fn run_substitution() -> Result<u8, String> {
        Self::run_worker(process::Stdin, None)
    }

    pub fn run_subshell(state: File, closed: u8) -> Result<u8, String> {
        Self::run_worker(state, Some(closed))
    }

    fn run_worker(state: impl Read, closed: Option<u8>) -> Result<u8, String> {
        let saved: WorkerState = serde_json::from_reader(BufReader::new(state))
            .map_err(|_| "invalid shell worker state")?;
        let mut shell = Invocation::from_worker_context(&saved.name, saved.context);
        shell.diagnostic_marker = saved.diagnostic_marker;
        shell.arrays = saved.arrays;
        shell.aliases = saved.aliases;
        shell.functions = saved.functions;
        shell.substitution_depth = saved.depth;
        shell.status = saved.status;
        shell.inherited_background_pid = saved.last_background_pid;
        if let Some(closed) = closed {
            shell.relay_job_stops = shell.options.monitor.unwrap_or(false)
                && !matches!(saved.task, WorkerTask::Script(_));
            let descriptors = worker_descriptors(closed);
            shell.persistent_fds = descriptors.clone();
            let mut input = BufReader::with_capacity(1, process::Stdin);
            match saved.task {
                WorkerTask::List(body) => {
                    shell.run_with_descriptors(&body, &mut input, &descriptors)
                }
                WorkerTask::Stage(command) => {
                    shell.run_simple_command(&command, &mut input, &descriptors, true)
                }
                WorkerTask::Script(source) => {
                    let result = shell.run_source(&source, &mut input).map(|()| shell.status);
                    return Ok(shell.finish(&mut input, result));
                }
                _ => return Err("invalid subshell task".into()),
            }
            return Ok(shell.finish(&mut input, Ok(shell.status)));
        }
        process::null_stdin().map_err(|error| error.to_string())?;
        match saved.task {
            WorkerTask::Script(source) => {
                let result = shell
                    .run_source(&source, &mut io::empty())
                    .map(|()| shell.status);
                Ok(shell.finish(&mut io::empty(), result))
            }
            WorkerTask::Complete { function, words } => shell.complete_in_worker(&function, words),
            WorkerTask::List(_) | WorkerTask::Stage(_) => {
                Err("invalid command substitution task".into())
            }
        }
    }

    fn complete_in_worker(&mut self, function: &str, words: Vec<String>) -> Result<u8, String> {
        if !self.functions.contains_key(function) || words.len() < 2 {
            return Ok(1);
        }
        let index = words.len() - 1;
        let args = [
            words[0].clone(),
            words[index].clone(),
            words[index - 1].clone(),
        ];
        self.arrays
            .insert("COMP_WORDS".into(), words.into_iter().enumerate().collect());
        self.arrays.insert("COMPREPLY".into(), BTreeMap::new());
        self.variables
            .insert("COMP_CWORD".into(), index.to_string().into_bytes());
        self.arrays.remove("COMP_CWORD");
        let null = Descriptor::File(Rc::new(
            File::options()
                .write(true)
                .open("/dev/null")
                .map_err(|error| error.to_string())?,
        ));
        let mut descriptors = inherited_descriptors();
        descriptors[1] = null.clone();
        descriptors[2] = null;
        self.call_function(function, &args, &mut io::empty(), &descriptors);
        let candidates: Vec<_> = self
            .arrays
            .get("COMPREPLY")
            .into_iter()
            .flat_map(|array| array.values())
            .filter(|value| value.len() <= 4096)
            .take(512)
            .collect();
        serde_json::to_writer(io::stdout().lock(), &candidates)
            .map_err(|_| "could not write completion candidates")?;
        Ok(0)
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    pub fn programmed_completion(&self, words: Vec<String>) -> Option<Vec<String>> {
        let function = self.completions.get(words.first()?)?;
        let command = self
            .worker_command(WorkerTask::Complete {
                function: function.clone(),
                words,
            })
            .ok()?;
        // A registered callback is trusted shell code, but cannot see the keyboard,
        // change this shell's state, print to the terminal, or stall the editor indefinitely.
        Some(crate::completion::run_callback(command).unwrap_or_default())
    }

    fn worker_context(&self) -> WorkerContext {
        WorkerContext {
            source_encoding: self.source_encoding.clone(),
            arg0: self.arg0.clone(),
            hashed_paths: self.hashed_paths.clone(),
            shell_pid: self.shell_pid,
            options: self.options,
            trap_snapshot: self.traps.snapshot(),
            directory_stack: self.directory_stack.clone(),
            ignore_errexit: self.ignore_errexit,
            args: self.args.clone(),
            getopts_offset: self.getopts_offset,
            lineno_disabled: self.lineno_disabled,
            variables: self.variables.clone(),
            exported: self.exported.clone(),
            readonly: self.readonly.clone(),
            unset: self.unset.clone(),
        }
    }

    fn from_worker_context(name: &'a str, context: WorkerContext) -> Self {
        let mut shell = Self::new(name, &context.args);
        shell.source_encoding = context.source_encoding;
        shell.arg0 = context.arg0;
        shell.hashed_paths = context.hashed_paths;
        shell.shell_pid = context.shell_pid;
        shell.options = context.options;
        shell.inherit_traps(context.trap_snapshot);
        shell.directory_stack = context.directory_stack;
        shell.getopts_offset = context.getopts_offset;
        shell.lineno_disabled = context.lineno_disabled;
        shell.ignore_errexit = context.ignore_errexit;
        shell.shell_worker = true;
        shell.variables = context.variables;
        shell.exported = context.exported;
        shell.readonly = context.readonly;
        shell.unset = context.unset;
        shell
    }

    fn worker_state(&self, task: WorkerTask) -> WorkerState {
        WorkerState {
            name: self.name.into(),
            context: self.worker_context(),
            diagnostic_marker: self.diagnostic_marker.clone(),
            task,
            arrays: self.arrays.clone(),
            aliases: self.aliases.clone(),
            functions: self.functions.clone(),
            depth: self.substitution_depth + 1,
            status: self.status,
            last_background_pid: self.last_background_pid(),
        }
    }

    fn worker_command(&self, task: WorkerTask) -> io::Result<std::process::Command> {
        let saved = self.worker_state(task);
        let mut command = std::process::Command::new(std::env::current_exe()?);
        command
            .arg(crate::SUBSTITUTION)
            .stdin(worker_payload(&saved)?);
        Ok(command)
    }

    fn subshell_stage(
        &self,
        body: &[Statement],
        descriptors: &Descriptors,
    ) -> io::Result<process::Stage> {
        self.worker_stage(WorkerTask::List(body.to_vec()), descriptors)
    }

    fn worker_stage(
        &self,
        task: WorkerTask,
        descriptors: &Descriptors,
    ) -> io::Result<process::Stage> {
        if self.substitution_depth >= 32 {
            return Err(io::Error::other("subshells nested too deeply"));
        }
        let state = worker_payload(&self.worker_state(task))?;
        let state_fd = process::duplicate(state.as_raw_fd())?;
        let executable = std::env::current_exe()?;
        let args = [
            executable
                .to_str()
                .ok_or_else(|| io::Error::other("shell path must be UTF-8"))?
                .into(),
            crate::SUBSHELL.into(),
            closed_stdio(descriptors).to_string(),
            state_fd.as_raw_fd().to_string(),
        ];
        let (path, env) = self.execution_environment();
        let exec = process::Exec::new(&args, &path, env)?;
        let mut child = stage(exec, "subshell", descriptors, self.messages())?;
        child.worker_state = Some(state_fd);
        Ok(child)
    }

    fn substitution_command(&self, source: &str) -> io::Result<std::process::Command> {
        use std::os::unix::process::CommandExt;

        let descriptors = self.expansion_fds.as_ref().map_or_else(
            || self.persistent_fds.clone(),
            |(base, versions)| self.updated_descriptors(base, *versions),
        );
        let state = worker_payload(&self.worker_state(WorkerTask::Script(source.into())))?;
        let state_fd = process::duplicate(state.as_raw_fd())?;
        let closed = closed_stdio(&descriptors) & !(1 << 1);
        let mut command = std::process::Command::new(std::env::current_exe()?);
        command.args([
            crate::SUBSHELL,
            &closed.to_string(),
            &state_fd.as_raw_fd().to_string(),
        ]);
        let mut mappings = Vec::new();
        for (fd, stream) in descriptors.iter().enumerate() {
            if fd == 1 {
                continue;
            } // stdout is the capture pipe
            match stream {
                Descriptor::Closed => mappings.push((fd as libc::c_int, None)),
                Descriptor::Inherited(source) if *source == fd as libc::c_int => {}
                _ => mappings.push((fd as libc::c_int, Some(stream.duplicate()?))),
            }
        }
        // Only the worker receives the private state descriptor. All mapping
        // sources stay CLOEXEC, and the worker closes state before evaluation.
        unsafe {
            command.pre_exec(move || {
                for (fd, source) in &mappings {
                    if let Some(source) = source {
                        if libc::dup2(source.as_raw_fd(), *fd) < 0 {
                            return Err(io::Error::last_os_error());
                        }
                    } else {
                        libc::close(*fd);
                    }
                }
                if libc::fcntl(state_fd.as_raw_fd(), libc::F_SETFD, 0) < 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
        Ok(command)
    }

    fn substitute(&self, source: &str) -> Result<(Vec<u8>, u8), String> {
        const MAX_OUTPUT: u64 = 16 * 1024 * 1024;
        if self.agent_command() {
            return Err("command substitutions must be submitted by the user".into());
        }
        if self.substitution_depth >= 16 {
            return Err("command substitutions nested too deeply".into());
        }
        let capture = || -> io::Result<_> {
            let mut command = self.substitution_command(source)?;
            command.stdout(Stdio::piped());
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            if let Some(tty) = self.foreground.as_ref().filter(|tty| tty.has_terminal()) {
                return tty.capture(command, MAX_OUTPUT);
            }
            let mut child = command.spawn()?;
            let mut bytes = Vec::new();
            let read = child
                .stdout
                .take()
                .unwrap()
                .take(MAX_OUTPUT + 1)
                .read_to_end(&mut bytes);
            if read.is_err() || bytes.len() as u64 > MAX_OUTPUT {
                let _ = child.kill();
            }
            let status = child.wait().map(process::status_code)?;
            read?;
            Ok((bytes, status))
        };
        let (mut bytes, status) =
            capture().map_err(|error| format!("command substitution: {error}"))?;
        if bytes.len() as u64 > MAX_OUTPUT {
            return Err("command substitution exceeds 16 MiB".into());
        }
        if bytes.contains(&0) {
            return Err("command substitution contains a NUL byte".into());
        }
        while bytes.last() == Some(&b'\n') {
            bytes.pop();
        }
        Ok((bytes, status))
    }

    fn expand(&mut self, word: &Word, status: &mut Option<u8>) -> Result<Vec<String>, String> {
        self.expand_parts(word, status, false, false)?
            .into_iter()
            .map(field_text)
            .collect()
    }

    fn expand_bytes(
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

    fn expand_assignment(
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

    fn evaluate_arithmetic(
        &mut self,
        expression: &Word,
        status: &mut Option<u8>,
    ) -> Result<i64, String> {
        let expression = self.expand(expression, status)?.join(" ");
        self.evaluate_arithmetic_text(&expression)
    }

    fn evaluate_arithmetic_text(&mut self, expression: &str) -> Result<i64, String> {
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

    fn parameter_error(&mut self, message: String) -> String {
        if (!self.options.interactive || self.shell_worker) && !self.agent_command() {
            self.exited = true;
        }
        message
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

    fn expand_parts(
        &mut self,
        word: &Word,
        status: &mut Option<u8>,
        field_splitting: bool,
        assignment: bool,
    ) -> Result<Vec<Field>, String> {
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

    fn redirect(
        &mut self,
        redirects: &[Redirect],
        descriptors: &mut Descriptors,
        status: &mut Option<u8>,
    ) -> Result<(), String> {
        let previous = self
            .expansion_fds
            .replace((descriptors.clone(), self.fd_versions));
        let result = self.apply_redirects(redirects, descriptors, status);
        self.expansion_fds = previous;
        result
    }

    fn apply_redirects(
        &mut self,
        redirects: &[Redirect],
        descriptors: &mut Descriptors,
        status: &mut Option<u8>,
    ) -> Result<(), String> {
        for redirect in redirects {
            self.expansion_fds = Some((descriptors.clone(), self.fd_versions));
            let (fd, target, kind) = match redirect {
                Redirect::File { fd, target, kind } => (*fd, target, *kind),
                Redirect::Here { fd, document } => {
                    if self.agent_command() {
                        return Err("here-documents must be submitted by the user".into());
                    }
                    let text = document.text.borrow();
                    let expanded;
                    let text = if document.expand {
                        expanded = self
                            .expand_bytes(
                                &syntax::here_word(
                                    &text,
                                    self.source_encoding.clone(),
                                    self.character_locale().as_ref(),
                                )?,
                                status,
                            )?
                            .join(&b' ');
                        expanded.as_slice()
                    } else {
                        expanded = self.source_encoding.decode(&text).into_owned();
                        expanded.as_slice()
                    };
                    descriptors[*fd] = here_input(text, false)?;
                    continue;
                }
                Redirect::HereString { fd, word } => {
                    if self.agent_command() {
                        return Err("here-strings must be submitted by the user".into());
                    }
                    let text = self.expand_bytes(word, status)?.join(&b' ');
                    descriptors[*fd] = here_input(&text, true)?;
                    continue;
                }
            };
            if self.agent_command()
                && (!matches!(fd, 1 | 2)
                    || matches!(
                        kind,
                        RedirectKind::Read | RedirectKind::ReadWrite | RedirectKind::DuplicateInput
                    ))
            {
                return Err(
                    "this file descriptor redirection must be submitted by the user".into(),
                );
            }
            let targets = self.expand_bytes(target, status)?;
            let [target] = targets.as_slice() else {
                return Err("ambiguous redirection".into());
            };
            let target = OsStr::from_bytes(target);
            let label = target.to_string_lossy();
            descriptors[fd] = match kind {
                RedirectKind::DuplicateInput | RedirectKind::DuplicateOutput => {
                    if self.agent_command() && !matches!(target.as_bytes(), b"1" | b"2") {
                        return Err(
                            "this file descriptor redirection must be submitted by the user".into(),
                        );
                    }
                    if target == "-" {
                        Descriptor::Closed
                    } else {
                        let from = target
                            .to_str()
                            .and_then(syntax::descriptor_number)
                            .ok_or_else(|| {
                                format!("{label}: expected descriptor 0 through 9 or -")
                            })?;
                        let source = &descriptors[from];
                        if !source.is_open() {
                            return Err(format!("{from}: bad file descriptor"));
                        }
                        source.clone()
                    }
                }
                _ => {
                    let file = match kind {
                        RedirectKind::Read => File::open(target),
                        RedirectKind::ReadWrite => OpenOptions::new()
                            .read(true)
                            .write(true)
                            .create(true)
                            .truncate(false)
                            .open(target),
                        RedirectKind::Append => {
                            OpenOptions::new().append(true).create(true).open(target)
                        }
                        RedirectKind::Write if self.options.noclobber => open_noclobber(target),
                        _ => File::create(target),
                    }
                    .map_err(|error| format!("{label}: {}", self.messages().io(&error)))?;
                    Descriptor::File(Rc::new(file))
                }
            };
        }
        Ok(())
    }
}

// Send private shell variables via an anonymous fd, not argv or the environment.
fn worker_payload(state: &impl serde::Serialize) -> io::Result<File> {
    let mut payload = tempfile::tempfile()?;
    {
        let mut writer = BufWriter::new(&mut payload);
        serde_json::to_writer(&mut writer, state)?;
        writer.flush()?;
    }
    payload.rewind()?;
    Ok(payload)
}

fn directory_options<T: AsRef<OsStr>>(
    mut args: &[T],
    cd: bool,
) -> Result<(bool, bool, &[T]), String> {
    let mut physical = false;
    let mut require_pwd = false;
    while let [first, tail @ ..] = args {
        let first = first.as_ref();
        if first == "--" {
            return Ok((physical, require_pwd, tail));
        }
        if first == "-" || !first.as_bytes().starts_with(b"-") {
            break;
        }
        for flag in first.to_str().ok_or("expected UTF-8 directory options")?[1..].chars() {
            match flag {
                'L' => physical = false,
                'P' => physical = true,
                'e' if cd => require_pwd = true,
                _ => return Err(format!("unsupported option: -{flag}")),
            }
        }
        args = tail;
    }
    Ok((physical, require_pwd, args))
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

pub(crate) const BUILTINS: &[&str] = &[
    "exit",
    "exec",
    "cd",
    "pwd",
    "pushd",
    "popd",
    "dirs",
    "export",
    "readonly",
    "unset",
    "read",
    "print",
    "printf",
    "fg",
    "alias",
    "unalias",
    "jobs",
    "bg",
    "wait",
    "command",
    ":",
    "true",
    "false",
    "eval",
    "break",
    "continue",
    ".",
    "source",
    "local",
    "set",
    "shift",
    "getopts",
    "umask",
    "times",
    "trap",
    "kill",
    "return",
    "complete",
    "compgen",
    "hash",
    "type",
    "ulimit",
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    "fc",
];

pub(crate) fn is_builtin(name: &str) -> bool {
    BUILTINS.contains(&name)
}

fn is_special_builtin(name: &str) -> bool {
    matches!(
        name,
        ":" | "."
            | "break"
            | "continue"
            | "eval"
            | "exec"
            | "exit"
            | "export"
            | "readonly"
            | "return"
            | "set"
            | "shift"
            | "times"
            | "trap"
            | "unset"
    )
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

fn assignment_parts(field: &[u8]) -> Result<(&str, &[u8]), String> {
    let boundary = field
        .iter()
        .position(|&byte| byte == b'=')
        .ok_or("expected an assignment")?;
    let name = std::str::from_utf8(&field[..boundary]).map_err(|_| "invalid assignment name")?;
    Ok((name, &field[boundary + 1..]))
}

fn text_operands(args: &[OsString]) -> Result<Vec<String>, String> {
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

fn direct_name<T: AsRef<OsStr>>(mut argv: &[T], command_shadowed: bool) -> Option<&str> {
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

fn print(args: &[String]) -> Result<String, String> {
    let mut args = args.iter().peekable();
    let (mut newline, mut raw) = (true, false);
    while let Some(option) = args.next_if(|arg| arg.starts_with('-') && arg.len() > 1) {
        if option == "--" {
            break;
        }
        for flag in option[1..].chars() {
            match flag {
                'n' => newline = false,
                'r' => raw = true,
                _ => return Err(format!("unsupported option: -{flag}")),
            }
        }
    }
    let mut output = String::new();
    for (index, arg) in args.enumerate() {
        if index != 0 {
            output.push(' ');
        }
        if raw {
            output.push_str(arg);
            continue;
        }
        let mut chars = arg.chars();
        while let Some(ch) = chars.next() {
            if ch != '\\' {
                output.push(ch);
                continue;
            }
            let escaped = match chars.next() {
                Some('a') => '\x07',
                Some('b') => '\x08',
                Some('c') => return Ok(output),
                Some('e') => '\x1b',
                Some('f') => '\x0c',
                Some('n') => '\n',
                Some('r') => '\r',
                Some('t') => '\t',
                Some('v') => '\x0b',
                Some('\\') => '\\',
                Some(other) => {
                    output.push('\\');
                    other
                }
                None => '\\',
            };
            output.push(escaped);
        }
    }
    if newline {
        output.push('\n');
    }
    Ok(output)
}

fn printf(args: &[OsString]) -> Result<Vec<u8>, String> {
    let Some((format, args)) = args.split_first() else {
        return Err("expected a format".into());
    };
    let format = format.to_str().ok_or("expected a UTF-8 format")?;
    let mut output = Vec::new();
    let mut args = args.iter();
    loop {
        let mut format = format.bytes();
        let mut consumes_arguments = false;
        while let Some(ch) = format.next() {
            match ch {
                b'%' => match format.next() {
                    Some(b'%') => output.push(b'%'),
                    Some(b's') => {
                        consumes_arguments = true;
                        if let Some(arg) = args.next() {
                            output.extend_from_slice(arg.as_bytes());
                        }
                    }
                    _ => return Err("only %s and %% are supported".into()),
                },
                b'\\' => match format.next() {
                    Some(b'n') => output.push(b'\n'),
                    Some(b'r') => output.push(b'\r'),
                    Some(b't') => output.push(b'\t'),
                    Some(b'\\') => output.push(b'\\'),
                    _ => return Err("unsupported format escape".into()),
                },
                ch => output.push(ch),
            }
        }
        if args.len() == 0 || !consumes_arguments {
            return Ok(output);
        }
    }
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
                let Some(Statement::Pipeline(pipeline)) = commands.pop() else {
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
            .stdin(Stdio::null())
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
