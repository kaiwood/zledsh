use std::ffi::{OsStr, OsString};
use std::io;
use std::os::unix::ffi::OsStrExt;

use crate::process::{Outcome, Pipeline, Stage};

use crate::terminal_modes::{TTY, attributes, give_terminal, set_attributes};

pub(crate) struct Foreground {
    shell_group: Option<libc::pid_t>,
    jobs: Vec<Job>,
    next: usize,
    activity: usize,
    retained_statuses: usize,
    pub last_background: Option<libc::pid_t>,
    warned_stopped_exit: bool,
    pub suspended_foreground: bool,
}

impl Foreground {
    pub fn new() -> io::Result<Self> {
        let pid = unsafe { libc::getpid() };
        let mut shell_group = unsafe { libc::getpgrp() };
        if unsafe { libc::getsid(0) } != pid {
            while cvt(unsafe { libc::tcgetpgrp(TTY) })? != shell_group {
                // A foreground handoff can race with this check; repeat the
                // check after the invoking shell continues us.
                let old = unsafe { libc::signal(libc::SIGTTIN, libc::SIG_DFL) };
                if old == libc::SIG_ERR {
                    return Err(io::Error::last_os_error());
                }
                let result = cvt(unsafe { libc::raise(libc::SIGTTIN) });
                unsafe { libc::signal(libc::SIGTTIN, old) };
                result?;
                shell_group = unsafe { libc::getpgrp() };
            }
            if shell_group != pid {
                cvt(unsafe { libc::setpgid(0, 0) })?;
                shell_group = pid;
            }
        }
        give_terminal(shell_group)?;
        Ok(Self {
            shell_group: Some(shell_group),
            ..Self::noninteractive()
        })
    }

    pub fn noninteractive() -> Self {
        Self {
            shell_group: None,
            jobs: Vec::new(),
            next: 1,
            activity: 0,
            retained_statuses: usize::try_from(unsafe { libc::sysconf(libc::_SC_CHILD_MAX) })
                .ok()
                .filter(|&limit| limit > 0)
                .unwrap_or(128),
            last_background: None,
            warned_stopped_exit: false,
            suspended_foreground: false,
        }
    }

    pub fn has_terminal(&self) -> bool {
        self.shell_group.is_some()
    }

    pub fn has_live_jobs(&self) -> bool {
        self.jobs.iter().any(|job| job.done.is_none())
    }

    fn poll_jobs(&mut self) -> io::Result<()> {
        for job in &mut self.jobs {
            if job.done.is_none() {
                let outcome = if job.monitored {
                    job.pipeline.poll_foreground()?
                } else {
                    job.pipeline.poll()?
                };
                match outcome {
                    Some(Outcome::Exited { code, signal }) => {
                        job.done = Some((code, signal));
                        job.stopped = false;
                    }
                    Some(Outcome::Stopped(code)) if !job.stopped => {
                        self.activity += 1;
                        job.activity = self.activity;
                        job.stop_signal = i32::from(code - 128);
                        job.stopped = true;
                        job.stop_notice = true;
                    }
                    Some(Outcome::Stopped(_)) => {}
                    None => {
                        job.stopped = false;
                        job.stop_notice = false;
                    }
                }
            }
        }
        Ok(())
    }

    pub fn refresh(&mut self) -> io::Result<()> {
        self.poll_jobs()?;
        // Preserve a bounded set of completed statuses for a later wait.
        while self.jobs.iter().filter(|job| job.done.is_some()).count() > self.retained_statuses {
            let first_done = self.jobs.iter().position(|job| job.done.is_some()).unwrap();
            self.jobs.remove(first_done);
        }
        Ok(())
    }

    pub fn run_background(
        &mut self,
        stages: Vec<Stage>,
        pipefail: bool,
        interactive: bool,
        monitor: bool,
    ) -> io::Result<u8> {
        self.refresh()?;
        let label = job_label(&stages);
        let (pipeline, gate) = Pipeline::start_background(stages, pipefail, monitor)?;
        let pid = pipeline.last_pid();
        let id = self.add(pipeline, None, label);
        let job = self.jobs.last_mut().unwrap();
        job.asynchronous = true;
        job.monitored = monitor;
        self.last_background = Some(pid);
        if interactive {
            eprintln!("[{id}] {pid}");
        }
        drop(gate);
        Ok(0)
    }

