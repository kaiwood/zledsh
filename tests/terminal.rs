#![cfg(any(target_os = "macos", target_os = "linux"))]

#[path = "fixtures/shell_binary.rs"]
mod shell_binary;

mod pty;

use pty::{Terminal, executable};

fn signals_and_resume(suffix: &str) {
    let mut tty = Terminal::start("jobs> ", &[], |home| {
        std::os::unix::fs::symlink(std::env::current_exe().unwrap(), home.join("probe")).unwrap()
    });
    tty.expect("jobs> ");
    let command = format!("./probe --exact pty::terminal_probe --nocapture{suffix}\n");
    tty.send(&command);
    tty.expect("foreground ready\r\n");
    tty.send("\x03");
    tty.expect("jobs> ");
    tty.send(&command);
    tty.expect("foreground ready\r\n");
    tty.send("\x1a");
    tty.expect(" Stopped (");
    tty.expect("jobs> ");
    tty.send("kill -l \"$?\"\n");
    tty.expect("\r\nTSTP\r\n");
    tty.expect("jobs> ");
    tty.send("fg\n");
    tty.expect("fg\x1b[?2004l\r\n");
    tty.send("after resume\n");
    tty.expect("foreground read: after resume\r\n");
    tty.expect("jobs> ");
    tty.finish();
}

// POSIX shell command language 2.11: signal delivery and foreground group handoff.
#[test]
fn foreground_signals_resume_and_restore() {
    signals_and_resume("");
}

#[test]
fn pipeline_stops_and_resumes_as_a_foreground_group() {
    signals_and_resume(" | /bin/cat");
}

#[test]
fn stopped_job_can_run_in_background_and_return_to_foreground() {
    let mut tty = Terminal::start("job> ", &[], |home| {
        std::os::unix::fs::symlink(std::env::current_exe().unwrap(), home.join("probe")).unwrap();
    });
    tty.expect("job> ");
    tty.send("./probe --exact pty::job_control_probe --nocapture\n");
    tty.expect("worker ready\r\n");
    tty.send("\x1a");
    tty.expect(" Stopped (");
    tty.expect("job> ");
    tty.send("jobs\n");
    tty.expect("[1] + Stopped ");
    tty.expect("job> ");
    tty.send("bg %1\n");
    let background = tty.expect("job> ");
    if !background.contains("worker resumed\r\n") {
        tty.expect("worker resumed\r\n");
    }
    tty.send("jobs\n");
    tty.expect("[1] + Running ");
    tty.expect("job> ");
    tty.send("fg %1\n");
    tty.expect("fg %1\x1b[?2004l\r\n");
    tty.expect("worker foreground\r\n");
    tty.send("\x03");
    tty.expect("job> ");
    tty.send("printf '%s\\n' \"$?\"\n");
    tty.expect("\r\n130\r\n");
    tty.expect("job> ");
    tty.finish();
}

// POSIX.1-2024 §2.5.2: bg, but not fg, updates $! after resuming a job.
#[test]
fn last_background_pid_tracks_bg_but_not_fg() {
    let mut tty = Terminal::start("pid> ", &[], |home| {
        executable(
            &home.join("stop"),
            "#!/bin/sh\nprintf '%s' \"$$\" > \"$1\"\nkill -STOP \"$$\"\nexit \"$2\"\n",
        );
    });
    tty.expect("pid> ");
    tty.send("/bin/sleep 30 &\n");
    tty.expect("pid> ");
    tty.send("before=$!; printf '%s' \"$before\" > before\n");
    tty.expect("pid> ");
    tty.send(": | ./stop bg-pid 19\n");
    tty.expect(" Stopped (");
    tty.expect("pid> ");
    tty.send("bg; printf '%s:%s:%s' \"$?\" \"$!\" \"${!}\" > after-bg; wait \"$!\"; printf '%s' \"$?\" > waited\n");
    tty.expect("pid> ");

    let read = |path: &str| std::fs::read_to_string(tty.home().join(path)).unwrap();
    let bg = read("bg-pid");
    assert_ne!(bg, read("before"));
    assert_eq!(read("after-bg"), format!("0:{bg}:{bg}"));
    assert_eq!(read("waited"), "19");

    tty.send("./stop fg-pid 23\n");
    tty.expect(" Stopped (");
    tty.expect("pid> ");
    tty.send("fg; printf '%s:%s' \"$?\" \"$!\" > after-fg; kill \"$before\"; wait \"$before\"\n");
    tty.expect("pid> ");
    assert_eq!(
        std::fs::read_to_string(tty.home().join("after-fg")).unwrap(),
        format!("23:{bg}")
    );
    tty.finish();
}

#[test]
fn foreground_child_inherits_descriptor_nine() {
    let mut tty = Terminal::start("fd> ", &[], |_| {});
    tty.expect("fd> ");
    tty.send("/bin/sh -c 'printf fd-nine >&9'\n");
    tty.expect("fd> ");
    assert_eq!(std::fs::read(tty.home().join("fd9")).unwrap(), b"fd-nine");
    tty.finish();
}

