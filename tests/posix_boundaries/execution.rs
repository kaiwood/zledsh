use super::*;

#[test]
fn path_entries_use_current_relative_and_default_lookup() {
    use std::os::unix::fs::symlink;
    let home = tempfile::tempdir().unwrap();
    fs::create_dir(home.path().join("tools")).unwrap();
    symlink("/bin/echo", home.path().join("probe")).unwrap();
    symlink("/bin/echo", home.path().join("tools/other")).unwrap();
    check(
        home.path(),
        "PATH=missing:; probe current; PATH=tools; other relative; PATH=missing; ./probe explicit; unset PATH; env | /usr/bin/grep '^HOME='",
        &format!(
            "current\nrelative\nexplicit\nHOME={}\n",
            home.path().display()
        ),
    );
}

#[test]
fn exec_errors_distinguish_missing_and_nonexecutable_programs() {
    let home = tempfile::tempdir().unwrap();
    fs::write(home.path().join("blocked"), b"not executable\n").unwrap();
    for (name, status) in [("./missing", 127), ("./blocked", 126)] {
        let output = shell(home.path())
            .args(["-c", &format!("exec {name}; printf unexpected")])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(status), "{output:?}");
        assert!(output.stdout.is_empty(), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).starts_with(&format!("zledsh: exec: {name}:")),
            "{output:?}"
        );
    }
}

