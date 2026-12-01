use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{self, BufRead};
use std::os::unix::ffi::OsStrExt;
use std::rc::Rc;
use std::time::Instant;

use super::descriptors::{Descriptor, Descriptors, inherited_descriptors, stage};
use super::{DEFAULT_PATH, Invocation};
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

    pub(super) fn run_timed(
        &mut self,
        command: &Statement,
        input: &mut dyn BufRead,
        descriptors: &Descriptors,
    ) {
        let before = cpu_time();
        let start = Instant::now();
        self.run_with_descriptors(std::slice::from_ref(command), input, descriptors);
        let elapsed = start.elapsed().as_secs_f64();
        match before.and_then(|before| Ok((before, cpu_time()?))) {
            Ok(((user_before, sys_before), (user_after, sys_after))) => {
                // A failed timing write must not replace the pipeline's status.
                let _ = descriptors[2].write(&format!(
                    "real {elapsed:.6}\nuser {:.6}\nsys {:.6}\n",
                    user_after - user_before,
                    sys_after - sys_before,
                ));
            }
            Err(error) => self.report_utility(&descriptors[2], "time", &error.to_string()),
        }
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
        let mut stdin = if background && !self.options.monitor.unwrap_or(false) {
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
            let child = if let Some(compound) = &command.compound {
                self.subshell_stage(std::slice::from_ref(compound.as_ref()), &descriptors)?
            } else {
                self.command_worker_stage(command, &descriptors)?
            };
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
                        false,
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

    fn prepare_exec(
        &self,
        argv: &[impl AsRef<OsStr>],
        standard_path: bool,
    ) -> io::Result<process::Exec> {
        let (path, env) = self.execution_environment();
        let path = if standard_path {
            OsStr::new(DEFAULT_PATH)
        } else {
            &path
        };
        process::Exec::new(argv, path, env)?
            .prefer(self.remembered_path(argv[0].as_ref(), standard_path))
    }

    pub(super) fn replace_shell(
        &self,
        argv: &[OsString],
        descriptors: &Descriptors,
        standard_path: bool,
    ) -> u8 {
        let name = argv[0].to_string_lossy();
        let error = match self
            .prepare_exec(argv, standard_path)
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
        descriptors: Descriptors,
        pipeline_stage: bool,
        standard_path: bool,
    ) -> u8 {
        let name = argv[0].as_ref().to_string_lossy();
        let exec = match self.prepare_exec(argv, standard_path) {
            Ok(exec) => exec,
            Err(error) => {
                self.report(&descriptors[2], &format!("{name}: {error}"));
                return 126;
            }
        };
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

fn cpu_time() -> io::Result<(f64, f64)> {
    let mut user = 0.0;
    let mut sys = 0.0;
    let seconds = |value: libc::timeval| value.tv_sec as f64 + value.tv_usec as f64 / 1_000_000.0;
    // Single builtins run in this shell; external commands and pipeline stages
    // contribute through the resource usage of waited-for children.
    for who in [libc::RUSAGE_SELF, libc::RUSAGE_CHILDREN] {
        let mut usage = std::mem::MaybeUninit::uninit();
        // SAFETY: getrusage initializes the writable buffer on success.
        if unsafe { libc::getrusage(who, usage.as_mut_ptr()) } != 0 {
            return Err(io::Error::last_os_error());
        }
        let usage = unsafe { usage.assume_init() };
        user += seconds(usage.ru_utime);
        sys += seconds(usage.ru_stime);
    }
    Ok((user, sys))
}
