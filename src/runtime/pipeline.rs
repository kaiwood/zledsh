use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{self, BufRead};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::rc::Rc;

use super::descriptors::{Descriptor, Descriptors, closed_stdio, inherited_descriptors, stage};
use super::{DEFAULT_PATH, Invocation, direct_name, is_builtin, is_special_builtin, text_operands};
use crate::{
    process,
    syntax::{Command, Statement},
};

impl<'a> Invocation<'a> {
    pub fn run_pipeline(&mut self, pipeline: &[Command], input: &mut impl BufRead) {
        self.run_pipeline_with_descriptors(pipeline, input, &self.descriptors.persistent().clone());
    }

    pub(super) fn run_pipeline_with_descriptors(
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
                    self.command_worker_stage(command, &descriptors)?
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
                let state = self.pipeline_builtin_payload()?;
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

    pub(super) fn start_async(
        &mut self,
        statement: &Statement,
        label: &[u8],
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

    pub(super) fn start_stages(
        &mut self,
        stages: Vec<process::Stage>,
        background: bool,
    ) -> io::Result<u8> {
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

    pub(super) fn replace_shell(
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

    pub(super) fn external(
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
            .map(|arg| arg.as_ref().as_bytes())
            .collect::<Vec<_>>()
            .join(b" ".as_slice());
        self.start_stages(vec![child], false)
            .unwrap_or_else(|error| {
                self.report(&descriptors[2], &format!("{name}: {error}"));
                126
            })
    }
}
