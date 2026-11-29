use super::*;

#[test]
fn background_pipeline_waits_for_its_last_status() {
    let home = tempfile::tempdir().unwrap();
    let source = r#"/usr/bin/true | /usr/bin/false &
saved="$!"
printf '%s\n' launched
wait "$saved"
printf '%s\n' "$?"
"#;
    assert_output(
        shell(home.path()).args(["-c", source]).output().unwrap(),
        0,
        "launched\n1\n",
        "",
    );
}

// Shell Command Language 2.9.4.4: branch selection and exit status.

#[test]
fn asynchronous_and_or_lists_short_circuit_and_keep_wait_status() {
    let home = tempfile::tempdir().unwrap();
    let source = r#"
value=parent
false && printf wrong > skipped || { value=child; printf '%s' "$value" > result; (exit 17); } &
first=$!
true || printf wrong > skipped && (exit 9) &
second=$!
wait "$second"
printf '%s:' "$?"
wait "$first"
printf '%s:%s\n' "$?" "$value"
"#;
    assert_output(
        shell(home.path()).args(["-c", source]).output().unwrap(),
        0,
        "9:17:parent\n",
        "",
    );
    assert!(!home.path().join("skipped").exists());
    assert_eq!(fs::read(home.path().join("result")).unwrap(), b"child");
}

#[test]
fn return_in_a_signal_trap_keeps_explicit_or_pretrap_status() {
    let home = tempfile::tempdir().unwrap();
    let source = r#"f() { trap 'false; return' USR1; kill -s USR1 "$$"; printf unexpected; }
f; printf 'implicit:%s\n' "$?"
f() { trap 'true; return 7' USR1; kill -s USR1 "$$"; printf unexpected; }
f; printf 'explicit:%s\n' "$?"
"#;
    assert_output(
        shell(home.path()).args(["-c", source]).output().unwrap(),
        0,
        "implicit:0\nexplicit:7\n",
        "",
    );
}

#[test]
fn function_called_from_a_trap_uses_its_own_status_on_return() {
    let home = tempfile::tempdir().unwrap();
    let source = r#"inner() { false; return; }
trap 'inner; printf "inner:%s\n" "$?"' USR1
kill -s USR1 "$$"
printf 'outer:%s\n' "$?"
"#;
    assert_output(
        shell(home.path()).args(["-c", source]).output().unwrap(),
        0,
        "inner:1\nouter:0\n",
        "",
    );
}

#[test]
fn exit_without_operands_in_an_exit_trap_uses_the_pretrap_status() {
    let home = tempfile::tempdir().unwrap();
    assert_output(
        shell(home.path())
            .args([
                "-c",
                r#"trap 'printf once; true; exit; printf unexpected' EXIT; exit 19"#,
            ])
            .output()
            .unwrap(),
        19,
        "once",
        "",
    );
}

#[test]
fn exit_traps_run_in_the_final_environment_and_reset_in_workers() {
    let home = tempfile::tempdir().unwrap();
    let output = shell(home.path())
        .args([
            "-c",
            r#"
trap 'printf "outer:%s:%s\n" "$?" "$value"' EXIT
value=live
( exit 3 ); printf 'subshell:%s\n' "$?"
( trap 'printf "inner:%s\n" "$?"' 0; exit 4 ); printf 'subshell:%s\n' "$?"
printf 'capture=<%s>\n' "$(trap 'printf "capture:%s" "$?"' EXIT; exit 6)"
exit 7
"#,
        ])
        .output()
        .unwrap();
    assert_output(
        output,
        7,
        "subshell:3\ninner:4\nsubshell:4\ncapture=<capture:6>\nouter:7:live\n",
        "",
    );
}

#[test]
fn trap_listing_is_reusable_and_reset_restores_default() {
    let home = tempfile::tempdir().unwrap();
    let output = shell(home.path())
        .args([
            "-c",
            r#"
trap 'printf "%s" "a'\''b"' EXIT
saved=$(trap)
trap 0
trap -p EXIT
eval "$saved"
"#,
        ])
        .output()
        .unwrap();
    assert_output(output, 0, "trap -- '-' EXIT\na'b", "");
}

#[test]
fn returning_from_one_trap_does_not_drop_another_pending_trap() {
    let home = tempfile::tempdir().unwrap();
    let source = r#"f() {
    trap 'return 7' USR1
    trap 'printf "second\n"' USR2
    ZLEDSH_TRAP_TEST=two "$1" trap_signal_probe --exact >/dev/null
    printf unexpected
}
f "$1"
result=$?
printf 'returned:%s\n' "$result"
"#;
    let output = shell(home.path())
        .args(["-c", source, "fixture"])
        .arg(std::env::current_exe().unwrap())
        .output()
        .unwrap();
    assert_output(output, 0, "second\nreturned:7\n", "");
}

