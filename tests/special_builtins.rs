//! POSIX.1-2024 §2.15 and XBD 12.2: utility-specific contracts.

use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn run(home: &Path, mode: &str, source: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_zledsh"))
        .env_clear()
        .env("HOME", home)
        .env("PATH", "/usr/bin:/bin")
        .env("LC_ALL", "C")
        .current_dir(home)
        .args([mode, source])
        .output()
        .unwrap()
}

#[test]
fn option_delimiters_grouping_and_order_are_utility_specific() {
    let home = tempfile::tempdir().unwrap();
    fs::write(home.path().join("-script"), "printf 'dot\\n'\n").unwrap();
    let out = run(
        home.path(),
        "-c",
        r#"
PATH=.:/usr/bin:/bin
. -- -script
export -- visible='two words'
export -pp -- > exported
readonly -- fixed='still fixed'
readonly -p -p -- > protected
value=ordinary; value() { :; }
unset -ff -- value
unset -v -v -- value
printf 'unset:%s\n' "${value-gone}"
trap -- 'printf "trap-ran\n"' USR1
trap -pp -- USR1 > trapped
kill -USR1 "$$"
set -fo pipefail -- one '-two'
false | true
printf 'set:%s:%s:%s\n' "$?" "$1" "$2"
set +fo pipefail
false | true
printf 'cleared:%s\n' "$?"
set -h; printf 'enabled:%s\n' "$-"; set +h; printf 'disabled:%s\n' "$-"
: -- -n
exec -- 4> stream
printf 'exec-redirection\n' >&4
"#,
    );
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert_eq!(
        out.stdout,
        b"dot\nunset:gone\ntrap-ran\nset:1:one:-two\ncleared:0\nenabled:h\ndisabled:\n"
    );
    assert!(out.stderr.is_empty(), "{out:?}");
    let exported = fs::read_to_string(home.path().join("exported")).unwrap();
    assert!(
        exported
            .lines()
            .any(|line| line == "export visible='two words'")
    );
    assert_eq!(
        fs::read(home.path().join("protected")).unwrap(),
        b"readonly fixed='still fixed'\n"
    );
    let trapped = fs::read_to_string(home.path().join("trapped")).unwrap();
    assert!(trapped.starts_with("trap -- ") && trapped.ends_with(" USR1\n"));
    assert_eq!(
        fs::read(home.path().join("stream")).unwrap(),
        b"exec-redirection\n"
    );
}

#[test]
fn unset_removes_values_and_export_attributes_from_special_variables() {
    let home = tempfile::tempdir().unwrap();
    let out = run(
        home.path(),
        "-c",
        r#"
export PATH PWD OLDPWD=/previous LINENO=42 PS1='one> ' PS2='two> ' PS4='trace> '
unset -v HOME PATH PWD OLDPWD LINENO PS1 PS2 PS4 || exit 1
printf '%s\n' "${HOME-unset}:${PATH-unset}:${PWD-unset}:${OLDPWD-unset}:${LINENO-unset}:${PS1-unset}:${PS2-unset}:${PS4-unset}"
for name in HOME PATH PWD OLDPWD LINENO PS1 PS2 PS4; do
    if /usr/bin/printenv "$name"; then exit 2; fi
done
HOME=reassigned
printf 'shell:%s\n' "$HOME"
if /usr/bin/printenv HOME; then exit 3; fi
export HOME
/usr/bin/printenv HOME
"#,
    );
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert_eq!(
        out.stdout,
        b"unset:unset:unset:unset:unset:unset:unset:unset\nshell:reassigned\nreassigned\n"
    );
    assert!(out.stderr.is_empty(), "{out:?}");
}

#[test]
fn getopts_restarts_a_partially_read_cluster_after_unset_optind() {
    let home = tempfile::tempdir().unwrap();
    // Restarting on an unset OPTIND is zledsh behavior; POSIX specifies
    // setting OPTIND to 1 as the portable way to restart.
    let out = run(
        home.path(),
        "-c",
        r#"
set -- -ab
getopts ab opt
printf 'first:%s:%s\n' "$?" "$opt"
unset OPTIND
printf 'index:%s\n' "${OPTIND-unset}"
getopts ab opt
printf 'restart:%s:%s\n' "$?" "$opt"
getopts ab opt
printf 'next:%s:%s\n' "$?" "$opt"
"#,
    );
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert_eq!(
        out.stdout,
        b"first:0:a\nindex:unset\nrestart:0:a\nnext:0:b\n"
    );
    assert!(out.stderr.is_empty(), "{out:?}");
}

