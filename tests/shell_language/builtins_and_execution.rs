use super::*;

#[test]
fn command_status_streams_arguments_and_side_effects() {
    let home = tempfile::tempdir().unwrap();
    fs::write(home.path().join(".zledshrc"), "PARITY_RC=loaded\n").unwrap();
    let source = r#"printf '<%s>\n' "$0" "$@"
printf 'diagnostic\n' >&2
printf '%s\n' "${PARITY_RC-unset}" > artifact
exit 17
"#;
    assert_output(
        shell(home.path())
            .args(["-c", source])
            .args(["named", "a b", "--"])
            .output()
            .unwrap(),
        17,
        "<named>\n<a b>\n<-->\n",
        "diagnostic\n",
    );
    assert_eq!(fs::read(home.path().join("artifact")).unwrap(), b"unset\n");
}

// Shell Command Language 2.6.2: null and unset tests differ.
// POSIX.1-2024 2.5.3: PPID is initialized by the shell, not the environment.

#[test]
fn parent_pid_is_initialized_and_inherited_by_subshells() {
    let home = tempfile::tempdir().unwrap();
    let pid = std::process::id();
    assert_output(
        shell(home.path())
            .env("PPID", "not-the-parent")
            .args(["-c", r#"printf '%s\n' "$PPID"; (printf '%s\n' "$PPID"); printf '%s\n' "$(printf '%s' "$PPID")""#])
            .output()
            .unwrap(),
        0,
        &format!("{pid}\n{pid}\n{pid}\n"),
        "",
    );
}

// POSIX.1-2024 2.5.2: native workers retain the invoked shell's PID.

#[test]
fn eval_joins_operands_and_returns_the_evaluated_status() {
    let home = tempfile::tempdir().unwrap();
    let source = r#"false; eval; printf '%s\n' "$?"
false; eval '' ''; printf '%s\n' "$?"
eval 'value=stored;' 'printf "<%s>\n"' '"$value";' '(exit 17)'
printf '%s:%s\n' "$?" "$value"
"#;
    assert_output(
        shell(home.path()).args(["-c", source]).output().unwrap(),
        0,
        "0\n0\n<stored>\n17:stored\n",
        "",
    );
}

#[test]
fn colon_expands_native_arguments_applies_redirects_and_returns_zero() {
    use std::os::unix::ffi::OsStrExt;
    let home = tempfile::tempdir().unwrap();
    let source = r#"false
: "${value:=assigned}" "$1" > created
printf '%s:%s\n' "$?" "$value"
"#;
    assert_output(
        shell(home.path())
            .args(["-c", source, "fixture"])
            .arg(std::ffi::OsStr::from_bytes(b"\xff"))
            .output()
            .unwrap(),
        0,
        "0:assigned\n",
        "",
    );
    assert_eq!(fs::read(home.path().join("created")).unwrap(), b"");
}

#[test]
fn command_p_uses_the_default_lookup_path_without_changing_path() {
    let home = tempfile::tempdir().unwrap();
    let source = r#"PATH=/no-such-zledsh-search-path
command -p env
command -pv env
command -v -p env
/usr/bin/printf '%s\n' "$PATH"
"#;
    let output = shell(home.path()).args(["-c", source]).output().unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(
        text.lines()
            .any(|line| line == "PATH=/no-such-zledsh-search-path")
    );
    assert!(
        text.lines()
            .filter(|line| *line == "/usr/bin/env" || *line == "/bin/env")
            .count()
            == 2
    );
    assert!(text.ends_with("/no-such-zledsh-search-path\n"));
}

#[test]
fn command_queries_identify_reserved_words_and_absolute_paths() {
    let home = tempfile::tempdir().unwrap();
    let source = r#"alias saved='printf not-run'
f() { printf unexpected; }
command -v if ./probe
command -V if saved f : printf ./probe
"#;
    let path = home.path().canonicalize().unwrap();
    fs::copy("/usr/bin/true", path.join("probe")).unwrap();
    let probe = path.join("probe");
    assert_output(
        shell(&path).args(["-c", source]).output().unwrap(),
        0,
        &format!(
            "if\n{}\nif is a reserved word\nsaved is an alias for 'printf not-run'\nf is a shell function\n: is a special builtin\nprintf is a shell builtin\n./probe is {}\n",
            probe.display(),
            probe.display()
        ),
        "",
    );
}

#[test]
fn direct_special_builtin_errors_exit_noninteractive_but_command_errors_do_not() {
    let home = tempfile::tempdir().unwrap();
    let error = "zledsh: export: expected a variable name or assignment\n";
    let direct = shell(home.path())
        .args([
            "-c",
            "export bad-name || printf unexpected; printf also-unexpected",
        ])
        .output()
        .unwrap();
    assert_output(direct, 2, "", error);
    let via_command = shell(home.path())
        .args([
            "-c",
            "command export bad-name || printf recovered; eval false; printf ':%s' \"$?\"",
        ])
        .output()
        .unwrap();
    assert_output(via_command, 0, "recovered:1", error);
    let interactive = shell(home.path())
        .args(["-ic", "export bad-name || printf recovered"])
        .output()
        .unwrap();
    assert_output(interactive, 0, "recovered", error);
}

#[test]
fn special_builtins_take_precedence_and_failed_redirection_prevents_assignment() {
    let home = tempfile::tempdir().unwrap();
    let output = shell(home.path())
        .args([
            "-c",
            r#"
export() { printf unexpected; }
export x=exported
/usr/bin/printenv x
( x=changed : > missing/file; printf unexpected ) || printf 'blocked\n'
command : > missing/file || printf 'recovered\n'
printf '%s\n' "$x"
"#,
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(output.stdout, b"exported\nblocked\nrecovered\nexported\n");
    let error = String::from_utf8(output.stderr).unwrap();
    assert_eq!(error.lines().count(), 2, "{error}");
    assert!(
        error
            .lines()
            .all(|line| line.starts_with("zledsh: missing/file:")),
        "{error}"
    );
}

#[test]
fn times_reports_shell_and_child_cpu_times() {
    let home = tempfile::tempdir().unwrap();
    let output = shell(home.path())
        .args(["-c", "/usr/bin/true; times"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.ends_with('\n'));
    let lines: Vec<_> = text.lines().collect();
    assert_eq!(lines.len(), 2, "{text:?}");
    for line in lines {
        let fields: Vec<_> = line.split(' ').collect();
        assert_eq!(fields.len(), 2, "{line:?}");
        for field in fields {
            let (minutes, seconds) = field.strip_suffix('s').unwrap().split_once('m').unwrap();
            assert!(minutes.parse::<u64>().is_ok(), "{field:?}");
            let fraction = seconds.split_once('.').unwrap().1;
            assert_eq!(fraction.len(), 6, "{field:?}");
            assert!(fraction.bytes().all(|b| b.is_ascii_digit()), "{field:?}");
            assert!(
                (0.0..60.0).contains(&seconds.parse::<f64>().unwrap()),
                "{field:?}"
            );
        }
    }
}

#[test]
fn umask_applies_to_builtins_and_children_without_leaking_from_subshells() {
    use std::os::unix::fs::PermissionsExt;

    let home = tempfile::tempdir().unwrap();
    let output = shell(home.path())
        .args([
            "-c",
            r#"
umask 077
umask
umask -S
: > private
( umask u=rwx,g=rx,o=; /usr/bin/touch shared )
true | umask 000
umask 089 || printf 'invalid\n'
/usr/bin/touch still-private
umask a=rx,ug+w
umask
: > group-writable
"#,
        ])
        .output()
        .unwrap();
    assert_output(
        output,
        0,
        "0077\nu=rwx,g=,o=\ninvalid\n0002\n",
        "zledsh: umask: invalid mask\n",
    );
    for (path, mode) in [
        ("private", 0o600),
        ("shared", 0o640),
        ("still-private", 0o600),
        ("group-writable", 0o664),
    ] {
        assert_eq!(
            fs::metadata(home.path().join(path))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            mode,
            "{path}"
        );
    }
}

#[test]
fn exec_replaces_the_same_process_with_redirected_descriptors() {
    let home = tempfile::tempdir().unwrap();
    let probe = std::env::current_exe().unwrap();
    let child = shell(home.path()).env("ZLEDSH_EXEC_PROBE", "yes")
        .args(["-c", r#"probe_value=inherited exec "$1" exec_replacement_probe --exact --nocapture > capture; printf unexpected"#, "name"])
        .arg(probe).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let pid = child.id();
    assert_output(child.wait_with_output().unwrap(), 0, "", "");
    let capture = fs::read_to_string(home.path().join("capture")).unwrap();
    assert!(
        capture
            .lines()
            .any(|line| line == format!("exec-pid={pid}")),
        "{capture}"
    );
    assert!(
        capture.lines().any(|line| line == "exec-value=inherited"),
        "{capture}"
    );
}

#[test]
fn exec_failure_terminates_only_its_noninteractive_environment() {
    let home = tempfile::tempdir().unwrap();
    let direct = shell(home.path())
        .args(["-c", "exec ./missing; printf unexpected"])
        .output()
        .unwrap();
    assert_output(
        direct,
        127,
        "",
        "zledsh: exec: ./missing: command not found\n",
    );
    let nested = shell(home.path())
        .args([
            "-c",
            "(exec ./missing; printf unexpected) || printf 'status=%s' \"$?\"",
        ])
        .output()
        .unwrap();
    assert_output(
        nested,
        0,
        "status=127",
        "zledsh: exec: ./missing: command not found\n",
    );
}

#[test]
fn pwd_is_initialized_from_only_valid_inherited_paths() {
    use std::os::unix::fs::symlink;
    let home = tempfile::tempdir().unwrap();
    let root = home.path().canonicalize().unwrap();
    let real = root.join("real");
    let logical = root.join("logical");
    fs::create_dir(&real).unwrap();
    symlink(&real, &logical).unwrap();
    for (inherited, expected) in [
        (None, &real),
        (Some(root.clone()), &real),
        (Some(logical.join(".")), &real),
        (Some(logical.clone()), &logical),
    ] {
        let mut command = shell(&root);
        command.current_dir(&real);
        if let Some(path) = inherited {
            command.env("PWD", path);
        }
        assert_output(
            command
                .args(["-c", "printf '%s\\n' \"$PWD\""])
                .output()
                .unwrap(),
            0,
            &format!("{}\n", expected.display()),
            "",
        );
    }
}

#[test]
fn cd_and_pwd_distinguish_logical_and_physical_directories() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().canonicalize().unwrap();
    fs::create_dir_all(root.join("real/child")).unwrap();
    std::os::unix::fs::symlink("real/child", root.join("link")).unwrap();
    let output = shell(&root)
        .args([
            "-c",
            r#"
cd link
pwd
pwd -P
cd ..
pwd
cd -
cd -P ..
pwd -L
printf '%s\n' "$OLDPWD"
"#,
        ])
        .output()
        .unwrap();
    let expected = ["link", "real/child", "", "link", "real", "link"]
        .into_iter()
        .map(|path| {
            format!(
                "{}\n",
                if path.is_empty() {
                    root.clone()
                } else {
                    root.join(path)
                }
                .display()
            )
        })
        .collect::<String>();
    assert_output(output, 0, &expected, "");
}

#[test]
fn cdpath_searches_in_order_and_failed_changes_leave_the_directory_intact() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().canonicalize().unwrap();
    fs::create_dir_all(root.join("search/target")).unwrap();
    fs::create_dir(root.join("target")).unwrap();
    fs::write(root.join("not-dir"), "").unwrap();
    let output = shell(&root)
        .args([
            "-c",
            r#"
CDPATH=missing:search:
cd target
cd "$HOME"
cd ./target
pwd
cd "$HOME"
cd not-dir/.. || printf 'blocked\n'
cd '' || printf 'empty\n'
pwd
"#,
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        format!(
            "{}\n{}\nblocked\nempty\n{}\n",
            root.join("search/target").display(),
            root.join("target").display(),
            root.display()
        )
    );
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert_eq!(stderr.lines().count(), 2, "{stderr}");
    assert!(stderr.starts_with("zledsh: cd: not-dir/..:"), "{stderr}");
    assert!(
        stderr.ends_with("zledsh: cd: empty directory name\n"),
        "{stderr}"
    );
}

#[test]
fn directory_stack_rotates_and_failed_changes_do_not_pop() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().canonicalize().unwrap();
    for name in ["a", "b"] {
        fs::create_dir(root.join(name)).unwrap();
    }
    let output = shell(&root)
        .args([
            "-c",
            r#"
pushd a > /dev/null
pushd ../b > /dev/null
pushd > /dev/null
pwd
( popd > /dev/null; pwd )
pwd
/bin/rmdir ../b
popd > /dev/null || printf 'blocked\n'
dirs
popd +1 > /dev/null
popd > /dev/null
pwd
"#,
        ])
        .output()
        .unwrap();
    let a = root.join("a");
    let b = root.join("b");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        format!(
            "{a}\n{b}\n{a}\nblocked\n{a} {b} {root}\n{root}\n",
            a = a.display(),
            b = b.display(),
            root = root.display()
        )
    );
    assert!(String::from_utf8_lossy(&output.stderr).starts_with("zledsh: popd:"));
}

#[test]
fn ulimit_reports_and_changes_process_local_limits() {
    let home = tempfile::tempdir().unwrap();
    let output = shell(home.path())
        .args([
            "-c",
            r#"
ulimit -S -f 128
ulimit -f
( ulimit -f 64; ulimit -S -f; ulimit -H -f )
ulimit -S -f
"$0" -c 'ulimit -f'
ulimit -S -f 18446744073709551615 || printf 'rejected\n'
"#,
            env!("CARGO_BIN_EXE_zledsh"),
        ])
        .output()
        .unwrap();
    assert_output(
        output,
        0,
        "128\n64\n64\n128\n128\nrejected\n",
        "zledsh: ulimit: invalid limit\n",
    );
}

#[test]
fn print_supports_no_newline_raw_text_and_redirection() {
    let home = tempfile::tempdir().unwrap();
    let output = shell(home.path())
        .args([
            "-c",
            r#"
print -n '‹main› '
print next line
print 'two\nlines' > saved
/bin/cat saved
print -rn -- '-literal\n'
print '\cignored'
print -P wrong
"#,
        ])
        .output()
        .unwrap();
    assert_output(
        output,
        1,
        "‹main› next line\ntwo\nlines\n-literal\\n",
        "zledsh: print: unsupported option: -P\n",
    );
}

#[test]
fn dot_searches_path_for_readable_files_without_falling_back_to_cwd() {
    let home = tempfile::tempdir().unwrap();
    fs::create_dir_all(home.path().join("first/setup")).unwrap();
    fs::create_dir(home.path().join("second")).unwrap();
    fs::write(home.path().join("second/setup"), "state=from_path\n").unwrap();
    fs::write(home.path().join("local-only"), "printf unexpected\n").unwrap();
    assert_output(
        shell(home.path())
            .args([
                "-c",
                "PATH=first:second; . -- setup; /usr/bin/printf '%s' \"$state\"",
            ])
            .output()
            .unwrap(),
        0,
        "from_path",
        "",
    );
    let missing = shell(home.path())
        .args(["-c", "PATH=first:second; . local-only; printf unexpected"])
        .output()
        .unwrap();
    assert_eq!(missing.status.code(), Some(1), "{missing:?}");
    assert!(missing.stdout.is_empty());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("local-only"));
}

#[test]
fn command_suppresses_special_builtin_prefix_assignment_persistence() {
    let home = tempfile::tempdir().unwrap();
    assert_output(
        shell(home.path())
            .args([
                "-c",
                r#"
export scope=outer
scope=direct eval 'printf "direct:%s\n" "$scope"; /usr/bin/printenv scope'
scope=temporary command eval 'printf "command:%s\n" "$scope"; /usr/bin/printenv scope'
printf 'after:%s\n' "$scope"
/usr/bin/printenv scope
"#,
            ])
            .output()
            .unwrap(),
        0,
        "direct:direct\ndirect\ncommand:temporary\ntemporary\nafter:direct\ndirect\n",
        "",
    );
}

// POSIX.1-2024 §§2.9.1.4 and 2.15: a special builtin wins over both
// a same-named function and an executable on PATH.

#[test]
fn special_builtin_dispatch_precedes_a_conflicting_path_utility() {
    use std::os::unix::fs::{PermissionsExt, symlink};

    let home = tempfile::tempdir().unwrap();
    symlink("/usr/bin/printf", home.path().join("export")).unwrap();
    assert!(
        fs::metadata(home.path().join("export"))
            .unwrap()
            .permissions()
            .mode()
            & 0o111
            != 0
    );
    assert_output(
        shell(home.path())
            .env("PATH", home.path())
            .args([
                "-c",
                "export() { printf unexpected; }; export winner=builtin; /usr/bin/printenv winner",
            ])
            .output()
            .unwrap(),
        0,
        "builtin\n",
        "",
    );
}