#[path = "terminal/assistant.rs"]
mod assistant;
#[path = "terminal/editor.rs"]
mod editor;

#[test]
fn jobs_selects_a_stopped_current_job_and_a_running_previous_job() {
    let mut tty = Terminal::start("select> ", &[], |home| {
        executable(
            &home.join("stop"),
            "#!/bin/sh\nprintf 'ready to stop\\n'\nkill -STOP \"$$\"\nexit 9\n",
        );
    });
    tty.expect("select> ");
    tty.send("./stop\n");
    tty.expect(" Stopped (");
    tty.expect("select> ");
    tty.send("/bin/sleep 30 &\n");
    tty.expect("select> ");
    tty.send("jobs %%; jobs %-\n");
    tty.expect("\r\n[1] + Stopped ");
    tty.expect("\r\n[2] - Running ");
    tty.expect("select> ");
    tty.send("fg %%; printf 'resumed=%s\\n' \"$?\"\n");
    tty.expect("\r\nresumed=9\r\n");
    tty.expect("select> ");
    tty.send("/bin/kill \"$!\"; wait \"$!\"\n");
    tty.expect("select> ");
    tty.finish();
}

#[test]
fn completion_notice_is_printed_once_and_preserves_the_wait_status() {
    let mut tty = Terminal::start("notice> ", &[], |_| {});
    tty.expect("notice> ");
    // Wait for a later foreground command to return so the first job can
    // complete before the next prompt, without needing an idle redraw.
    tty.send("exit 23 & saved=$!; /bin/sleep 0.2\n");
    tty.expect("\r\n[1]   Done(23) ");
    tty.expect("notice> ");
    tty.send(":\n");
    let next_prompt = tty.expect("notice> ");
    assert!(!next_prompt.contains("Done"), "{next_prompt:?}");
    tty.send("wait \"$saved\"; printf 'first=%s\\n' \"$?\"; wait \"$saved\"; printf 'second=%s\\n' \"$?\"\n");
    tty.expect("\r\nfirst=23\r\nsecond=127\r\n");
    tty.expect("notice> ");
    tty.finish();
}

#[test]
fn interactive_exec_keeps_earlier_redirect_after_later_failure() {
    let mut tty = Terminal::start("exec> ", &[], |_| {});
    tty.expect("exec> ");
    tty.send("exec 3>kept 4>missing/file\n");
    tty.expect("zledsh: missing/file:");
    tty.expect("\x1b[?2004hexec> ");
    tty.send("printf '%s\\n' \"$?\" >&3\n");
    tty.expect("\x1b[?2004hexec> ");
    assert_eq!(std::fs::read(tty.home().join("kept")).unwrap(), b"1\n");
    tty.finish();
}

#[test]
fn idle_trap_runs_without_a_keypress_and_preserves_the_draft() {
    let mut tty = Terminal::start("signal> ", &[], |home| {
        executable(
            &home.join("shell-pid"),
            "#!/bin/sh\nprintf '%s\\n' \"$PPID\" > pid\n",
        );
    });
    tty.expect("signal> ");
    tty.send("trap 'printf \"idle-trap:%s\\n\" \"$?\"' USR1; ./shell-pid; false\n");
    tty.expect("\x1b[?2004hsignal> ");
    let pid = std::fs::read_to_string(tty.home().join("pid"))
        .unwrap()
        .trim()
        .parse::<libc::pid_t>()
        .unwrap();
    let draft = "printf '%s\\n' 'first\nsecond'";
    tty.send(&format!("\x1b[200~{draft}\x1b[201~"));
    tty.expect("second'");
    assert_eq!(unsafe { libc::kill(pid, libc::SIGUSR1) }, 0);
    tty.expect("\r\nidle-trap:1\r\n");
    tty.expect("second'");
    tty.send("\n");
    tty.expect("\r\nfirst\r\nsecond\r\n");
    tty.expect("signal> ");
    tty.finish();
}

#[test]
fn monitored_pipeline_uses_its_last_stage_as_the_job_leader() {
    let mut tty = Terminal::start("pgid> ", &[], |_| {});
    tty.expect("pgid> ");
    tty.send("/bin/sleep 30 | /bin/sleep 30 &\n");
    tty.expect("pgid> ");
    tty.send("last=$!; jobs -p -- %1 > group; expected=$(ps -o pgid= -p \"$last\"); set -- $expected; read -r actual < group; if [ \"$actual\" = \"$1\" ] && [ \"$actual\" = \"$last\" ]; then printf 'group-leader-ok\\n'; fi\n");
    tty.expect("\r\ngroup-leader-ok\r\n");
    tty.expect("pgid> ");
    // Disabling job control does not change the kind of an existing job.
    // Both sleepers must be signaled for the pipeline to finish.
    tty.send("set +m; kill -s TERM %1; wait %1; kill -l \"$?\"\n");
    tty.expect("\r\nTERM\r\n");
    tty.expect("pgid> ");
    tty.finish();
}