#[test]
fn all_special_builtins_obey_success_stream_and_status_contracts() {
    let home = tempfile::tempdir().unwrap();
    fs::write(home.path().join("source"), "printf 'sourced\\n'; false\n").unwrap();
    for (label, source, status, stdout) in [
        (
            "break",
            "for x in one two; do printf '%s' \"$x\"; break; printf wrong; done",
            0,
            "one",
        ),
        (":", ": -- -n ignored", 0, ""),
        (
            "continue",
            "for x in one two; do printf '%s' \"$x\"; continue 1; printf wrong; done",
            0,
            "onetwo",
        ),
        (".", ". ./source", 1, "sourced\n"),
        (
            "eval",
            "eval 'printf' ' evaluated'; eval false",
            1,
            "evaluated",
        ),
        ("exec", "exec -- /bin/echo replacement", 0, "replacement\n"),
        ("exit", "(exit 37); exit \"$?\"", 37, ""),
        (
            "export",
            "export visible=value; /usr/bin/printenv visible",
            0,
            "value\n",
        ),
        (
            "readonly",
            "readonly item=value; printf '%s' \"$item\"",
            0,
            "value",
        ),
        ("return", "f() { return 12; printf wrong; }; f", 12, ""),
        (
            "set",
            "set -- -n operand; printf '%s:%s:%s' \"$#\" \"$1\" \"$2\"",
            0,
            "2:-n:operand",
        ),
        (
            "shift",
            "set -- first second; shift 0; shift; printf '%s:%s' \"$#\" \"$1\"",
            0,
            "1:second",
        ),
        ("trap", "trap 'printf trapped' EXIT; exit 7", 7, "trapped"),
        (
            "unset",
            "export remove=old; unset -- remove; printf '%s' \"${remove-absent}\"",
            0,
            "absent",
        ),
    ] {
        let out = run(home.path(), "-c", source);
        assert_eq!(out.status.code(), Some(status), "{label}: {out:?}");
        assert_eq!(out.stdout, stdout.as_bytes(), "{label}: {out:?}");
        assert!(out.stderr.is_empty(), "{label}: {out:?}");
    }
    let out = run(home.path(), "-c", "times");
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert_eq!(stdout.lines().count(), 2, "{stdout:?}");
    for line in stdout.lines() {
        assert_eq!(line.split_whitespace().count(), 2, "{line:?}");
        for field in line.split_whitespace() {
            let (minutes, seconds) = field.strip_suffix('s').unwrap().split_once('m').unwrap();
            assert!(minutes.parse::<u64>().is_ok() && seconds.parse::<f64>().is_ok());
        }
    }
}

#[test]
fn builtin_errors_report_on_stderr_and_obey_interactive_and_command_boundaries() {
    let home = tempfile::tempdir().unwrap();
    for (label, source) in [
        ("break", "for item in one; do break 0; done"),
        ("continue", "for item in one; do continue 0; done"),
        (".", ". ./missing"),
        ("eval", "eval ')'"),
        ("exec", "exec ./missing"),
        ("export", "readonly fixed=1; export fixed=2"),
        ("readonly", "readonly fixed=1; readonly fixed=2"),
        ("set", "set -o nonexistent-option"),
        ("shift", "set --; shift 2"),
        ("unset", "readonly fixed=1; unset fixed"),
    ] {
        let source = format!("{source}\nprintf 'continued:%s' \"$?\"");
        for mode in ["-c", "-ic"] {
            let out = run(home.path(), mode, &source);
            assert!(
                out.stderr.starts_with(b"zledsh:"),
                "{label} {mode}: {out:?}"
            );
            if mode == "-ic" {
                assert_eq!(out.status.code(), Some(0), "{label}: {out:?}");
                assert!(
                    String::from_utf8_lossy(&out.stdout)
                        .strip_prefix("continued:")
                        .and_then(|status| status.parse::<u8>().ok())
                        .is_some_and(|status| status != 0),
                    "{label}: {out:?}"
                );
            } else {
                assert!(!out.status.success(), "{label}: {out:?}");
                assert!(out.stdout.is_empty(), "{label}: {out:?}");
                if label == "exec" {
                    assert_eq!(out.status.code(), Some(127));
                }
            }
        }
    }

    for (source, expected) in [
        ("command export bad-name", "continued:2"),
        ("command readonly bad-name", "continued:2"),
        ("command set -o nonexistent-option", "continued:2"),
        ("command shift 2", "continued:1"),
        ("trap -p NOT_A_SIGNAL", "continued:2"),
    ] {
        let out = run(
            home.path(),
            "-c",
            &format!("{source}\nprintf 'continued:%s' \"$?\""),
        );
        assert_eq!(out.status.code(), Some(0), "{source}: {out:?}");
        assert!(out.stderr.starts_with(b"zledsh:"), "{source}: {out:?}");
        assert_eq!(out.stdout, expected.as_bytes(), "{source}: {out:?}");
    }
}