#[test]
fn closed_duplication_sources_fail_without_running_the_utility() {
    let home = tempfile::tempdir().unwrap();
    let output = shell(home.path())
        .args([
            "-c",
            r#"printf unexpected 7<&- <&7; printf 'input:%s\n' "$?"
printf unexpected 8>&- >&8; printf 'output:%s\n' "$?"
false; printf 'utility:%s\n' "$?"
"#,
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"input:1\noutput:1\nutility:1\n");
    assert_eq!(
        output.stderr,
        b"zledsh: 7: bad file descriptor\nzledsh: 8: bad file descriptor\n"
    );
}

#[test]
fn inherited_exported_values_are_updated_but_invalid_names_are_not_shell_names() {
    let home = tempfile::tempdir().unwrap();
    let output = shell(home.path())
        .env("INHERITED", "old")
        .env("not-a-name", "data")
        .env("PROBE", std::env::current_exe().unwrap())
        .args([
            "-c",
            r#"INHERITED=changed; local_only=private
/usr/bin/printenv INHERITED
ZLEDSH_BOUNDARY_PROBE=environment "$PROBE" invocation_probe --exact --nocapture
/usr/bin/printenv local_only || printf 'not exported\n'
set | /usr/bin/grep '^not-a-name=' || :
"#,
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{output:?}"
    );
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(
        text.starts_with("changed\n") && text.ends_with("not exported\n"),
        "{text}"
    );
    assert!(
        text.lines().any(|line| line == "probe-env:<data>"),
        "{text}"
    );
}

#[test]
fn invocation_plus_and_minus_options_update_flags_and_pipeline_status() {
    let home = tempfile::tempdir().unwrap();
    let output = shell(home.path())
        .args([
            "-Cfu",
            "+fu",
            "-o",
            "pipefail",
            "+o",
            "pipefail",
            "-c",
            "printf '%s\\n' \"$-\"; false | true",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{output:?}"
    );
    assert_eq!(output.stdout, b"C\n");
}

#[test]
fn cdpath_entries_and_last_mode_are_observable() {
    use std::os::unix::fs::symlink;
    let home = tempfile::tempdir().unwrap();
    let root = home.path().canonicalize().unwrap();
    for dir in ["target", "relative/target", "absolute/target", "real/child"] {
        fs::create_dir_all(root.join(dir)).unwrap();
    }
    symlink("real/child", root.join("link")).unwrap();
    check(
        &root,
        r#"CDPATH=":relative:$HOME/absolute"; cd target; printf 'local:%s\n' "$PWD"
cd "$HOME"; CDPATH="missing:relative:$HOME/absolute"; cd target
cd "$HOME"; CDPATH="missing:$HOME/absolute:relative"; cd target
cd "$HOME"; unset CDPATH; cd -LP link; printf 'physical:%s\n' "$PWD"
cd "$HOME"; cd -PL link; printf 'logical:%s\n' "$PWD""#,
        &format!(
            "local:{0}/target\n{0}/relative/target\n{0}/absolute/target\nphysical:{0}/real/child\nlogical:{0}/link\n",
            root.display()
        ),
    );
}

#[test]
fn cd_physical_require_pwd_reports_failed_changes_with_status_above_one() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().canonicalize().unwrap();
    for (options, status) in [("-P -e", 2), ("-P -e -L", 1), ("-P", 1)] {
        let output = shell(&root)
            .args([
                "-c",
                &format!(r#"cd {options} ./absent; status=$?; pwd -P; exit "$status""#),
            ])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(status), "{options}: {output:?}");
        assert_eq!(output.stdout, format!("{}\n", root.display()).as_bytes());
        assert!(
            output.stderr.starts_with(b"zledsh: cd: ./absent:"),
            "{output:?}"
        );
    }
}

#[test]
fn command_v_lists_each_category_and_query_failure_is_not_execution() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().canonicalize().unwrap();
    std::os::unix::fs::symlink("/bin/echo", root.join("probe")).unwrap();
    check(
        &root,
        r#"alias a='printf unexpected'
f() { printf unexpected; }
command -v a f : printf if ./probe
command -v zledsh_never_exists || printf 'query:%s\n' "$?"
command zledsh_never_exists 2>/dev/null || printf 'execute:%s\n' "$?""#,
        &format!(
            "alias a='printf unexpected'\nf\n:\n/usr/bin/printf\nif\n{}/probe\nquery:1\nexecute:127\n",
            root.display()
        ),
    );
}

#[test]
fn standard_search_path_applies_to_exec_without_changing_the_environment() {
    let home = tempfile::tempdir().unwrap();
    check(
        home.path(),
        "export PATH=/missing; command -p exec printenv PATH; printf unexpected",
        "/missing\n",
    );
}

#[test]
fn hash_remembers_paths_and_retries_stale_entries_including_in_workers() {
    use std::os::unix::fs::symlink;
    let home = tempfile::tempdir().unwrap();
    for dir in ["first", "second"] {
        fs::create_dir(home.path().join(dir)).unwrap();
    }
    symlink("/bin/echo", home.path().join("second/probe")).unwrap();
    let root = home.path().canonicalize().unwrap();
    check(
        &root,
        r#"PATH=first:second
hash probe print
/bin/ln -s /usr/bin/printf first/probe || exit 91
probe 'remembered\n'
hash
command -v probe
probe 'pipeline\n' | /bin/cat
/bin/rm second/probe || exit 92
probe 'recovered\n'
PATH=first:second
hash
hash probe
hash
hash -r
hash"#,
        &format!(
            "remembered\\n\n{0}/second/probe\n{0}/second/probe\npipeline\\n\nrecovered\n{0}/first/probe\n",
            root.display()
        ),
    );
}

#[test]
fn external_children_cannot_read_or_write_misdirected_standard_descriptors() {
    let home = tempfile::tempdir().unwrap();
    fs::write(home.path().join("input"), b"preserved\n").unwrap();
    // /bin/sh is a child-side probe, not a fallback for the shell under test.
    check(
        home.path(),
        r#"/bin/sh -c 'read value 2>/dev/null && exit 9; exit 0' 0>output
printf 'stdin:%s\n' "$?"
/bin/sh -c 'printf wrong && exit 9; exit 1' 1<input 2>/dev/null
printf 'stdout:%s\n' "$?"
/bin/sh -c '/bin/echo wrong >&2 && exit 9; exit 1' 2<input
printf 'stderr:%s\n' "$?"
/bin/sh -c 'read value 2>/dev/null && exit 9; exit 0' 0<&-
printf 'closed stdin:%s\n' "$?"
/bin/sh -c ':' 1>&- 2>&-
printf 'closed outputs:%s\n' "$?"
"#,
        "stdin:0\nstdout:1\nstderr:1\nclosed stdin:0\nclosed outputs:0\n",
    );
    assert_eq!(fs::read(home.path().join("input")).unwrap(), b"preserved\n");
    assert_eq!(fs::read(home.path().join("output")).unwrap(), b"");
}

#[test]
fn substitution_inherits_open_files_without_using_input_for_worker_state() {
    use std::io::Write;
    use std::process::Stdio;
    let home = tempfile::tempdir().unwrap();
    fs::write(home.path().join("file"), b"first\nsecond\n").unwrap();
    fs::write(home.path().join("local"), b"function input\n").unwrap();
    let mut child = shell(home.path())
        .args([
            "-c",
            r#"
read -r first
value=$(read -r line; printf '%s' "$line")
read -r last
printf 'pipe:%s:%s:%s\n' "$first" "$value" "$last"
exec 4<file 5>log
value=$(read -r one <&4; printf '%s' "$one"; printf '%s\n' worker >&5)
read -r two <&4
printf 'descriptor:%s:%s\n' "$value" "$two"
f() { printf 'local:%s\n' "$(read -r line; printf '%s' "$line"; printf '%s\n' routed >&2)"; }
f <local 2>errors
exec 0<&-
value=$(read -r cannot_read; printf '%s' "$?")
printf 'closed:%s\n' "$value"
"#,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"one\ntwo\nthree\n")
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert_eq!(
        out.stdout,
        b"pipe:one:two:three\ndescriptor:first:second\nlocal:function input\nclosed:2\n"
    );
    assert_eq!(
        out.stderr,
        b"zledsh: read: Bad file descriptor (os error 9)\n"
    );
    assert_eq!(fs::read(home.path().join("log")).unwrap(), b"worker\n");
    assert_eq!(fs::read(home.path().join("errors")).unwrap(), b"routed\n");
}

#[test]
fn subshells_copy_shell_state_but_isolate_changes_and_known_process_ids() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().canonicalize().unwrap();
    fs::create_dir(path.join("sub")).unwrap();
    check(
        &path,
        r#"
exec 4> log
value=parent; export visible=exported; set -- outer argument; set -f
umask 027
ulimit -S -f 32
child_limit=$(ulimit -S -f)
who() { printf 'function:%s\n' "$value"; }
alias alias_probe='printf "alias\n"'
trap 'printf "parent-exit\n"' EXIT
(exit 19) & parent_pid=$!
(
    cd sub; printf 'cwd:%s\n' "${PWD##*/}"
    printf 'args:%s:%s:%s\n' "$#" "$1" "$2"
    printf 'state:%s:%s:%s\n' "$(umask)" "$(ulimit -S -f)" "$-"
    who; alias_probe
    value=child; umask 077; ulimit -S -f 16; set +f; set -- child
    printf 'child-limit:%s\n' "$(ulimit -S -f)"
    printf 'descriptor\n' >&4
    wait "$parent_pid"; printf 'isolated-wait:%s\n' "$?"
)
printf 'parent:%s:%s:%s:%s\n' "$value" "$1" "$(umask)" "$-"
printf 'limit:%s:%s\n' "$child_limit" "$(ulimit -S -f)"
wait "$parent_pid"; printf 'parent-wait:%s\n' "$?"
/usr/bin/printenv visible
/usr/bin/printenv value || :
"#,
        "cwd:sub\nargs:2:outer:argument\nstate:0027:32:f\nfunction:parent\nalias\nchild-limit:16\nisolated-wait:127\nparent:parent:outer:0027:f\nlimit:32:32\nparent-wait:19\nexported\nparent-exit\n",
    );
    assert_eq!(fs::read(path.join("log")).unwrap(), b"descriptor\n");
}

#[test]
fn external_utility_inherits_process_state_and_exported_variables_only() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().canonicalize().unwrap();
    fs::create_dir(root.join("sub")).unwrap();
    let out = shell(&root).args(["-c", r#"
cd sub
umask 027
ulimit -S -f 32
hidden=private; export visible=exported
trap '' USR1
trap 'printf wrong' USR2
exec 4> log
transient=one "$1" -c 'printf "cwd:%s\n" "${PWD##*/}"; printf "vars:%s:%s:%s\n" "$visible" "$transient" "${hidden-unset}"; umask; ulimit -S -f; : > created; printf "inherited\n" >&4; kill -USR1 "$$"; printf "ignored\n"; kill -USR2 "$$"; printf wrong'
printf 'caught-reset:%s\n' "$?"
printf 'parent:%s:%s\n' "$hidden" "${transient-unset}"
"#, "outer"]).arg(shell_binary::path()).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert_eq!(out.stdout, format!("cwd:sub\nvars:exported:one:unset\n0027\n32\nignored\ncaught-reset:{}\nparent:private:unset\n", 128 + libc::SIGUSR2).as_bytes());
    assert!(out.stderr.is_empty(), "{out:?}");
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(
        fs::metadata(root.join("sub/created"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o640
    );
    assert_eq!(fs::read(root.join("sub/log")).unwrap(), b"inherited\n");
}

// §§2.7 and 2.9.1.3: opening and closing descriptors without a utility
// creates the file but does not persist the descriptor changes.
#[test]
fn commandless_redirects_create_output_without_changing_persistent_descriptors() {
    let home = tempfile::tempdir().unwrap();
    check(
        home.path(),
        r#"
exec 7>persistent
value=kept 7>temporary 7>&-
printf '%s' "$value" >&7
printf 'live:%s\n' "$value"
"#,
        "live:kept\n",
    );
    assert_eq!(fs::read(home.path().join("persistent")).unwrap(), b"kept");
    assert_eq!(fs::read(home.path().join("temporary")).unwrap(), b"");
}

// §2.9.2: pipeline-connected descriptors are assigned before command redirects.
#[test]
fn pipeline_stage_redirects_override_the_pipeline_descriptors() {
    let home = tempfile::tempdir().unwrap();
    fs::write(home.path().join("input"), b"file").unwrap();
    check(
        home.path(),
        "printf upstream >captured | cat; printf ignored | cat <input",
        "file",
    );
    assert_eq!(fs::read(home.path().join("captured")).unwrap(), b"upstream");
}

#[test]
fn hash_reports_a_missing_utility_without_adding_an_entry() {
    let home = tempfile::tempdir().unwrap();
    let output = shell(home.path())
        .args([
            "-c",
            "PATH=/missing; hash missing-utility; result=$?; hash; exit \"$result\"",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.code().is_some_and(|code| code > 0),
        "{output:?}"
    );
    assert!(output.stdout.is_empty(), "{output:?}");
    assert!(
        output.stderr.starts_with(b"zledsh: hash: missing-utility:"),
        "{output:?}"
    );
}

// XSH exec() may reject an argument vector above the host ARG_MAX. Build
// the value inside the shell so launching the fixture does not hit the limit.
#[test]
fn exec_argument_limit_reports_failure_without_stopping_the_shell() {
    let home = tempfile::tempdir().unwrap();
    let arg_max = usize::try_from(unsafe { libc::sysconf(libc::_SC_ARG_MAX) }).unwrap();
    let rounds = arg_max.next_power_of_two().trailing_zeros() + 1;
    let source = format!(
        "x=a; {} /usr/bin/true \"$x\"; result=$?; printf 'continued:%s' \"$result\"",
        "x=$x$x;".repeat(rounds as usize),
    );
    let output = shell(home.path()).args(["-c", &source]).output().unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(output.stdout, b"continued:126", "{output:?}");
    assert!(
        output.stderr.starts_with(b"zledsh: /usr/bin/true:"),
        "{output:?}"
    );
}