#[test]
fn bg_resumes_multiple_suspended_jobs_and_continues_after_a_missing_job() {
    let mut tty = Terminal::start("multi-bg> ", &[], |home| {
        executable(
            &home.join("stop"),
            "kill -s STOP \"$$\"\nprintf '%s' resumed > \"$1\"\nexit \"$2\"\n",
        );
    });
    tty.expect("multi-bg> ");
    for (file, status) in [("first", 7), ("second", 9)] {
        tty.send(&format!("./stop {file} {status}\n"));
        tty.expect(" Stopped (");
        tty.expect("multi-bg> ");
    }
    tty.send("bg %./stop > ambiguous-out 2> ambiguous-err; printf 'ambiguous:%s\\n' \"$?\"\n");
    tty.expect("\r\nambiguous:1\r\n");
    tty.expect("multi-bg> ");
    assert!(!tty.home().join("first").exists());
    assert!(!tty.home().join("second").exists());
    tty.send("bg -- %1 %99 %2 > announced 2> errors; printf 'bg:%s\\n' \"$?\"; wait %1; printf 'first:%s\\n' \"$?\"; wait %2; printf 'second:%s\\n' \"$?\"\n");
    tty.expect("bg:1\r\nfirst:7\r\nsecond:9\r\n");
    tty.expect("multi-bg> ");
    let read = |name| std::fs::read_to_string(tty.home().join(name)).unwrap();
    assert_eq!(read("ambiguous-out"), "");
    assert_eq!(
        read("ambiguous-err"),
        "zledsh: bg: %./stop: ambiguous job ID\n"
    );
    assert_eq!(
        read("announced"),
        "[1] ./stop first 7\n[2] ./stop second 9\n"
    );
    assert_eq!(read("errors"), "zledsh: bg: %99: no matching job\n");
    for file in ["first", "second"] {
        assert_eq!(std::fs::read(tty.home().join(file)).unwrap(), b"resumed");
    }
    tty.finish();
}

#[test]
fn posix_locale_accepts_high_bytes_from_a_terminal() {
    let mut tty = Terminal::start("posix> ", &[("LC_ALL", "POSIX")], |_| {});
    tty.expect("posix> ");
    tty.send_bytes(b"printf '%s' '\xe9' > result; printf 'status:%s\\n' \"$?\"\n");
    tty.expect("\r\nstatus:0\r\n");
    tty.expect("posix> ");
    assert_eq!(std::fs::read(tty.home().join("result")).unwrap(), b"\xe9");
    tty.finish();
}

#[test]
fn native_locale_accepts_canonical_terminal_input() {
    let locale = ["ja_JP.SJIS", "ja_JP.sjis", "ja_JP.Shift_JIS"]
        .into_iter()
        .find(|name| {
            let name = std::ffi::CString::new(*name).unwrap();
            let handle = unsafe {
                libc::newlocale(libc::LC_CTYPE_MASK, name.as_ptr(), std::ptr::null_mut())
            };
            if handle.is_null() {
                return false;
            }
            unsafe { libc::freelocale(handle) };
            true
        });
    let Some(locale) = locale else {
        eprintln!("no Shift-JIS PTY fixture installed");
        return;
    };
    let mut tty = Terminal::start("native> ", &[("LC_ALL", locale)], |_| {});
    tty.expect("native> ");
    tty.send_bytes(b"printf '%s' '\x83\x5c' > result\n");
    tty.expect("native> ");
    assert_eq!(
        std::fs::read(tty.home().join("result")).unwrap(),
        b"\x83\x5c"
    );
    tty.finish();
}

#[test]
fn notify_reports_completion_while_interactive_input_is_idle() {
    for term in ["xterm", "dumb"] {
        let mut tty = Terminal::start("notify> ", &[("TERM", term)], |_| {});
        tty.expect("notify> ");
        tty.send("set -b; /bin/sleep 0.3 & pid=$!\n");
        tty.expect("[1] ");
        tty.expect("notify> ");
        // No subsequent input is sent until the shell has reported completion.
        tty.expect("[1]   Done ");
        tty.send("wait \"$pid\"; printf 'wait:%s\\n' \"$?\"\n");
        tty.expect("\r\nwait:0\r\n");
        tty.expect("notify> ");
        tty.finish();
    }
}

#[test]
fn notify_reports_other_jobs_during_wait() {
    let mut tty = Terminal::start("wait-notify> ", &[], |_| {});
    tty.expect("wait-notify> ");
    // Hold the selected job until the harness observes the other job's notice.
    tty.send("set -b; (n=0; while [ ! -f release ] && [ \"$n\" -lt 400 ]; do n=$((n+1)); /bin/sleep 0.05; done) & slow=$!; /bin/sleep 0.1 & wait \"$slow\"; printf 'released\\n'\n");
    tty.expect("[2]   Done ");
    std::fs::write(tty.home().join("release"), b"").unwrap();
    tty.expect("\r\nreleased\r\n");
    tty.expect("wait-notify> ");
    tty.finish();
}