#[test]
fn dot_reports_unreadable_input_and_parse_errors_in_both_modes() {
    use std::os::unix::fs::PermissionsExt;
    let home = tempfile::tempdir().unwrap();
    fs::write(home.path().join("bad-source"), ")\nprintf wrong\n").unwrap();
    let unreadable = home.path().join("unreadable");
    fs::write(&unreadable, "printf wrong\n").unwrap();
    fs::set_permissions(&unreadable, fs::Permissions::from_mode(0o000)).unwrap();
    let mut files = vec!["./bad-source", "./missing"];
    if unsafe { libc::geteuid() } != 0 {
        assert_eq!(
            fs::File::open(&unreadable).unwrap_err().raw_os_error(),
            Some(libc::EACCES)
        );
        files.push("./unreadable");
    } else {
        eprintln!("unreadable dot fixture requires an unprivileged user");
    }
    for file in files {
        let source = format!(". {file}\nprintf 'continued:%s' \"$?\"");
        let out = run(home.path(), "-c", &source);
        assert!(
            out.stdout.is_empty() && !out.status.success(),
            "{file}: {out:?}"
        );
        assert!(
            String::from_utf8_lossy(&out.stderr).contains(file),
            "{out:?}"
        );
        let out = run(home.path(), "-ic", &source);
        assert_eq!(out.status.code(), Some(0), "{file}: {out:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains(file),
            "{out:?}"
        );
        let status = String::from_utf8(out.stdout).unwrap();
        assert!(
            status
                .strip_prefix("continued:")
                .and_then(|status| status.parse::<u8>().ok())
                .is_some_and(|status| status > 0),
            "{status:?}"
        );
    }
}

#[test]
fn listing_write_errors_report_as_special_builtin_errors() {
    let home = tempfile::tempdir().unwrap();
    for builtin in ["export -p", "readonly -p", "set", "times", "trap -p EXIT"] {
        let source =
            format!("export VISIBLE=yes; readonly FIXED=yes\n{builtin} 1>&-\nprintf wrong");
        let out = run(home.path(), "-c", &source);
        assert!(
            out.stdout.is_empty() && !out.status.success(),
            "{builtin}: {out:?}"
        );
        assert!(out.stderr.starts_with(b"zledsh:"), "{builtin}: {out:?}");
    }
}

#[test]
fn utility_syntax_accepts_attached_arguments_groups_and_end_markers() {
    let home = tempfile::tempdir().unwrap();
    fs::write(home.path().join("data"), b"a\\brremaining\n").unwrap();
    fs::write(home.path().join("-file"), "printf 'dot\n'\n").unwrap();
    let out = run(
        home.path(),
        "-c",
        r#"
set -e
read -dr first < data
read -rdr -- raw < data
read -rd r separated < data
printf -- '<%s:%s:%s>\n' "$first" "$raw" "$separated"
kill -s0 -- "$$"
kill -s 0 "$$"
getopts -- ab: opt -abvalue -- operand
printf -- 'getopts:%s\n' "$opt"
getopts -- ab: opt -abvalue -- operand
printf -- 'getopts:%s:%s\n' "$opt" "$OPTARG"
if getopts -- ab: opt -abvalue -- operand; then exit 9; fi
printf -- 'end:%s\n' "$OPTIND"
. -- ./-file
hash echo
hash > before_reset
hash -r --
hash > hashes
alias example=:
unalias -a --
alias > aliases
(exit 19) & pid=$!
if wait -- "$pid"; then exit 9; else printf -- 'wait:%s\n' "$?"; fi
printf -- --
"#,
    );
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert_eq!(
        out.stdout,
        b"<ab:a\\b:a\\b>\ngetopts:a\ngetopts:b:value\nend:3\ndot\nwait:19\n--"
    );
    assert!(out.stderr.is_empty(), "{out:?}");
    assert!(
        !fs::read(home.path().join("before_reset"))
            .unwrap()
            .is_empty()
    );
    for file in ["hashes", "aliases"] {
        assert!(fs::read(home.path().join(file)).unwrap().is_empty());
    }
}

#[test]
fn shell_invocation_groups_and_repeats_named_options_in_order() {
    let home = tempfile::tempdir().unwrap();
    let cmd = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_zledsh"))
            .env_clear()
            .env("HOME", home.path())
            .current_dir(home.path())
            .args(args)
            .output()
            .unwrap()
    };
    let source = "false | true; printf '%s:%s:%s\\n' \"$?\" \"$-\" \"$1\"";
    for flags in [&["-fo", "pipefail"][..], &["-fopipefail"][..]] {
        let mut args = flags.to_vec();
        args.extend([
            "+opipefail",
            "-o",
            "pipefail",
            "-c",
            "--",
            source,
            "name",
            "-f",
        ]);
        let out = cmd(&args);
        assert_eq!(out.status.code(), Some(0), "{out:?}");
        assert_eq!(out.stdout, b"1:f:-f\n");
        assert!(out.stderr.is_empty(), "{out:?}");
    }
}

#[test]
fn dot_and_exec_require_end_marker_for_option_shaped_operands() {
    let home = tempfile::tempdir().unwrap();
    fs::write(home.path().join("-file"), "printf wrong\n").unwrap();
    for source in ["PATH=.; . -file", "PATH=.; exec -file"] {
        let out = run(home.path(), "-c", source);
        assert!(matches!(out.status.code(), Some(1..=125)), "{out:?}");
        assert!(out.stdout.is_empty(), "{out:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("unsupported option: -file"),
            "{out:?}"
        );
    }
}
