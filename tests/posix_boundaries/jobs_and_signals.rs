use super::*;

#[test]
fn exec_replaces_name_argument_vector_and_wait_status() {
    use std::os::unix::{fs::symlink, process::ExitStatusExt};
    let home = tempfile::tempdir().unwrap();
    symlink(std::env::current_exe().unwrap(), home.path().join("probe")).unwrap();
    let output = shell(home.path())
        .args(["-c", "PATH=.; probe invocation_probe --exact --nocapture 'two words' ''; ./probe invocation_probe --exact --nocapture direct"])
        .env("ZLEDSH_BOUNDARY_PROBE", "arguments")
        .output().unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<_> = text
        .lines()
        .filter(|line| line.starts_with("probe-"))
        .collect();
    assert_eq!(
        lines,
        [
            "probe-name:<probe>",
            "probe-arg:<two words>",
            "probe-arg:<>",
            "probe-name:<./probe>",
            "probe-arg:<direct>"
        ]
    );
    let output = shell(home.path())
        .args(["-c", "exec ./probe invocation_probe --exact --quiet"])
        .env("ZLEDSH_BOUNDARY_PROBE", "signal")
        .output()
        .unwrap();
    assert_eq!(output.status.signal(), Some(libc::SIGTERM), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
}

#[test]
fn last_status_reports_initial_pipeline_async_and_trap_results() {
    let home = tempfile::tempdir().unwrap();
    check(
        home.path(),
        r#"printf 'initial:%s\n' "$?"
(exit 9) | (exit 11); printf 'pipeline:%s\n' "$?"
(exit 13) && : &
printf 'async:%s\n' "$?"
wait "$!"; printf 'wait:%s\n' "$?"
trap 'printf "trap:%s\n" "$?"; true' EXIT
(exit 0)"#,
        "initial:0\npipeline:11\nasync:0\nwait:13\ntrap:0\n",
    );
}

#[test]
fn wait_process_ids_are_not_known_in_a_subshell() {
    let home = tempfile::tempdir().unwrap();
    check(
        home.path(),
        r#"(exit 19) & pid=$!
(wait "$pid"); printf 'child:%s\n' "$?"
wait "$pid"; printf 'parent:%s\n' "$?""#,
        "child:127\nparent:19\n",
    );
}

#[test]
fn status_from_a_signaled_utility_differs_from_its_signal_number() {
    let home = tempfile::tempdir().unwrap();
    let output = shell(home.path())
        .env("ZLEDSH_BOUNDARY_PROBE", "signal")
        .args([
            "-c",
            r#""$1" invocation_probe --exact --quiet >/dev/null
printf '%s\n' "$?""#,
            "fixture",
        ])
        .arg(std::env::current_exe().unwrap())
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        format!("{}\n", 128 + libc::SIGTERM)
    );
}

#[test]
fn trap_rejects_unrecognized_and_uncatchable_conditions_and_can_replace_actions() {
    let home = tempfile::tempdir().unwrap();
    check(
        home.path(),
        r#"trap 'printf wrong' USR1
trap 'printf replaced' USR1
kill -s USR1 "$$"
printf '\n'"#,
        "replaced\n",
    );
    for condition in ["KILL", "STOP", "ZLEDSH_NO_SUCH_SIGNAL"] {
        let out = shell(home.path())
            .args(["-c", &format!("command trap '' {condition}")])
            .output()
            .unwrap();
        assert!(!out.status.success(), "{condition}: {out:?}");
        assert!(out.stdout.is_empty(), "{condition}: {out:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains(condition),
            "{out:?}"
        );
    }
}

#[test]
fn pipeline_waits_for_an_earlier_stage_before_reporting_completion() {
    let home = tempfile::tempdir().unwrap();
    check(
        home.path(),
        "{ /bin/sleep 0.1; printf left > marker; } | :; /bin/cat marker",
        "left",
    );
}