#[test]
fn background_shell_startup_stops_and_retries_after_terminal_handoff() {
    let mut tty = Terminal::start("retry> ", &[("ZLEDSH_TEST_BACKGROUND_START", "1")], |_| {});
    tty.expect("startup stopped with SIGTTIN\r\n");
    tty.expect("retry> ");
    tty.send("printf 'startup-ready\\n'\n");
    tty.expect("\r\nstartup-ready\r\n");
    tty.expect("retry> ");
    tty.finish();
}

#[test]
fn named_job_selectors_wait_for_independent_asynchronous_lists() {
    let mut tty = Terminal::start("select-name> ", &[], |home| {
        executable(
            &home.join("alpha-task"),
            "ps -o pgid= -p \"$$\" > group-\"$1\"\nn=0; while [ ! -f release ] && [ \"$n\" -lt 400 ]; do n=$((n+1)); /bin/sleep 0.05; done\nexit \"$1\"\n",
        );
    });
    tty.expect("select-name> ");
    tty.send(
        "./alpha-task 7 && : & first=$!; printf 'middle\\n'; ./alpha-task 9 && : & second=$!\n",
    );
    tty.expect("[1] ");
    tty.expect("\r\nmiddle\r\n");
    tty.expect("[2] ");
    tty.expect("select-name> ");
    tty.send("jobs -p %./alpha-task; printf 'ambiguous:%s\\n' \"$?\"; jobs -p '%?9' > selected; printf '%s' \"$second\" > expected; printf '%s' \"$first\" > expected-first\n");
    tty.expect("ambiguous job ID");
    tty.expect("\r\nambiguous:1\r\n");
    tty.expect("select-name> ");
    let selected = std::fs::read_to_string(tty.home().join("selected")).unwrap();
    let expected = std::fs::read_to_string(tty.home().join("expected")).unwrap();
    assert_eq!(selected.trim(), expected);
    let first = std::fs::read_to_string(tty.home().join("expected-first")).unwrap();
    assert_ne!(first, expected);
    tty.send(
        "jobs -p -- %% %+ %- %1 %2 '%?7' '%./alpha-task 9' > forms; printf 'forms-checked\\n'\n",
    );
    tty.expect("\r\nforms-checked\r\n");
    tty.expect("select-name> ");
    let forms = std::fs::read_to_string(tty.home().join("forms")).unwrap();
    assert_eq!(
        forms.lines().collect::<Vec<_>>(),
        [
            expected.as_str(),
            &expected,
            &first,
            &first,
            &expected,
            &first,
            &expected
        ]
    );
    for (file, group) in [("group-7", first.as_str()), ("group-9", expected.as_str())] {
        let observed = pty::until(|| {
            std::fs::read_to_string(tty.home().join(file))
                .ok()
                .filter(|text| !text.is_empty())
        });
        assert_eq!(observed.trim(), group, "{file}");
    }
    std::fs::write(tty.home().join("release"), b"").unwrap();
    tty.send(
        "wait '%?7'; printf 'first:%s\\n' \"$?\"; wait \"$second\"; printf 'second:%s\\n' \"$?\"\n",
    );
    tty.expect("\r\nfirst:7\r\nsecond:9\r\n");
    tty.expect("select-name> ");
    tty.finish();
}

#[test]
fn stopped_background_job_notifies_and_first_exit_warns() {
    let mut tty = Terminal::start("stopped-exit> ", &[], |home| {
        executable(&home.join("pause-task"), "kill -s STOP \"$$\"\nexit 0\n");
    });
    tty.expect("stopped-exit> ");
    tty.send("set -b; ./pause-task &\n");
    tty.expect("[1] + Stopped (SIGSTOP) ./pause-task");
    tty.send("exit 0\n");
    tty.expect("exit: there are stopped jobs");
    tty.expect("stopped-exit> ");
    tty.finish();
}

#[test]
fn stdin_and_stderr_terminals_enable_interactivity_and_startup() {
    let mut tty = Terminal::start("auto> ", &[], |home| {
        std::fs::write(home.join(".zledshrc"), "startup=rc\n").unwrap();
    });
    tty.expect("auto> ");
    tty.send("printf '%s:%s' \"$-\" \"$startup\" > mode\n");
    tty.expect("auto> ");
    let mode = std::fs::read_to_string(tty.home().join("mode")).unwrap();
    let (flags, startup) = mode.split_once(':').unwrap();
    assert!(flags.contains('i'), "{mode}");
    assert_eq!(startup, "rc");
    tty.finish();
}

#[test]
fn session_leader_shell_initializes_foreground_terminal_group() {
    let mut tty = Terminal::start("session> ", &[("ZLEDSH_TEST_SESSION_LEADER", "1")], |_| {});
    tty.expect("session> ");
    tty.send("printf '%s' \"$$\" > shell-id\n");
    tty.expect("session> ");
    assert_eq!(
        tty.foreground_group().to_string(),
        std::fs::read_to_string(tty.home().join("shell-id")).unwrap()
    );
    tty.finish();
}

