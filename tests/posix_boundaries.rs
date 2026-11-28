//! Focused boundary checks for the Issue 8 shell audit.
use std::{fs, path::Path, process::Command};

fn shell(home: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_zledsh"));
    command
        .current_dir(home)
        .env_clear()
        .env("HOME", home)
        .env("PATH", "/usr/bin:/bin")
        .env("LC_ALL", "C");
    command
}

fn check(home: &Path, source: &str, expected: &str) {
    let output = shell(home).args(["-c", source]).output().unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(output.stdout, expected.as_bytes());
    assert!(output.stderr.is_empty(), "{output:?}");
}

#[test]
fn quote_removal_preserves_literal_and_expansion_produced_quotes() {
    let home = tempfile::tempdir().unwrap();
    check(
        home.path(),
        r#"value="'quoted'"; printf '<%s>\n' "$value" $value "|&;<>()" '$`\"' "'" ' ' $'\t\n'"#,
        "<'quoted'>\n<'quoted'>\n<|&;<>()>\n<$`\\\">\n<'>\n< >\n<\t\n>\n",
    );
}

#[test]
fn and_or_and_sequential_lists_report_the_last_executed_status() {
    let home = tempfile::tempdir().unwrap();
    check(
        home.path(),
        r#"false; (exit 7); printf '%s\n' "$?"
(exit 8) && printf unexpected
printf '%s\n' "$?"
true &&
 (exit 9)
printf '%s\n' "$?"
true || printf unexpected; printf '%s\n' "$?"
false ||
 (exit 10)
printf '%s\n' "$?"
false && printf unexpected || printf recovered
true || printf unexpected && printf ':left\n'"#,
        "7\n8\n9\n0\n10\nrecovered:left\n",
    );
}

#[test]
fn for_expands_initial_words_once_and_preserves_implicit_positionals() {
    let home = tempfile::tempdir().unwrap();
    check(
        home.path(),
        r#"value='a b'
for item in $value; do printf '<%s>' "$item"; value=changed; done
set -- 'left right' ''
for item; do printf '<%s>' "$item"; set -- replaced; done"#,
        "<a><b><left right><>",
    );
}

#[test]
fn case_subject_is_not_split_and_pattern_quotes_remain_significant() {
    let home = tempfile::tempdir().unwrap();
    fs::write(home.path().join("a b"), "").unwrap();
    let source = r#"value='a *'; pattern='a *'
case $value in a) printf wrong;; a\ \*) printf literal;; esac
case 'a b' in "$pattern") printf wrong;; $pattern) printf ':pattern';; esac
case '*' in $(printf '%s' '\*')) printf ':escaped';; esac"#;
    check(home.path(), source, "literal:pattern:escaped");
}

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
fn invocation_probe() {
    match std::env::var("ZLEDSH_BOUNDARY_PROBE").as_deref() {
        Ok("arguments") => {
            let mut args = std::env::args();
            println!("probe-name:<{}>", args.next().unwrap());
            for arg in args.skip(3) {
                println!("probe-arg:<{arg}>");
            }
        }
        Ok("environment") => println!("probe-env:<{}>", std::env::var("not-a-name").unwrap()),
        Ok("signal") => {
            // SAFETY: restore the default action and signal this test process only.
            unsafe {
                libc::signal(libc::SIGTERM, libc::SIG_DFL);
                libc::raise(libc::SIGTERM);
            }
            panic!("SIGTERM did not terminate the probe");
        }
        _ => {}
    }
}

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
fn cd_updates_home_and_previous_directory_and_prints_only_the_return_path() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().canonicalize().unwrap();
    let child = root.join("child");
    fs::create_dir(&child).unwrap();
    check(
        &root,
        r#"cd child; printf '%s:%s\n' "$PWD" "$OLDPWD"
cd; printf '%s:%s\n' "$PWD" "$OLDPWD"
cd -; printf '%s:%s\n' "$PWD" "$OLDPWD""#,
        &format!(
            "{child}:{root}\n{root}:{child}\n{child}\n{child}:{root}\n",
            child = child.display(),
            root = root.display()
        ),
    );
}

#[test]
fn quoted_and_spaced_numbers_are_arguments_not_redirect_prefixes() {
    let home = tempfile::tempdir().unwrap();
    check(
        home.path(),
        r#"printf '<%s>' '2'>quoted
printf '<%s>' 3 >spaced
printf '%s' adjacent 4>numbered >&4
/bin/cat quoted spaced numbered"#,
        "<2><3>adjacent",
    );
}