#[test]
fn asynchronous_and_or_lists_do_not_wait_before_starting_the_next_list() {
    let home = tempfile::tempdir().unwrap();
    check(
        home.path(),
        r#"
true && {
    for retry in 1 2 3 4 5 6 7 8 9 10; do
        if [ -f release ]; then exit 17; fi
        /bin/sleep 0.1
    done
    exit 99
} &
printf 'launch:%s\n' "$?"
first=$!
false || { : > release; exit 9; } &
second=$!
[ "$first" != "$second" ] || exit 98
wait "$second"
printf 'second:%s\n' "$?"
wait "$first"
printf 'first:%s\n' "$?"
"#,
        "launch:0\nsecond:9\nfirst:17\n",
    );
}

#[test]
fn trap_numeric_conditions_follow_xsi_mapping_and_invalid_conditions_warn() {
    use std::os::unix::process::CommandExt;

    let home = tempfile::tempdir().unwrap();
    let mut command = shell(home.path());
    // Some test launchers ignore terminal signals. Noninteractive shells
    // correctly preserve those ignores, so set a known entry disposition.
    unsafe {
        command.pre_exec(|| {
            for signal in [
                libc::SIGHUP,
                libc::SIGINT,
                libc::SIGQUIT,
                libc::SIGABRT,
                libc::SIGALRM,
                libc::SIGTERM,
            ] {
                if libc::signal(signal, libc::SIG_DFL) == libc::SIG_ERR {
                    return Err(std::io::Error::last_os_error());
                }
            }
            Ok(())
        });
    }
    let output = command
        .args([
            "-c",
            r#"trap 1 2 3 6 9 14 15 || exit 90
for condition in 1 2 3 6 9 14 15; do
    trap -p "$condition" || exit 91
done
trap - 999
printf 'numeric:%s\n' "$?"
trap -p NOT_A_SIGNAL
printf 'named:%s\n' "$?""#,
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(
        output.stdout,
        b"trap -- '-' HUP\ntrap -- '-' INT\ntrap -- '-' QUIT\ntrap -- '-' ABRT\ntrap -- '-' KILL\ntrap -- '-' ALRM\ntrap -- '-' TERM\nnumeric:2\nnamed:2\n"
    );
    assert_eq!(
        output.stderr,
        b"zledsh: trap: unknown or unsupported condition: 999\nzledsh: trap: unknown or unsupported condition: NOT_A_SIGNAL\n"
    );
}

#[test]
fn exit_operands_in_the_byte_range_produce_normal_wait_statuses() {
    let home = tempfile::tempdir().unwrap();
    for status in [0, 255] {
        let source = format!("exit {status}; printf wrong");
        let output = shell(home.path()).args(["-c", &source]).output().unwrap();
        assert_eq!(output.status.code(), Some(status), "{output:?}");
        assert!(
            output.stdout.is_empty() && output.stderr.is_empty(),
            "{output:?}"
        );
    }
    // Signal-derived statuses in zledsh are 128+signal, within the range
    // where an explicit `exit` operand still requires a normal wait status.
    let output = shell(home.path())
        .env("ZLEDSH_BOUNDARY_PROBE", "signal")
        .args([
            "-c",
            r#""$1" invocation_probe --exact --quiet >/dev/null; exit "$?""#,
            "fixture",
        ])
        .arg(std::env::current_exe().unwrap())
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(128 + libc::SIGTERM),
        "{output:?}"
    );
    assert!(
        output.stdout.is_empty() && output.stderr.is_empty(),
        "{output:?}"
    );
}

#[test]
fn kill_is_intrinsic_and_can_signal_its_own_background_jobs() {
    let home = tempfile::tempdir().unwrap();
    let output = shell(home.path())
        .args([
            "-c",
            r#"PATH=/does/not/exist
/bin/sleep 15 &
child=$!
kill -s 0 "$child" || exit 91
kill -0 -- "-$child" || exit 92
kill -s 0 %1 || exit 93
(kill -s 0 %1) 2>/dev/null && exit 94
kill -s TeRm invalid %1
/usr/bin/printf 'multiple:%s\n' "$?"
wait "$child"
kill -l "$?"
/bin/sleep 15 &
child=$!
kill "$child" || exit 95
wait "$child"
kill -l "$?"
kill -l 15
kill -l"#,
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    let names = stdout
        .strip_prefix("multiple:1\nTERM\nTERM\nTERM\n")
        .unwrap();
    assert!(names.ends_with('\n'), "{names:?}");
    for name in [
        "HUP", "INT", "QUIT", "ABRT", "KILL", "ALRM", "TERM", "STOP", "WINCH",
    ] {
        assert!(
            names.split_whitespace().any(|entry| entry == name),
            "{names:?}"
        );
    }
    assert_eq!(
        output.stderr,
        b"zledsh: kill: invalid: invalid process ID\n"
    );
}

// POSIX.1-2024 trap: use the inherited listing before the first change,
// without keeping the parent's caught action active in the subshell.

#[test]
fn trap_substitutions_list_inherited_actions_until_the_first_change() {
    let home = tempfile::tempdir().unwrap();
    check(
        home.path(),
        r#"
trap 'printf parent-exit' EXIT
printf '<%s>\n' "$(trap -p EXIT)" "$( :; trap -p EXIT )" "$(trap - EXIT; trap -p EXIT)"
"#,
        "<trap -- 'printf parent-exit' EXIT>\n<trap -- 'printf parent-exit' EXIT>\n<trap -- '-' EXIT>\nparent-exit",
    );
}

// POSIX.1-2024 §2.10.2 rules 4–6 distinguish words and names from
// the reserved tokens that delimit for and case productions.

#[test]
fn asynchronous_list_outlives_the_shell_without_delaying_exit() {
    use std::time::{Duration, Instant};
    let home = tempfile::tempdir().unwrap();
    let out = shell(home.path())
        .args([
            "-c",
            "{ /bin/sleep 0.2; printf reached > finished; } >/dev/null 2>&1 & exit 7",
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(7), "{out:?}");
    assert!(out.stdout.is_empty() && out.stderr.is_empty(), "{out:?}");
    let deadline = Instant::now() + Duration::from_secs(4);
    while Instant::now() < deadline {
        if fs::read(home.path().join("finished")).is_ok_and(|bytes| bytes == b"reached") {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("asynchronous command did not finish after shell exit");
}

#[test]
fn monitor_controls_initial_async_stdin_for_pipelines_and_lists() {
    let home = tempfile::tempdir().unwrap();
    fs::write(home.path().join("input"), b"input\n").unwrap();
    for (flag, expected) in [("-m", b"input\n".as_slice()), ("+m", b"".as_slice())] {
        for list in [
            "/bin/cat > captured & wait \"$!\"",
            "true && /bin/cat > captured & wait \"$!\"",
        ] {
            let out = shell(home.path())
                .args([flag, "-c", list])
                .stdin(fs::File::open(home.path().join("input")).unwrap())
                .output()
                .unwrap();
            assert_eq!(out.status.code(), Some(0), "{flag} {list}: {out:?}");
            assert!(out.stdout.is_empty() && out.stderr.is_empty(), "{out:?}");
            assert_eq!(fs::read(home.path().join("captured")).unwrap(), expected);
        }
    }
    check(
        home.path(),
        r#"value=$(exit 9 & wait "$!"; printf '%s' "$?"); printf '%s' "$value""#,
        "9",
    );
}

#[test]
fn pipeline_substitution_and_async_workers_copy_independent_shell_state() {
    let home = tempfile::tempdir().unwrap();
    check(
        home.path(),
        r#"
value=live; set -f; set -- outer
probe() { printf '%s:%s:%s\n' "$value" "$1" "$-"; value=changed; set +f; }
alias probe_alias=probe
printf 'substitution:<%s>\n' "$(probe_alias capture)"
probe_alias pipe | /bin/cat
probe_alias async > async-result & wait "$!"
/bin/cat async-result
printf 'parent:%s:%s:%s\n' "$value" "$1" "$-"
"#,
        "substitution:<live:capture:f>\nlive:pipe:f\nlive:async:f\nparent:live:outer:f\n",
    );
}

#[test]
fn kill_resolves_job_selectors_only_in_the_live_job_table() {
    let home = tempfile::tempdir().unwrap();
    for name in ["alpha-task", "beta-task"] {
        std::os::unix::fs::symlink("/bin/sleep", home.path().join(name)).unwrap();
    }
    check(
        home.path(),
        r#"
set +m
./alpha-task 15 & first=$!
./beta-task 15 & second=$!
command kill -s 0 %1 %- %% %+ %./alpha '%?beta' || exit 91
if kill -s 0 '%?task' 2>/dev/null; then exit 92; fi
if kill -s 0 %./missing 2>/dev/null; then exit 93; fi
if (kill -s 0 '%?beta') 2>/dev/null; then exit 94; fi
command kill -s TERM %./alpha || exit 95
wait "$first"; kill -l "$?"
if kill -s 0 %1 2>/dev/null; then exit 96; fi
kill -s 0 "$second" || exit 97
kill -s TERM '%?beta' || exit 98
wait "$second"; kill -l "$?"
"#,
        "TERM\nTERM\n",
    );
}

#[test]
fn wait_retains_background_job_ids_and_consumes_both_handles() {
    let home = tempfile::tempdir().unwrap();
    check(
        home.path(),
        r#"
set +m
(exit 11) &
(exit 23) & second=$!
wait %1; printf 'unsaved:%s\n' "$?"
wait %2; printf 'number:%s\n' "$?"
wait "$second"; printf 'consumed-pid:%s\n' "$?"
(exit 31) & third=$!
wait "$third"; printf 'pid:%s\n' "$?"
wait %3; printf 'consumed-job:%s\n' "$?"
(exit 41) & fourth=$!
(exit 51) & fifth=$!
wait; printf 'all:%s\n' "$?"
wait "$fourth"; printf 'cleared-pid:%s\n' "$?"
wait %5; printf 'cleared-job:%s\n' "$?"
"#,
        "unsaved:11\nnumber:23\nconsumed-pid:127\npid:31\nconsumed-job:127\nall:0\ncleared-pid:127\ncleared-job:127\n",
    );
}

#[test]
fn wait_named_jobs_are_local_to_the_owning_shell_environment() {
    let home = tempfile::tempdir().unwrap();
    check(
        home.path(),
        r#"
set +m
alpha_task() { return 17; }
beta_task() { return 29; }
alpha_task shared & first=$!
beta_task shared & second=$!
(wait %alpha_task); printf 'subshell:%s\n' "$?"
printf 'substitution:%s\n' "$(wait '%?beta'; printf '%s' "$?")"
(wait %1; printf 'async:%s\n' "$?") & observer=$!
wait "$observer" || exit 90
if wait '%?shared' 2>/dev/null; then exit 91; fi
wait %missing; printf 'missing:%s\n' "$?"
command wait %alpha; printf 'prefix:%s\n' "$?"
wait '%?beta'; printf 'substring:%s\n' "$?"
wait "$first"; printf 'consumed-first:%s\n' "$?"
wait "$second"; printf 'consumed-second:%s\n' "$?"
"#,
        "subshell:127\nsubstitution:127\nasync:127\nmissing:127\nprefix:17\nsubstring:29\nconsumed-first:127\nconsumed-second:127\n",
    );
}

#[test]
fn job_id_substring_preserves_trailing_nonblank_whitespace_in_command() {
    let home = tempfile::tempdir().unwrap();
    check(
        home.path(),
        "run_task() { return 19; }\nrun_task marker\u{000b} &\nwait $'%?marker\\v'; printf '%s\\n' \"$?\"\n",
        "19\n",
    );
}

#[test]
fn jobs_lists_local_jobs_without_monitoring_but_does_not_inherit_them() {
    let home = tempfile::tempdir().unwrap();
    check(
        home.path(),
        r#"
set -e
set +m
/bin/sleep 30 & pid=$!
jobs > local
jobs -p %1 > selected
[ "$(/bin/cat selected)" = "$pid" ]
(jobs > subshell)
jobs | /bin/cat > pipeline
[ ! -s subshell ] && [ ! -s pipeline ] || exit 91
kill "$pid"
wait "$pid" || :
/bin/cat local
"#,
        "[1] + Running /bin/sleep 30\n",
    );
}

#[test]
fn kill_lists_native_signal_names_and_translates_every_listed_signal_number() {
    let home = tempfile::tempdir().unwrap();
    let mut signals = vec![
        ("ABRT", libc::SIGABRT),
        ("ALRM", libc::SIGALRM),
        ("BUS", libc::SIGBUS),
        ("CHLD", libc::SIGCHLD),
        ("CONT", libc::SIGCONT),
        ("FPE", libc::SIGFPE),
        ("HUP", libc::SIGHUP),
        ("ILL", libc::SIGILL),
        ("INT", libc::SIGINT),
        ("KILL", libc::SIGKILL),
        ("PIPE", libc::SIGPIPE),
        ("POLL", libc::SIGIO),
        ("PROF", libc::SIGPROF),
        ("QUIT", libc::SIGQUIT),
        ("SEGV", libc::SIGSEGV),
        ("STOP", libc::SIGSTOP),
        ("SYS", libc::SIGSYS),
        ("TERM", libc::SIGTERM),
        ("TRAP", libc::SIGTRAP),
        ("TSTP", libc::SIGTSTP),
        ("TTIN", libc::SIGTTIN),
        ("TTOU", libc::SIGTTOU),
        ("URG", libc::SIGURG),
        ("USR1", libc::SIGUSR1),
        ("USR2", libc::SIGUSR2),
        ("VTALRM", libc::SIGVTALRM),
        ("WINCH", libc::SIGWINCH),
        ("XCPU", libc::SIGXCPU),
        ("XFSZ", libc::SIGXFSZ),
    ];
    #[cfg(target_os = "macos")]
    signals.extend([("EMT", libc::SIGEMT), ("INFO", libc::SIGINFO)]);
    #[cfg(target_os = "linux")]
    signals.push(("PWR", libc::SIGPWR));
    #[cfg(all(
        target_os = "linux",
        any(
            target_arch = "x86",
            target_arch = "x86_64",
            target_arch = "arm",
            target_arch = "aarch64"
        )
    ))]
    signals.push(("STKFLT", libc::SIGSTKFLT));
    let signals: Vec<_> = signals
        .into_iter()
        .map(|(name, n)| (name.to_owned(), n))
        .collect();
    #[cfg(target_os = "linux")]
    let signals = {
        let mut signals = signals;
        let (min, max) = (libc::SIGRTMIN(), libc::SIGRTMAX());
        signals.push(("RTMIN".into(), min));
        signals.extend((min + 1..max).map(|n| (format!("RTMIN+{}", n - min), n)));
        signals.push(("RTMAX".into(), max));
        signals
    };

    let output = shell(home.path()).args(["-c", "kill -l"]).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    let listing = std::str::from_utf8(&output.stdout).unwrap();
    let mut actual: Vec<_> = listing
        .strip_suffix('\n')
        .unwrap()
        .split([' ', '\n'])
        .collect();
    assert!(
        actual
            .iter()
            .all(|entry| !entry.is_empty() && !entry.starts_with("SIG"))
    );
    actual.sort_unstable();
    let mut expected: Vec<_> = signals
        .iter()
        .map(|(name, _)| name.as_str())
        .chain(["IO"])
        .collect();
    expected.sort_unstable();
    assert_eq!(actual, expected);

    let mut source = String::new();
    let mut expected = String::new();
    for (name, number) in signals {
        source.push_str(&format!("kill -l -- {number} || exit 91\n"));
        expected.push_str(&format!("{name}\n"));
    }
    check(home.path(), &source, &expected);
}

#[test]
fn kill_listing_errors_do_not_write_signal_names() {
    let home = tempfile::tempdir().unwrap();
    for source in ["kill -l 15 2", "kill -l >&-"] {
        let output = shell(home.path()).args(["-c", source]).output().unwrap();
        assert!(!output.status.success(), "{output:?}");
        assert!(output.stdout.is_empty(), "{output:?}");
        assert!(output.stderr.starts_with(b"zledsh: kill: "), "{output:?}");
    }
}

// §§2.8.2 and 2.13: command substitution collects the status of its own
// environment while the invoking shell retains its positional parameters.
#[test]
fn assignment_reports_substitution_status_without_leaking_positionals() {
    let home = tempfile::tempdir().unwrap();
    check(
        home.path(),
        r#"
set -- parent
value=$(set -- child; printf '%s' "$1"; exit 17)
printf '%s:%s:%s\n' "$?" "$value" "$1"
"#,
        "17:child:parent\n",
    );
}