#[test]
fn stopping_one_foreground_pipeline_member_suspends_the_pipeline_and_skips_list_tail() {
    let mut tty = Terminal::start("stop-one> ", &[], |home| {
        executable(
            &home.join("stop-one"),
            "kill -s STOP \"$$\"\nprintf 'resumed\\n'\n",
        );
    });
    tty.expect("stop-one> ");
    tty.send("./stop-one | /bin/cat; printf wrong > tail\n");
    tty.expect(" Stopped (");
    tty.expect("stop-one> ");
    assert!(!tty.home().join("tail").exists());
    tty.send("fg %./stop-one\n");
    tty.expect("\r\nresumed\r\n");
    tty.expect("stop-one> ");
    tty.finish();
}

#[test]
fn terminal_read_stops_a_background_job_until_fg_restores_access() {
    let mut tty = Terminal::start("ttin> ", &[("TERM", "dumb")], |home| {
        executable(
            &home.join("read-one"),
            "read -r line && printf '%s\\n' \"$line\" > result\n",
        );
    });
    tty.expect("ttin> ");
    let shell_group = tty.foreground_group();
    tty.send("set -b; ./read-one &\n");
    tty.expect("[1] + Stopped (SIGTTIN) ./read-one");
    tty.send("fg -- %./read-one\n");
    tty.expect("fg -- %./read-one\r\n");
    pty::until(|| (tty.foreground_group() != shell_group).then_some(()));
    tty.send("read after fg\n");
    let output = tty.expect("ttin> ");
    assert_eq!(
        std::fs::read(tty.home().join("result")).unwrap(),
        b"read after fg\n",
        "{output:?}"
    );
    tty.finish();
}

#[test]
fn foregrounding_removes_the_old_job_number_and_waitable_pid() {
    let mut tty = Terminal::start("fg-id> ", &[], |home| {
        executable(&home.join("finish-task"), "kill -s STOP \"$$\"\nexit 17\n");
    });
    tty.expect("fg-id> ");
    tty.send("set -b; ./finish-task & saved=$!\n");
    tty.expect("[1] + Stopped (SIGSTOP) ./finish-task");
    tty.send("fg %% ; printf 'fg:%s\\n' \"$?\"; wait \"$saved\"; printf 'wait:%s\\n' \"$?\"; jobs %1 >/dev/null 2>&1; printf 'jobs:%s\\n' \"$?\"\n");
    tty.expect("\r\nfg:17\r\nwait:127\r\njobs:1\r\n");
    tty.expect("fg-id> ");
    tty.finish();
}

#[test]
fn monitored_background_pipeline_notifies_when_one_member_stops() {
    let mut tty = Terminal::start("stop-bg> ", &[("TERM", "dumb")], |home| {
        executable(
            &home.join("stop-stage"),
            "kill -s STOP \"$$\"\nprintf 'continued\\n'\n",
        );
    });
    tty.expect("stop-bg> ");
    tty.send("set -b; ./stop-stage | /bin/cat &\n");
    tty.expect("[1] + Stopped (SIGSTOP) ./stop-stage");
    tty.send("fg %1\n");
    tty.expect("\r\ncontinued\r\n");
    tty.expect("stop-bg> ");
    tty.finish();
}

#[test]
fn tostop_survives_a_foreground_command_and_stops_background_writes() {
    let mut tty = Terminal::start("ttou> ", &[("TERM", "dumb")], |_| {});
    tty.expect("ttou> ");
    tty.send("stty tostop; set -b; /bin/echo write-after-fg &\n");
    tty.expect("[1] + Stopped (SIGTTOU) /bin/echo");
    tty.send("fg %1\n");
    tty.expect("\r\nwrite-after-fg\r\n");
    tty.expect("ttou> ");
    tty.send("stty -tostop\n");
    tty.expect("ttou> ");
    tty.finish();
}

#[test]
fn without_notify_a_stop_notice_waits_for_the_next_prompt() {
    let mut tty = Terminal::start("defer> ", &[("TERM", "dumb")], |_| {});
    tty.expect("defer> ");
    tty.send("/bin/sleep 30 & pid=$!; kill -STOP \"$pid\"; while :; do jobs %1 > job-state; grep -q 'Stopped' job-state && break; done; printf 'command-finished\\n'\n");
    let before = tty.expect("\r\ncommand-finished\r\n");
    assert!(!before.contains("[1] + Stopped"), "{before:?}");
    tty.expect("[1] + Stopped (SIGSTOP) /bin/sleep");
    tty.expect("defer> ");
    tty.send("kill -KILL %1; wait \"$pid\"; printf 'wait:%s\\n' \"$?\"\n");
    tty.expect("\r\nwait:137\r\n");
    tty.expect("defer> ");
    tty.finish();
}