    fn add(&mut self, pipeline: Pipeline, modes: Option<libc::termios>, label: Vec<u8>) -> usize {
        let id = self.next;
        self.next += 1;
        self.activity += 1;
        self.jobs.push(Job {
            id,
            activity: self.activity,
            stop_signal: libc::SIGTSTP,
            pipeline,
            stopped: modes.is_some(),
            done: None,
            notified: false,
            stop_notice: false,
            label,
            asynchronous: false,
            monitored: modes.is_some(),
            modes,
        });
        id
    }

    pub fn notify(&mut self, interactive: bool) -> io::Result<()> {
        self.refresh()?;
        if interactive {
            self.report_completions();
        }
        Ok(())
    }

    fn report_completions(&mut self) {
        let (current, previous) = self.current_jobs();
        for (index, job) in self.jobs.iter_mut().enumerate() {
            let marker = job_marker(index, current, previous);
            if job.done.is_some() && !job.notified {
                eprintln!("{}", job.status_line(marker, false));
                job.notified = true;
            } else if job.stopped && std::mem::take(&mut job.stop_notice) {
                eprintln!("{}", job.status_line(marker, false));
            }
        }
    }

    fn notify_during_wait(&mut self, enabled: bool) -> io::Result<()> {
        if enabled {
            // A wait holds indices into this list. Poll without evicting entries.
            self.poll_jobs()?;
            self.report_completions();
        }
        Ok(())
    }

    pub fn warn_before_exit(&mut self) -> io::Result<bool> {
        self.refresh()?;
        let stopped = self.jobs.iter().any(|job| job.stopped);
        Ok(stopped && !std::mem::replace(&mut self.warned_stopped_exit, stopped))
    }

    pub fn reset_exit_warning(&mut self) {
        self.warned_stopped_exit = false;
    }

    pub fn detach_background(&mut self) {
        self.jobs.retain_mut(|job| {
            if job.asynchronous && !job.stopped {
                job.pipeline.detach();
                false
            } else {
                true
            }
        });
    }

    pub fn listing(&mut self, args: &[OsString]) -> io::Result<String> {
        use std::fmt::Write;

        let (pids_only, long, selectors) = match args {
            [option, rest @ ..] if option == "-p" => (true, false, rest),
            [option, rest @ ..] if option == "-l" => (false, true, rest),
            _ => (false, false, args),
        };
        let selectors = match selectors {
            [option, rest @ ..] if option == "--" => rest,
            _ => selectors,
        };
        self.refresh()?;
        let mut indices = if selectors.is_empty() {
            (0..self.jobs.len())
                .filter(|&index| !self.jobs[index].notified)
                .collect()
        } else {
            selectors
                .iter()
                .map(|selector| self.select(Some(selector.as_bytes()), true))
                .collect::<io::Result<Vec<_>>>()?
        };
        let mut output = String::new();
        let (current, previous) = self.current_jobs();
        for &index in &indices {
            let job = &self.jobs[index];
            if pids_only {
                writeln!(output, "{}", job.listing_pid()).unwrap();
                continue;
            }
            writeln!(
                output,
                "{}",
                job.status_line(job_marker(index, current, previous), long)
            )
            .unwrap();
        }
        if pids_only {
            return Ok(output);
        }
        indices.sort_unstable();
        indices.dedup();
        for index in indices.into_iter().rev() {
            if self.jobs[index].done.is_some() {
                self.jobs.remove(index);
            }
        }
        Ok(output)
    }

    fn current_jobs(&self) -> (Option<usize>, Option<usize>) {
        let newest = |excluded| {
            self.jobs
                .iter()
                .enumerate()
                .filter(|(index, job)| Some(*index) != excluded && job.done.is_none())
                .max_by_key(|(_, job)| (job.stopped, job.activity))
                .map(|(index, _)| index)
        };
        let current = newest(None);
        (current, newest(current))
    }

