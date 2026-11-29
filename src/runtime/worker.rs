use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::File;
use std::io::{self, BufRead, BufReader, BufWriter, Read, Seek, Write};
use std::os::fd::AsRawFd;
use std::process::Stdio;
use std::rc::Rc;

use super::Invocation;
use super::descriptors::{
    Descriptor, Descriptors, closed_stdio, inherited_descriptors, stage, worker_descriptors,
};
use crate::{
    options::ShellOptions,
    process,
    syntax::{Command, Script, Statement},
};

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

    pub(super) fn pipeline_builtin_payload(&self) -> io::Result<File> {
        let mut context = self.worker_context();
        context.options.xtrace = false; // The parent already traced this argv.
        worker_payload(&PipelineWorkerState {
            name: self.name.into(),
            context,
        })
    }

    pub(super) fn command_worker_stage(
        &self,
        command: &Command,
        descriptors: &Descriptors,
    ) -> io::Result<process::Stage> {
        self.worker_stage(WorkerTask::Stage(command.clone()), descriptors)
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

    pub(super) fn subshell_stage(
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

    pub(super) fn substitute(&self, source: &str) -> Result<(Vec<u8>, u8), String> {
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