#[test]
fn child_only_stop_is_relayed_by_a_monitored_and_or_worker() {
    let mut tty = Terminal::start("relay> ", &[("TERM", "dumb")], |home| {
        executable(&home.join("stop-child"), "kill -STOP \"$$\"\nexit 0\n");
    });
    tty.expect("relay> ");
    tty.send("set -b; ./stop-child && printf 'list-continued\\n' &\n");
    tty.expect("[1] + Stopped (SIGSTOP) ./stop-child");
    tty.send("fg %1\n");
    tty.expect("\r\nlist-continued\r\n");
    tty.expect("relay> ");
    tty.finish();
}

#[test]
fn stopping_the_shell_during_a_builtin_does_not_create_a_job_for_the_shell() {
    let mut tty = Terminal::start(
        "self-stop> ",
        &[("ZLEDSH_TEST_SESSION_LEADER", "1")],
        |_| {},
    );
    tty.expect("self-stop> ");
    let pid = tty.foreground_group();
    tty.send("kill -STOP \"$$\"; jobs > jobs-after; printf 'shell-continued\\n'\n");
    pty::until(|| {
        let out = std::process::Command::new("/bin/ps")
            .args(["-o", "stat=", "-p", &pid.to_string()])
            .output()
            .ok()?;
        String::from_utf8_lossy(&out.stdout)
            .trim_start()
            .starts_with('T')
            .then_some(())
    });
    assert!(!tty.home().join("jobs-after").exists());
    assert_eq!(unsafe { libc::kill(pid, libc::SIGCONT) }, 0);
    tty.expect("\r\nshell-continued\r\n");
    tty.expect("self-stop> ");
    assert_eq!(std::fs::read(tty.home().join("jobs-after")).unwrap(), b"");
    tty.finish();
}

#[test]
fn job_markers_follow_stop_resume_and_signal_termination() {
    let mut tty = Terminal::start("markers> ", &[("TERM", "dumb")], |_| {});
    tty.expect("markers> ");
    tty.send("/bin/sleep 30 & first=$!; /bin/sleep 31 & second=$!; jobs > running; jobs -- %2 > selected; jobs -l %1 > long; printf '%s' \"$first\" > first-pid\n");
    tty.expect("markers> ");
    assert_eq!(
        std::fs::read_to_string(tty.home().join("running")).unwrap(),
        "[1] - Running /bin/sleep 30\n[2] + Running /bin/sleep 31\n"
    );
    let read = |name| std::fs::read_to_string(tty.home().join(name)).unwrap();
    let first = read("first-pid");
    assert_eq!(read("selected"), "[2] + Running /bin/sleep 31\n");
    assert_eq!(
        read("long"),
        format!("[1] - {first} Running /bin/sleep 30\n")
    );
    tty.send("set -b; kill -STOP %1\n");
    tty.expect("[1] + Stopped (SIGSTOP)");
    tty.send("kill -STOP %2\n");
    tty.expect("[2] + Stopped (SIGSTOP)");
    tty.send("jobs > stopped; bg %2; jobs > resumed\n");
    tty.expect("markers> ");
    pty::until(|| tty.home().join("resumed").is_file().then_some(()));
    assert_eq!(
        std::fs::read_to_string(tty.home().join("stopped")).unwrap(),
        "[1] - Stopped (SIGSTOP) /bin/sleep 30\n[2] + Stopped (SIGSTOP) /bin/sleep 31\n"
    );
    assert_eq!(
        std::fs::read_to_string(tty.home().join("resumed")).unwrap(),
        "[1] + Stopped (SIGSTOP) /bin/sleep 30\n[2] - Running /bin/sleep 31\n"
    );
    tty.send("kill -TERM %2\n");
    tty.expect("[2]   Terminated (SIGTERM) /bin/sleep 31");
    tty.send("jobs %2 > terminated; wait \"$second\"; printf 'removed:%s\\n' \"$?\"; kill -KILL %1; wait \"$first\"\n");
    tty.expect("\r\nremoved:127\r\n");
    tty.expect("markers> ");
    assert_eq!(
        std::fs::read_to_string(tty.home().join("terminated")).unwrap(),
        "[2]   Terminated (SIGTERM) /bin/sleep 31\n"
    );
    tty.finish();
}

#[test]
fn command_substitution_can_read_the_inherited_foreground_terminal() {
    let mut tty = Terminal::start(
        "capture-input> ",
        &[("ZLEDSH_TEST_SESSION_LEADER", "1")],
        |_| {},
    );
    tty.expect("capture-input> ");
    tty.send("value=$(printf ready > capture-ready; read -r line; printf '%s' \"$line\"); printf 'captured:%s\\n' \"$value\"\n");
    pty::until(|| tty.home().join("capture-ready").exists().then_some(()));
    tty.send("input for capture\n");
    tty.expect("\r\ncaptured:input for capture\r\n");
    tty.expect("capture-input> ");
    tty.finish();
}