#[test]
fn syntax_expansion_and_assignment_fail_at_their_distinct_boundaries() {
    let home = tempfile::tempdir().unwrap();
    for (source, diagnostic) in [
        ("printf unexpected; )", "expected"),
        (
            "printf unexpected \"${missing:?required}\"",
            "missing: required",
        ),
        (
            "readonly fixed=old; fixed=new; printf unexpected",
            "fixed: read-only",
        ),
    ] {
        let output = shell(home.path()).args(["-c", source]).output().unwrap();
        assert_eq!(output.status.code(), Some(2), "{source}: {output:?}");
        assert!(output.stdout.is_empty(), "{source}: {output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(diagnostic),
            "{source}: {output:?}"
        );
    }
}

#[test]
fn command_bypasses_a_function_and_leaves_the_definition_intact() {
    let home = tempfile::tempdir().unwrap();
    check(
        home.path(),
        "printf() { /usr/bin/printf function; }; command printf builtin; printf ignored",
        "builtinfunction",
    );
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
fn unalias_visibility_changes_after_the_complete_command() {
    let home = tempfile::tempdir().unwrap();
    check(
        home.path(),
        r#"name() { printf function; }
alias name='printf alias:'
unalias name; name
name"#,
        "alias:function",
    );
}

#[test]
fn base_ulimit_queries_match_kernel_units_and_all_lists_the_resources() {
    let home = tempfile::tempdir().unwrap();
    let resources = [
        ('c', libc::RLIMIT_CORE, 512),
        ('d', libc::RLIMIT_DATA, 1024),
        ('f', libc::RLIMIT_FSIZE, 512),
        ('n', libc::RLIMIT_NOFILE, 1),
        ('s', libc::RLIMIT_STACK, 1024),
        ('v', libc::RLIMIT_AS, 1024),
    ];
    let mut source = String::new();
    let mut expected = String::new();
    let mut soft_values = Vec::new();
    for (flag, resource, unit) in resources {
        let mut value = std::mem::MaybeUninit::<libc::rlimit>::uninit();
        // SAFETY: getrlimit initializes the buffer on success.
        assert_eq!(unsafe { libc::getrlimit(resource, value.as_mut_ptr()) }, 0);
        let value = unsafe { value.assume_init() };
        for (mode, raw) in [('S', value.rlim_cur), ('H', value.rlim_max)] {
            source.push_str(&format!("ulimit -{flag} -{mode}\n"));
            let value = if raw == libc::RLIM_INFINITY {
                "unlimited".to_owned()
            } else {
                (raw / unit).to_string()
            };
            expected.push_str(&format!("{value}\n"));
            if mode == 'S' {
                soft_values.push((flag, unit, value));
            }
        }
    }
    check(home.path(), &source, &expected);
    let output = shell(home.path())
        .args(["-c", "ulimit -a"])
        .output()
        .unwrap();
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{output:?}"
    );
    let text = String::from_utf8(output.stdout).unwrap();
    assert_eq!(text.lines().count(), soft_values.len());
    for (flag, unit, value) in soft_values {
        assert!(
            text.lines()
                .any(|line| line.ends_with(&format!("({unit}-unit, -{flag}) {value}"))),
            "{text}"
        );
    }
}

#[test]
fn ulimit_rejects_a_raise_above_the_hard_limit_without_changing_it() {
    let home = tempfile::tempdir().unwrap();
    let output = shell(home.path()).args(["-c", "ulimit -- 64; ulimit; ulimit -H -f; ulimit -S -f 65; printf 'failed:%s\\n' \"$?\"; ulimit -f; ulimit -H -f; ulimit -t; printf 'xsi:%s\\n' \"$?\""]).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"64\n64\nfailed:1\n64\n64\nxsi:1\n");
    let diagnostic = String::from_utf8(output.stderr).unwrap();
    assert_eq!(diagnostic.lines().count(), 2, "{diagnostic}");
    assert!(
        diagnostic.ends_with("unsupported option: -t\n"),
        "{diagnostic}"
    );
}

#[test]
fn umask_numeric_and_symbolic_query_can_restore_the_permissions() {
    let home = tempfile::tempdir().unwrap();
    check(
        home.path(),
        r#"umask 027; umask
saved=$(umask -S); printf '%s\n' "$saved"
umask u-r,g+w,o+r; umask
umask "$saved"; umask"#,
        "0027\nu=rwx,g=rx,o=\n0403\n0027\n",
    );
}