#[test]
fn trapped_signal_runs_after_foreground_completion_and_interrupts_wait() {
    let home = tempfile::tempdir().unwrap();
    let probe = std::env::current_exe().unwrap();
    let output = shell(home.path())
        .args([
            "-c",
            r#"
trap 'printf "signal:%s\n" "$?"; false' USR1
export ZLEDSH_TRAP_TEST=foreground
"$1" trap_signal_probe --exact --nocapture
printf 'after:%s\n' "$?"
export ZLEDSH_TRAP_TEST=wait
"$1" trap_signal_probe --exact > probe-output &
pid=$!
wait "$pid"
printf 'wait:%s\n' "$?"
wait "$pid"
printf 'reaped:%s\n' "$?"
"#,
            "name",
        ])
        .arg(probe)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    let interrupted = 128 + libc::SIGUSR1;
    assert!(
        stdout.ends_with(&format!(
            "signal:0\nafter:0\nsignal:{interrupted}\nwait:{interrupted}\nreaped:0\n"
        )),
        "{stdout}"
    );
    assert!(
        stdout.find("foreground finished").unwrap() < stdout.find("signal:0").unwrap(),
        "{stdout}"
    );
}

#[test]
fn ignored_signals_survive_subshells_and_cannot_be_reset_on_noninteractive_entry() {
    use std::os::unix::process::CommandExt;

    let home = tempfile::tempdir().unwrap();
    let mut command = shell(home.path());
    // Set an inherited disposition in the child only.
    unsafe {
        command.pre_exec(|| {
            if libc::signal(libc::SIGUSR1, libc::SIG_IGN) == libc::SIG_ERR {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let output = command
        .env("ZLEDSH_TRAP_TEST", "ignored")
        .args([
            "-c",
            r#"
trap 'printf unexpected' USR1
trap - USR1
trap -p USR1
( "$1" trap_signal_probe --exact > probe-output )
printf 'probe:%s\n' "$?"
"#,
            "name",
        ])
        .arg(std::env::current_exe().unwrap())
        .output()
        .unwrap();
    assert_output(output, 0, "trap -- '' USR1\nprobe:0\n", "");
}

#[test]
fn exit_trap_runs_on_stdin_eof_and_named_script_errors() {
    let home = tempfile::tempdir().unwrap();
    let script = home.path().join("input");
    fs::write(
        &script,
        b"trap 'printf \"exit:%s\\n\" \"$?\"' EXIT\nfalse\n",
    )
    .unwrap();
    let output = shell(home.path())
        .stdin(fs::File::open(&script).unwrap())
        .output()
        .unwrap();
    assert_output(output, 1, "exit:1\n", "");
    fs::write(
        &script,
        b"trap 'printf \"exit:%s\\n\" \"$?\"' EXIT\nif true\n",
    )
    .unwrap();
    let output = shell(home.path()).arg(&script).output().unwrap();
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert_eq!(output.stdout, b"exit:2\n");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("input:"),
        "{output:?}"
    );
}

#[test]
fn wait_without_operands_reaps_known_children_and_unknown_pid_is_127() {
    let home = tempfile::tempdir().unwrap();
    let source = r#"(printf complete >done; exit 7) &
pid=$!
wait
printf '%s:%s\n' "$?" "$(/bin/cat done)"
wait "$pid"
printf '%s\n' "$?"
"#;
    assert_output(
        shell(home.path()).args(["-c", source]).output().unwrap(),
        0,
        "0:complete\n127\n",
        "",
    );
}

#[test]
fn wait_collects_each_operand_and_returns_the_last_status() {
    let home = tempfile::tempdir().unwrap();
    let output = shell(home.path())
        .args([
            "-c",
            r#"
exit 17 & first=$!
exit 23 & second=$!
wait "$first" 0 "$second"
printf 'last=%s\n' "$?"
wait "$first" "$second"
printf 'consumed=%s\n' "$?"
exit 31 & third=$!
wait
printf 'all=%s\n' "$?"
wait "$third"
printf 'discarded=%s\n' "$?"
"#,
        ])
        .output()
        .unwrap();
    assert_output(
        output,
        0,
        "last=23\nconsumed=127\nall=0\ndiscarded=127\n",
        "",
    );
}

#[test]
fn wait_for_stopped_job_collects_exit_after_external_continue() {
    let home = tempfile::tempdir().unwrap();
    let worker = home.path().join("stop");
    fs::write(&worker, "kill -STOP \"$$\"\nexit 19\n").unwrap();
    let output = shell(home.path())
        .args([
            "-c",
            r#"
/bin/sh ./stop & pid=$!
# Wait until the foreground job table has observed the stop before resuming.
i=0
while [ "$i" -lt 50 ]; do
    jobs %1 > status
    /usr/bin/grep -q Stopped status && break
    i=$((i + 1))
    /bin/sleep 0.02
done
if [ "$i" -eq 50 ]; then /bin/kill -KILL "$pid"; exit 2; fi
(/bin/sleep 0.2; /bin/kill -CONT "$pid") &
wait "$pid"
printf 'exit=%s\n' "$?"
wait
"#,
        ])
        .output()
        .unwrap();
    assert_output(output, 0, "exit=19\n", "");
}

// POSIX.1-2024 2.2.1 and 2.10: names are classified after line joining.

#[test]
fn wait_n_selects_one_eligible_completion() {
    let home = tempfile::tempdir().unwrap();
    let output = shell(home.path())
        .args([
            "-c",
            r#"
exit 17 & first=$!
exit 23 & second=$!
wait -n "$second"
printf 'selected=%s\n' "$?"
wait -n "$second"
printf 'consumed=%s\n' "$?"
wait -n
printf 'remaining=%s\n' "$?"
wait -n
printf 'empty=%s\n' "$?"
"#,
        ])
        .output()
        .unwrap();
    assert_output(
        output,
        0,
        "selected=23\nconsumed=127\nremaining=17\nempty=127\n",
        "",
    );
}