#[test]
fn terminal_command_substitution_captures_more_than_sixteen_mib() {
    let mut tty = Terminal::start(
        "capture-size> ",
        &[("ZLEDSH_TEST_SESSION_LEADER", "1"), ("LC_ALL", "C")],
        |home| {
            let mut bytes = vec![b'x'; 17 * 1024 * 1024];
            bytes.extend_from_slice(b"\n\n");
            std::fs::write(home.join("payload"), bytes).unwrap();
        },
    );
    tty.expect("capture-size> ");
    tty.send("value=$(/bin/cat payload); printf 'size:%s:%s\\n' \"$?\" \"${#value}\"\n");
    tty.expect("\r\nsize:0:17825792\r\n");
    tty.expect("capture-size> ");
    tty.finish();
}

#[test]
fn terminal_relay_exits_without_waiting_for_host_to_read_final_output() {
    for input in ["exit 0\n", "\x04"] {
        let mut tty = Terminal::start(
            "relay-exit> ",
            &[("ZLEDSH_TEST_SESSION_LEADER", "1"), ("TERM", "xterm")],
            |_| {},
        );
        tty.expect("\x1b[?2004hrelay-exit> ");
        tty.send(input);
        // Keep the master open, but leave the editor's final output unread.
        tty.wait_success();
    }
}

#[test]
fn interactive_signal_dispositions_cover_editing_and_foreground_execution() {
    let mut tty = Terminal::start("signal-policy> ", &[], |home| {
        executable(
            &home.join("foreground"),
            "printf '%s\\n' \"$$\" > child-pid\nprintf '%s\\n' \"$PPID\" > interpreter-pid\nexec /bin/sleep 30\n",
        );
    });
    tty.expect("signal-policy> ");
    tty.send("printf '%s' \"$$\" > shell-pid\n");
    tty.expect("signal-policy> ");
    let pid = std::fs::read_to_string(tty.home().join("shell-pid"))
        .unwrap()
        .parse::<libc::pid_t>()
        .unwrap();
    tty.send("printf wrong-draft");
    tty.expect("wrong-draft");
    assert_eq!(unsafe { libc::kill(pid, libc::SIGINT) }, 0);
    tty.expect("^C\r\n");
    tty.expect("signal-policy> ");
    tty.send("./foreground; printf 'foreground:%s\\n' \"$?\"\n");
    let child_pid = pty::until(|| {
        std::fs::read_to_string(tty.home().join("child-pid"))
            .ok()?
            .strip_suffix('\n')?
            .parse::<libc::pid_t>()
            .ok()
    });
    let interpreter_pid = pty::until(|| {
        std::fs::read_to_string(tty.home().join("interpreter-pid"))
            .ok()?
            .strip_suffix('\n')?
            .parse::<libc::pid_t>()
            .ok()
    });
    for signal in [
        libc::SIGINT,
        libc::SIGQUIT,
        libc::SIGTERM,
        libc::SIGTTIN,
        libc::SIGTTOU,
        libc::SIGTSTP,
    ] {
        assert_eq!(unsafe { libc::kill(interpreter_pid, signal) }, 0);
    }
    assert_eq!(unsafe { libc::kill(child_pid, libc::SIGTERM) }, 0);
    tty.expect(&format!("\r\nforeground:{}\r\n", 128 + libc::SIGTERM));
    tty.expect("signal-policy> ");
    tty.send("trap 'printf \"term-trap\\n\"' TERM\n");
    tty.expect("signal-policy> ");
    assert_eq!(unsafe { libc::kill(pid, libc::SIGTERM) }, 0);
    tty.expect("term-trap\r\n");
    tty.expect("signal-policy> ");
    tty.finish();
}

#[test]
fn notify_does_not_report_completion_asynchronously_without_monitor() {
    let mut tty = Terminal::start("unmonitored> ", &[("TERM", "dumb")], |_| {});
    tty.expect("unmonitored> ");
    tty.send("set -o notify; set +o monitor; /bin/sleep 0.1 & pid=$!; /bin/sleep 0.4; printf 'foreground-finished\\n'\n");
    let before = tty.expect("\r\nforeground-finished\r\n");
    assert!(!before.contains("Done /bin/sleep"), "{before:?}");
    tty.expect("Done /bin/sleep 0.1");
    tty.expect("unmonitored> ");
    tty.send("wait \"$pid\"; printf 'wait:%s\\n' \"$?\"\n");
    tty.expect("\r\nwait:0\r\n");
    tty.expect("unmonitored> ");
    tty.finish();
}