    fn select(&self, selector: Option<&[u8]>, include_done: bool) -> io::Result<usize> {
        let eligible = |job: &Job| include_done || job.done.is_none();
        let index = match selector {
            None | Some(b"%" | b"%+" | b"%%" | b"%-") => {
                let (current, previous) = self.current_jobs();
                if selector == Some(b"%-") {
                    previous
                } else {
                    current
                }
            }
            Some(value)
                if value
                    .strip_prefix(b"%")
                    .is_some_and(|text| !text.iter().all(u8::is_ascii_digit)) =>
            {
                let text = &value[1..];
                let mut matches = self.jobs.iter().enumerate().filter(|(_, job)| {
                    eligible(job)
                        && if let Some(needle) = text.strip_prefix(b"?") {
                            !needle.is_empty()
                                && job
                                    .label
                                    .windows(needle.len())
                                    .any(|window| window == needle)
                        } else {
                            job.label.starts_with(text)
                        }
                });
                let first = matches.next().map(|(index, _)| index);
                if matches.next().is_some() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "ambiguous job ID",
                    ));
                }
                first
            }
            Some(value) => self.jobs.iter().rposition(|job| {
                eligible(job)
                    && if let Some(number) = value.strip_prefix(b"%") {
                        std::str::from_utf8(number)
                            .ok()
                            .and_then(|n| n.parse().ok())
                            == Some(job.id)
                    } else {
                        std::str::from_utf8(value).ok().and_then(|n| n.parse().ok())
                            == Some(job.pipeline.last_pid())
                    }
            }),
        };
        index.ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no matching job"))
    }

    pub fn signal_target(&mut self, selector: &str) -> io::Result<libc::pid_t> {
        self.refresh()?;
        let index = self.select(Some(selector.as_bytes()), false)?;
        let job = &self.jobs[index];
        // Non-job-control jobs can have a private group for bookkeeping,
        // but their job IDs denote a process, not the group.
        Ok(match (job.monitored, job.pipeline.group) {
            (true, Some(group)) => -group,
            _ => job.pipeline.last_pid(),
        })
    }

    pub fn background(&mut self, selector: Option<&OsStr>) -> io::Result<Option<String>> {
        self.refresh()?;
        let index = match selector {
            Some(selector) => self.select(Some(selector.as_bytes()), false)?,
            None => self
                .jobs
                .iter()
                .enumerate()
                .filter(|(_, job)| job.stopped && job.done.is_none())
                .max_by_key(|(_, job)| job.activity)
                .map(|(index, _)| index)
                .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no suspended job"))?,
        };
        let job = &mut self.jobs[index];
        if !job.stopped {
            return Ok(None);
        }
        job.resume()?;
        self.activity += 1;
        job.activity = self.activity;
        self.last_background = Some(job.pipeline.last_pid());
        Ok(Some(format!("[{}] {}\n", job.id, job.display_label())))
    }

    pub fn wait_background(
        &mut self,
        selectors: &[impl AsRef<OsStr>],
        notify: bool,
    ) -> io::Result<u8> {
        self.refresh()?;
        if let Some((_, selectors)) = selectors
            .split_first()
            .filter(|(flag, _)| flag.as_ref() == "-n")
        {
            let selectors = match selectors {
                [flag, rest @ ..] if flag.as_ref() == "--" => rest,
                _ => selectors,
            };
            let candidates = if selectors.is_empty() {
                (0..self.jobs.len()).collect::<Vec<_>>()
            } else {
                selectors
                    .iter()
                    .filter_map(|selector| {
                        self.select(Some(selector.as_ref().as_bytes()), true).ok()
                    })
                    .collect()
            };
            return self.wait_next(&candidates, notify);
        }
        let selectors = match selectors {
            [flag, rest @ ..] if flag.as_ref() == "--" => rest,
            _ => selectors,
        };
        let mut status = 0;
        if selectors.is_empty() {
            while !self.jobs.is_empty() {
                if let Err(signal) = self.wait_job(self.jobs.len() - 1, notify)? {
                    return Ok(128 + signal);
                }
            }
        } else {
            for selector in selectors {
                match self.select(Some(selector.as_ref().as_bytes()), true) {
                    Ok(index) => match self.wait_job(index, notify)? {
                        Ok(code) => status = code,
                        Err(signal) => return Ok(128 + signal),
                    },
                    Err(error) if error.kind() == io::ErrorKind::NotFound => status = 127,
                    Err(error) => return Err(error),
                }
            }
        }
        Ok(status)
    }

    fn wait_next(&mut self, candidates: &[usize], notify: bool) -> io::Result<u8> {
        if candidates.is_empty() {
            return Ok(127);
        }
        loop {
            if let Some(signal) = crate::traps::pending() {
                return Ok(128 + signal as u8);
            }
            self.notify_during_wait(notify)?;
            for &index in candidates {
                let job = &mut self.jobs[index];
                let code = match job.done {
                    Some((code, _)) => code,
                    None => match job.pipeline.poll()? {
                        Some(Outcome::Exited { code, .. }) => code,
                        _ => continue,
                    },
                };
                self.jobs.remove(index);
                return Ok(code);
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    // Distinguish a trap interrupt from a child's signal-derived exit status.
    fn wait_job(&mut self, index: usize, notify: bool) -> io::Result<Result<u8, u8>> {
        let code = loop {
            if let Some(signal) = crate::traps::pending() {
                return Ok(Err(signal as u8));
            }
            self.notify_during_wait(notify)?;
            let job = &mut self.jobs[index];
            if let Some((code, _)) = job.done {
                break code;
            }
            if let Some(Outcome::Exited { code, .. }) = job.pipeline.poll()? {
                break code;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        self.jobs.remove(index);
        Ok(Ok(code))
    }

    fn terminal(&self) -> io::Result<ShellTerminal> {
        ShellTerminal::save(
            self.shell_group
                .ok_or_else(|| io::Error::other("no controlling terminal"))?,
        )
    }

    pub fn capture(&self, mut command: std::process::Command) -> io::Result<(Vec<u8>, u8)> {
        use std::{io::Read, os::fd::AsRawFd, os::unix::process::CommandExt};

        let terminal = self.terminal()?;
        let fd = crate::process::duplicate(TTY)?;
        command.process_group(0);
        unsafe {
            command.pre_exec(move || crate::terminal_modes::enter_child(fd.as_raw_fd()));
        }
        let mut child = command.spawn()?;
        let mut stdout = child.stdout.take().unwrap();
        let group = child.id() as libc::pid_t;
        let mut job = Pipeline::from_foreground_child(child);
        let (bytes, status) = std::thread::scope(|scope| -> io::Result<_> {
            let reader = scope.spawn(move || {
                let mut bytes = Vec::new();
                let result = stdout.read_to_end(&mut bytes);
                if result.is_err() {
                    unsafe { libc::kill(-group, libc::SIGKILL) };
                }
                result.map(|_| bytes)
            });
            let result = job.wait();
            let code = match result {
                Ok(Outcome::Exited { code, signal }) => {
                    if signal.is_some() {
                        unsafe { libc::kill(-group, libc::SIGKILL) };
                    }
                    code
                }
                Ok(Outcome::Stopped(code)) => code,
                Err(_) => 2,
            };
            drop(job);
            result?;
            Ok((
                reader
                    .join()
                    .map_err(|_| io::Error::other("capture worker failed"))??,
                code,
            ))
        })?;
        terminal.restore()?;
        Ok((bytes, status))
    }

    pub fn run_pipeline(
        &mut self,
        stages: Vec<Stage>,
        pipefail: bool,
        cancel_on_stop: bool,
        notify: bool,
    ) -> io::Result<u8> {
        let terminal = self.terminal()?;
        let label = job_label(&stages);
        let (job, gate) = Pipeline::start(stages, true, pipefail)?;
        if let Err(error) = give_terminal(job.group.unwrap()) {
            drop(job);
            return Err(error);
        }
        drop(gate);
        self.wait(job, terminal, cancel_on_stop, notify, label)
    }

    pub fn resume(
        &mut self,
        selector: Option<&OsStr>,
        notify: bool,
        announce: impl FnOnce(&str) -> io::Result<()>,
    ) -> io::Result<u8> {
        self.refresh()?;
        let index = match selector {
            Some(selector) => self.select(Some(selector.as_bytes()), false)?,
            None => self
                .jobs
                .iter()
                .enumerate()
                .filter(|(_, job)| job.done.is_none())
                .max_by_key(|(_, job)| job.activity)
                .map(|(index, _)| index)
                .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no matching job"))?,
        };
        let terminal = self.terminal()?;
        let job = &mut self.jobs[index];
        announce(&format!("{}\n", job.display_label()))?;
        if let Some(modes) = job.modes {
            set_attributes(&modes)?;
        }
        give_terminal(job.pipeline.group.unwrap())?;
        if job.stopped {
            job.resume()?;
        }
        let job = self.jobs.remove(index);
        self.wait(job.pipeline, terminal, false, notify, job.label)
    }

    fn wait(
        &mut self,
        mut job: Pipeline,
        terminal: ShellTerminal,
        cancel_on_stop: bool,
        notify: bool,
        label: Vec<u8>,
    ) -> io::Result<u8> {
        let outcome = loop {
            if notify {
                self.notify(true)?;
            }
            if let Some(outcome) = job.poll_foreground()? {
                break outcome;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        match outcome {
            Outcome::Stopped(code) if cancel_on_stop => {
                drop(job);
                terminal.restore()?;
                eprintln!("zledsh: shell agent command stopped and was cancelled");
                Ok(code)
            }
            Outcome::Stopped(code) => {
                let modes = attributes()?;
                terminal.restore()?;
                self.add(job, Some(modes), label);
                let job = self.jobs.last_mut().unwrap();
                job.stop_signal = i32::from(code - 128);
                eprintln!("\n{}", job.status_line('+', false));
                self.suspended_foreground = true;
                Ok(code)
            }
            Outcome::Exited { code, signal } => {
                if signal.is_some() {
                    terminal.restore()?;
                    eprintln!();
                } else {
                    terminal.reclaim()?;
                }
                Ok(code)
            }
        }
    }
}

struct ShellTerminal {
    group: libc::pid_t,
    modes: libc::termios,
    restored: bool,
}

impl ShellTerminal {
    fn save(group: libc::pid_t) -> io::Result<Self> {
        Ok(Self {
            group,
            modes: attributes()?,
            restored: false,
        })
    }

    fn reclaim(mut self) -> io::Result<()> {
        give_terminal(self.group)?;
        self.restored = true;
        Ok(())
    }

    fn restore(mut self) -> io::Result<()> {
        give_terminal(self.group)?;
        set_attributes(&self.modes)?;
        self.restored = true;
        Ok(())
    }
}

impl Drop for ShellTerminal {
    fn drop(&mut self) {
        if !self.restored && give_terminal(self.group).is_ok() {
            let _ = set_attributes(&self.modes);
        }
    }
}

struct Job {
    id: usize,
    activity: usize,
    stop_signal: libc::c_int,
    pipeline: Pipeline,
    modes: Option<libc::termios>,
    stopped: bool,
    done: Option<(u8, Option<libc::c_int>)>,
    notified: bool,
    stop_notice: bool,
    label: Vec<u8>,
    asynchronous: bool,
    monitored: bool,
}

impl Job {
    fn display_label(&self) -> std::borrow::Cow<'_, str> {
        String::from_utf8_lossy(&self.label)
    }

    fn listing_pid(&self) -> libc::pid_t {
        match (self.monitored, self.pipeline.group) {
            (true, Some(group)) => group,
            _ => self.pipeline.last_pid(),
        }
    }

    fn status_line(&self, marker: char, long: bool) -> String {
        let state = match self.done {
            Some((_, Some(signal))) => format!("Terminated ({})", signal_name(signal)),
            Some((code, None)) => done_state(code),
            None if self.stopped => format!("Stopped ({})", signal_name(self.stop_signal)),
            None => "Running".into(),
        };
        let pid = if long {
            format!("{} ", self.listing_pid())
        } else {
            String::new()
        };
        format!(
            "[{}] {marker} {pid}{state} {}",
            self.id,
            self.display_label()
        )
    }

    fn resume(&mut self) -> io::Result<()> {
        cvt(unsafe { libc::kill(-self.pipeline.group.unwrap(), libc::SIGCONT) })?;
        self.pipeline.resumed();
        self.stopped = false;
        Ok(())
    }
}

fn job_label(stages: &[Stage]) -> Vec<u8> {
    stages
        .iter()
        .map(|stage| stage.label.as_slice())
        .filter(|label| !label.is_empty())
        .collect::<Vec<_>>()
        .join(b" | ".as_slice())
}

fn job_marker(index: usize, current: Option<usize>, previous: Option<usize>) -> char {
    if Some(index) == current {
        '+'
    } else if Some(index) == previous {
        '-'
    } else {
        ' '
    }
}

fn signal_name(signal: libc::c_int) -> String {
    crate::kill::names()
        .find(|&(_, number)| number == signal)
        .map_or_else(
            || format!("signal {signal}"),
            |(name, _)| format!("SIG{name}"),
        )
}

fn done_state(code: u8) -> String {
    if code == 0 {
        "Done".into()
    } else {
        format!("Done({code})")
    }
}

fn cvt(result: libc::c_int) -> io::Result<libc::c_int> {
    if result == -1 {
        Err(io::Error::last_os_error())
    } else {
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::{Exec, FdAction};

    #[test]
    fn signal_target_uses_the_job_control_kind_not_just_the_private_group() {
        let mut jobs = Foreground::noninteractive();
        for (id, monitor) in [("%1", false), ("%2", true)] {
            let stages = (0..2)
                .map(|_| Stage {
                    exec: Exec::new(&["/bin/sleep", "15"], std::ffi::OsStr::new(""), []).unwrap(),
                    streams: std::array::from_fn(|_| FdAction::Keep),
                    worker_state: None,
                    label: "sleep".into(),
                    missing: Vec::new(),
                    failed: Vec::new(),
                })
                .collect();
            jobs.run_background(stages, false, false, monitor).unwrap();
            let pid = jobs.last_background.unwrap();
            let group = jobs.jobs.last().unwrap().pipeline.group.unwrap();
            assert_eq!(group == pid, monitor);
            assert_eq!(
                jobs.listing(&["-p".into(), id.into()]).unwrap(),
                format!("{pid}\n")
            );
            assert!(
                jobs.listing(&["-l".into(), id.into()])
                    .unwrap()
                    .contains(&format!(" {pid} Running "))
            );
            assert_eq!(
                jobs.signal_target(id).unwrap(),
                if monitor { -group } else { pid }
            );
        }
    }

    #[test]
    fn jobs_status_listing_consumes_completed_jobs_but_pid_listing_does_not() {
        let mut jobs = Foreground::noninteractive();
        for (program, state) in [("/usr/bin/true", "Done"), ("/usr/bin/false", "Done(1)")] {
            let stage = Stage {
                exec: Exec::new(&[program], std::ffi::OsStr::new(""), []).unwrap(),
                streams: std::array::from_fn(|_| FdAction::Keep),
                worker_state: None,
                label: program.into(),
                missing: Vec::new(),
                failed: Vec::new(),
            };
            jobs.run_background(vec![stage], false, false, false)
                .unwrap();
            let pid = jobs.last_background.unwrap();
            let job = jobs.jobs.last_mut().unwrap();
            let id = job.id;
            job.pipeline.wait().unwrap();
            assert_eq!(jobs.listing(&["-p".into()]).unwrap(), format!("{pid}\n"));
            assert_eq!(
                jobs.listing(&[]).unwrap(),
                format!("[{id}]   {state} {program}\n")
            );
            assert!(jobs.listing(&[]).unwrap().is_empty());
            assert_eq!(
                jobs.wait_background(&[pid.to_string()], false).unwrap(),
                127
            );
        }
    }

    #[test]
    fn capacity_retains_latest_asynchronous_ids_even_when_statuses_are_complete() {
        let mut jobs = Foreground::noninteractive();
        // Exercise the production eviction path without spawning CHILD_MAX processes.
        jobs.retained_statuses = 2;
        let mut pids = Vec::new();
        for argv in [
            &["/bin/sleep", "30"][..],
            &["/usr/bin/false"],
            &["/usr/bin/false"],
            &["/usr/bin/false"],
        ] {
            let stage = Stage {
                exec: Exec::new(argv, std::ffi::OsStr::new(""), []).unwrap(),
                streams: std::array::from_fn(|_| FdAction::Keep),
                worker_state: None,
                label: argv[0].into(),
                missing: Vec::new(),
                failed: Vec::new(),
            };
            assert_eq!(
                jobs.run_background(vec![stage], false, false, false)
                    .unwrap(),
                0
            );
            pids.push(jobs.last_background.unwrap().to_string());
            if pids.len() > 1 {
                jobs.jobs.last_mut().unwrap().pipeline.wait().unwrap();
            }
        }
        assert_eq!(jobs.wait_background(&pids[1..2], false).unwrap(), 127);
        assert_eq!(jobs.last_background.unwrap().to_string(), pids[3]);
        assert_eq!(jobs.wait_background(&pids[2..3], false).unwrap(), 1);
        assert_eq!(jobs.wait_background(&pids[3..], false).unwrap(), 1);
        assert_eq!(jobs.wait_background(&pids[3..], false).unwrap(), 127);
        // The cap is on saved statuses, not live jobs. The oldest child is
        // still known, even after a newer completed child was evicted.
        let live = jobs.signal_target("%1").unwrap();
        assert_eq!(live.to_string(), pids[0]);
        for selector in ["%+", "%%"] {
            assert_eq!(jobs.signal_target(selector).unwrap(), live);
        }
        assert_eq!(unsafe { libc::kill(live, libc::SIGTERM) }, 0);
        assert_eq!(
            jobs.wait_background(&pids[..1], false).unwrap(),
            128 + libc::SIGTERM as u8
        );
        assert_eq!(jobs.last_background.unwrap().to_string(), pids[3]);
    }
}