#[test]
fn declaration_context_preserves_assignment_values_but_not_regular_operands() {
    let home = tempfile::tempdir().unwrap();
    check(
        home.path(),
        r#"value='two words'
export exposed=$value
readonly fixed=$value
/usr/bin/printenv exposed
printf '<%s>\n' "$fixed" ordinary=$value
"#,
        "two words\n<two words>\n<ordinary=two>\n<words>\n",
    );
}

#[test]
fn noninteractive_background_stdin_defaults_to_null_unless_redirected() {
    let home = tempfile::tempdir().unwrap();
    fs::write(home.path().join("input"), b"explicit\n").unwrap();
    let output = shell(home.path())
        .args([
            "-c",
            r#"(/bin/cat; :) > implicit &
(/bin/cat; :) < input > explicit &
wait
/bin/cat implicit explicit
"#,
        ])
        .stdin(fs::File::open(home.path().join("input")).unwrap())
        .output()
        .unwrap();
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{output:?}"
    );
    assert_eq!(output.stdout, b"explicit\n");
    assert_eq!(fs::read(home.path().join("implicit")).unwrap(), b"");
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
fn dot_returns_last_status_and_empty_file_returns_zero() {
    let home = tempfile::tempdir().unwrap();
    fs::write(home.path().join("empty"), "").unwrap();
    fs::write(home.path().join("status"), "value=loaded; (exit 19)\n").unwrap();
    check(
        home.path(),
        r#"PATH=.
false; . empty; printf 'empty:%s\n' "$?"
. ./status; printf 'relative:%s:%s\n' "$?" "$value"
. "$PWD/status"; printf 'absolute:%s\n' "$?""#,
        "empty:0\nrelative:19:loaded\nabsolute:19\n",
    );
}

#[test]
fn raw_arithmetic_constants_cover_signed_long_width() {
    let home = tempfile::tempdir().unwrap();
    check(
        home.path(),
        r#"printf '%s\n' "$((9223372036854775807))" "$((077))" "$((0x7fffffffffffffff))" "$((-9223372036854775807 - 1))""#,
        "9223372036854775807\n63\n9223372036854775807\n-9223372036854775808\n",
    );
}

#[test]
fn alias_lookup_respects_quotes_reserved_words_and_recursive_frames() {
    let home = tempfile::tempdir().unwrap();
    check(
        home.path(),
        r#"word() { printf function; }
alias word='printf alias' if='printf wrong' direct='direct' left='right' right='left'
direct() { printf direct; }
left() { printf indirect; }
if true; then word; fi
'word'
wo\rd
direct
left"#,
        "aliasfunctionfunctiondirectindirect",
    );
}

#[test]
fn alias_queries_quote_values_for_replay_and_report_invalid_names() {
    let home = tempfile::tempdir().unwrap();
    let output = shell(home.path())
        .args([
            "-c",
            r#"alias demo="printf '%s' literal"
alias demo
alias 'bad/name=no' || printf 'invalid\n'
alias missing || printf 'missing\n'
alias demo"#,
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    let definition = stdout.lines().next().unwrap();
    assert_eq!(
        stdout,
        format!("{definition}\ninvalid\nmissing\n{definition}\n")
    );
    assert!(String::from_utf8_lossy(&output.stderr).contains("invalid alias name"));
    check(home.path(), &format!("alias {definition}\ndemo"), "literal");
}

#[test]
fn readonly_and_export_replay_respect_existing_destination_values() {
    let home = tempfile::tempdir().unwrap();
    check(
        home.path(),
        "readonly fixed=saved omitted; readonly -p > ro; export exposed=saved absent; export -p > ex",
        "",
    );
    check(
        home.path(),
        r#". ./ro; printf '%s:%s\n' "$fixed" "${omitted-unset}""#,
        "saved:unset\n",
    );
    check(
        home.path(),
        r#"absent=intervening; . ./ex; /usr/bin/printenv absent"#,
        "intervening\n",
    );
    for (listing, name) in [("ro", "fixed"), ("ex", "exposed")] {
        let source = format!(
            "readonly {name}=destination; ( . ./{listing} ); printf '%s:%s' \"$?\" \"${name}\""
        );
        let out = shell(home.path()).args(["-c", &source]).output().unwrap();
        assert!(out.status.success(), "{out:?}");
        assert_eq!(out.stdout, b"2:destination");
        assert!(String::from_utf8_lossy(&out.stderr).contains("read-only variable"));
    }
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