#[test]
fn bg_defaults_to_the_latest_suspended_job_and_requires_monitoring() {
    let mut tty = Terminal::start("default-bg> ", &[], |home| {
        executable(&home.join("pause"), "kill -s STOP \"$$\"\nexit \"$1\"\n");
    });
    tty.expect("default-bg> ");
    for status in [7, 9] {
        tty.send(&format!("./pause {status}\n"));
        tty.expect(" Stopped (");
        tty.expect("default-bg> ");
    }
    tty.send("set +m; bg %2 > disabled-out 2> disabled-err; printf 'disabled:%s\\n' \"$?\"; jobs %2 > still-stopped; set -m\n");
    tty.expect("\r\ndisabled:1\r\n");
    tty.expect("default-bg> ");
    tty.send("bg > newest; wait %2; printf 'newest:%s\\n' \"$?\"; bg > oldest; wait %1; printf 'oldest:%s\\n' \"$?\"\n");
    tty.expect("\r\nnewest:9\r\noldest:7\r\n");
    tty.expect("default-bg> ");
    tty.send("/bin/sleep 30 & pid=$!; bg %3 > running; printf 'running:%s\\n' \"$?\"; bg > empty-out 2> empty-err; printf 'empty:%s\\n' \"$?\"; kill \"$pid\"; wait \"$pid\"\n");
    tty.expect("running:0\r\nempty:1\r\n");
    tty.expect("default-bg> ");
    let read = |name| std::fs::read_to_string(tty.home().join(name)).unwrap();
    assert_eq!(read("disabled-out"), "");
    assert_eq!(
        read("disabled-err"),
        "zledsh: bg: job control is disabled\n"
    );
    assert!(read("still-stopped").contains("Stopped"));
    assert_eq!(read("newest"), "[2] ./pause 9\n");
    assert_eq!(read("oldest"), "[1] ./pause 7\n");
    assert_eq!(read("running"), "");
    assert_eq!(read("empty-out"), "");
    assert_eq!(read("empty-err"), "zledsh: bg: no suspended job\n");
    tty.finish();
}

#[test]
fn fg_restores_job_modes_and_separates_announcement_from_errors() {
    let mut tty = Terminal::start("fg-modes> ", &[("TERM", "dumb")], |home| {
        executable(
            &home.join("pause"),
            "stty -echo; stty -g > stopped-mode\nkill -s STOP \"$$\"\nstty -g > resumed-mode\nstty echo\nexit 23\n",
        );
    });
    tty.expect("fg-modes> ");
    tty.send("stty -g > shell-mode; ./pause\n");
    tty.expect(" Stopped (");
    tty.expect("fg-modes> ");
    tty.send("stty -g > prompt-mode; set +m; fg %1 > disabled-out 2> disabled-err; printf 'disabled:%s\\n' \"$?\"; set -m; jobs %1 > still-stopped\n");
    tty.expect("\r\ndisabled:1\r\n");
    tty.expect("fg-modes> ");
    tty.send("fg %99 > missing-out 2> missing-err; printf 'missing:%s\\n' \"$?\"; fg -- %1 > announced 2> fg-err; printf 'job:%s\\n' \"$?\"; stty -g > final-mode\n");
    tty.expect("\r\nmissing:1\r\njob:23\r\n");
    tty.expect("fg-modes> ");
    let read = |name| std::fs::read_to_string(tty.home().join(name)).unwrap();
    assert_eq!(read("prompt-mode"), read("shell-mode"));
    assert_ne!(read("stopped-mode"), read("shell-mode"));
    assert_eq!(read("resumed-mode"), read("stopped-mode"));
    assert_eq!(read("final-mode"), read("shell-mode"));
    assert!(read("still-stopped").contains("Stopped"));
    assert_eq!(read("disabled-out"), "");
    assert_eq!(
        read("disabled-err"),
        "zledsh: fg: job control is disabled\n"
    );
    assert_eq!(read("missing-out"), "");
    assert_eq!(read("missing-err"), "zledsh: fg: no matching job\n");
    assert_eq!(read("announced"), "./pause\n");
    assert_eq!(read("fg-err"), "");
    tty.finish();
}

#[test]
fn up_job_utilities_select_native_prefix_and_substring() {
    let mut tty = Terminal::start("native-job> ", &[("LC_ALL", "C")], |home| {
        executable(&home.join("hold"), "kill -STOP \"$$\"; exit 23\n");
    });
    tty.expect("native-job> ");
    tty.send_bytes(b"./hold \xff\n");
    tty.expect("Stopped");
    tty.expect("native-job> ");
    tty.send_bytes(b"jobs -p -- \"%./hold \xff\" > prefix; jobs -p '%?\xff' > substring\n");
    tty.expect("native-job> ");
    let prefix = std::fs::read_to_string(tty.home().join("prefix")).unwrap();
    assert!(prefix.trim().parse::<u32>().is_ok());
    assert_eq!(
        std::fs::read_to_string(tty.home().join("substring")).unwrap(),
        prefix
    );
    tty.send_bytes(b"bg '%?\xff'; printf 'bg-status:%s\\n' \"$?\"; wait %1\n");
    tty.expect("\r\nbg-status:0\r\n");
    tty.expect("native-job> ");
    tty.send_bytes(b"./hold \xff\n");
    tty.expect("Stopped");
    tty.expect("native-job> ");
    tty.send_bytes(b"fg -- \"%./hold \xff\"; printf 'fg-status:%s\\n' \"$?\"\n");
    tty.expect("\r\nfg-status:23\r\n");
    tty.expect("native-job> ");
    tty.finish();
}
