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
    for (flag, unit, value) in soft_values {
        assert!(
            text.lines()
                .any(|line| line.ends_with(&format!("({unit}-unit, -{flag}) {value}"))),
            "{text}"
        );
    }
}

#[test]
fn ulimit_option_matrix_distinguishes_portable_forms_and_local_choices() {
    let home = tempfile::tempdir().unwrap();
    check(
        home.path(),
        r#"
set -e
ulimit -S -c 0
ulimit -f 64
ulimit -f -S -- 032
printf 'soft:%s:%s\n' "$(ulimit -S -f)" "$(ulimit -f -S -S)"
printf 'hard:%s:%s\n' "$(ulimit -H -f)" "$(ulimit -f -H -H)"
# The synopsis does not require support for combined selectors. Check zledsh's policy.
printf 'both:%s:%s\n' "$(ulimit -H -f -S)" "$(ulimit -S -f -H)"
printf 'resource:%s:%s:%s\n' "$(ulimit -c -f)" "$(ulimit -f -c)" "$(ulimit -f -f)"
ulimit -S -f -c 0
printf 'unchanged-file:%s\n' "$(ulimit -f)"
ulimit -H -S -f -- 16
printf 'both-set:%s:%s\n' "$(ulimit -S -f)" "$(ulimit -H -f)"
"#,
        "soft:32:32\nhard:64:64\nboth:32:32\nresource:32:0:32\nunchanged-file:32\nboth-set:16:16\n",
    );

    for (arguments, diagnostic) in [
        ("-fH", "unsupported option: -fH"),
        ("-a -f", "expected one resource limit or -a"),
        ("-a -- 16", "expected one resource limit or -a"),
        ("-f 16 -S", "expected one resource limit or -a"),
        ("-f -- -1", "invalid limit"),
    ] {
        let out = shell(home.path())
            .args(["-c", &format!("ulimit {arguments}")])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1), "{arguments}: {out:?}");
        assert!(out.stdout.is_empty(), "{arguments}: {out:?}");
        assert_eq!(
            out.stderr,
            format!("zledsh: ulimit: {diagnostic}\n").as_bytes()
        );
    }
}

#[test]
fn ulimit_rejects_a_raise_above_the_hard_limit_without_changing_it() {
    let home = tempfile::tempdir().unwrap();
    let output = shell(home.path())
        .args([
            "-c",
            "ulimit -- 64; ulimit; ulimit -H -f; ulimit -S -f 65; printf 'failed:%s\\n' \"$?\"; ulimit -f; ulimit -H -f",
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"64\n64\nfailed:1\n64\n64\n");
    let diagnostic = String::from_utf8(output.stderr).unwrap();
    assert_eq!(diagnostic.lines().count(), 1, "{diagnostic}");
    assert!(diagnostic.starts_with("zledsh: ulimit:"), "{diagnostic}");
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
fn parameter_question_errors_allow_only_the_interactive_shell_to_continue() {
    let home = tempfile::tempdir().unwrap();
    for (mode, code, expected) in [
        ("-c", 2, b"<>\n".as_slice()),
        ("-ic", 0, b"<>\ncontinued\n".as_slice()),
    ] {
        let output = shell(home.path())
            .args([
                mode,
                r#"empty=
printf '<%s>\n' "${empty?unexpected}"
printf '%s' "${empty:?required}"
printf 'continued\n'"#,
            ])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(code), "{output:?}");
        assert_eq!(output.stdout, expected);
        assert_eq!(output.stderr, b"zledsh: empty: required\n");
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
            "alias a='printf unexpected'\nf\n:\nprintf\nif\n{}/probe\nquery:1\nexecute:127\n",
            root.display()
        ),
    );
}

#[test]
fn break_two_exits_exactly_two_lexically_enclosing_loops() {
    let home = tempfile::tempdir().unwrap();
    check(
        home.path(),
        r#"for outer in a b; do
  for middle in one two; do
    for inner in x y; do printf '%s:%s:%s\n' "$outer" "$middle" "$inner"; break 2; done
    printf unexpected
  done
  printf 'status:%s\n' "$?"
done"#,
        "a:one:x\nstatus:0\nb:one:x\nstatus:0\n",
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
fn cd_rejects_empty_targets_and_missing_default_variables_without_moving() {
    let home = tempfile::tempdir().unwrap();
    let out = shell(home.path())
        .args([
            "-c",
            r#"unset HOME OLDPWD
cd || printf 'missing-home\n'
cd - || printf 'missing-oldpwd\n'
HOME=; cd || printf 'empty-home\n'
cd '' || printf 'empty-operand\n'
printf '%s\n' "$PWD""#,
        ])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        format!(
            "missing-home\nmissing-oldpwd\nempty-home\nempty-operand\n{}\n",
            home.path().canonicalize().unwrap().display()
        )
    );
    assert_eq!(String::from_utf8_lossy(&out.stderr).lines().count(), 4);
}

#[test]
fn ignored_loop_and_return_contexts_have_documented_nonzero_diagnostics() {
    let home = tempfile::tempdir().unwrap();
    for source in [
        "break",
        "continue",
        "for i in x; do break 0; done",
        "for i in x; do continue nonsense; done",
        "return",
        "f() { return invalid; }; f",
    ] {
        let out = shell(home.path()).args(["-c", source]).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{source}: {out:?}");
        assert!(
            out.stdout.is_empty() && !out.stderr.is_empty(),
            "{source}: {out:?}"
        );
    }
}

#[test]
fn ulimit_unlimited_and_boundaries_follow_the_inherited_hard_limit() {
    let home = tempfile::tempdir().unwrap();
    let out = shell(home.path())
        .args([
            "-c",
            r#"hard=$(ulimit -H -f)
if [ "$hard" = unlimited ]; then ulimit -S -f unlimited || exit 98; ulimit -S -f; fi
ulimit -S -f 18446744073709551616 2>/dev/null; printf 'overflow:%s\n' "$?"
"#,
        ])
        .output()
        .unwrap();
    assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    assert!(
        [b"overflow:1\n".as_slice(), b"unlimited\noverflow:1\n"].contains(&out.stdout.as_slice())
    );
}

#[test]
fn pathname_trailing_slash_requires_a_directory_and_double_star_is_not_recursive() {
    let home = tempfile::tempdir().unwrap();
    fs::create_dir_all(home.path().join("tree/one/two")).unwrap();
    fs::write(home.path().join("tree/leaf"), "").unwrap();
    fs::write(home.path().join("tree/one/near"), "").unwrap();
    fs::write(home.path().join("tree/one/two/far"), "").unwrap();
    check(
        home.path(),
        "printf '<%s>\\n' tree/*/ tree/**/near tree/**/far",
        "<tree/one/>\n<tree/one/near>\n<tree/**/far>\n",
    );
}

#[test]
fn stdin_flushes_a_final_token_but_rejects_unfinished_constructs() {
    use std::{io::Write, process::Stdio};
    let home = tempfile::tempdir().unwrap();
    for (source, status, stdout) in [
        ("printf '%s' final", 0, b"final".as_slice()),
        (
            "if true; then\nprintf '%s' joined\nfi",
            0,
            b"joined".as_slice(),
        ),
        ("if true; then\nprintf unexpected\n", 2, b"".as_slice()),
    ] {
        let mut child = shell(home.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(source.as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        assert_eq!(out.status.code(), Some(status), "{out:?}");
        assert_eq!(out.stdout, stdout);
        assert_eq!(out.stderr.is_empty(), status == 0, "{out:?}");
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
hash probe printf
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
fn type_describes_names_and_reports_misses_without_skipping_later_operands() {
    let home = tempfile::tempdir().unwrap();
    let output = shell(home.path())
        .args(["-c", "alias demo='printf no'; f() { :; }\ntype -- demo if f : printf missing_type_test /bin/cat"])
        .output().unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(output.stdout, b"demo is an alias for 'printf no'\nif is a reserved word\nf is a shell function\n: is a special builtin\nprintf is a shell builtin\n/bin/cat is /bin/cat\n");
    assert_eq!(
        output.stderr,
        b"zledsh: type: missing_type_test: not found\n"
    );
}

#[test]
fn grammar_recognizes_unquoted_reserved_words_only_in_keyword_positions() {
    let home = tempfile::tempdir().unwrap();
    let reserved = [
        "!", "{", "}", "case", "do", "done", "elif", "else", "esac", "fi", "for", "if", "in",
        "then", "until", "while",
    ];
    for name in reserved {
        std::os::unix::fs::symlink("/usr/bin/true", home.path().join(name)).unwrap();
    }
    let invoke = |source: &str| {
        shell(home.path())
            .env("PATH", ".:/usr/bin:/bin")
            .args(["-c", source])
            .output()
            .unwrap()
    };
    for name in reserved {
        let source = format!("'{name}' && printf '<%s>\\n' {name}");
        let output = invoke(&source);
        assert_eq!(output.status.code(), Some(0), "{source}: {output:?}");
        assert_eq!(output.stdout, format!("<{name}>\n").as_bytes());
        assert!(output.stderr.is_empty(), "{source}: {output:?}");
        for source in [
            format!("{name}; printf wrong"),
            format!("{name} () {{ :; }}"),
        ] {
            let output = invoke(&source);
            assert_ne!(output.status.code(), Some(0), "{source}: {output:?}");
            assert!(output.stdout.is_empty(), "{source}: {output:?}");
            assert!(
                output.stderr.starts_with(b"zledsh:"),
                "{source}: {output:?}"
            );
        }
    }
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
fn xsi_ulimit_cpu_time_uses_seconds_and_respects_soft_and_hard_selection() {
    use std::os::unix::process::CommandExt;

    let home = tempfile::tempdir().unwrap();
    let mut command = shell(home.path());
    // Isolate the fixture's limits to zledsh and its descendants.
    unsafe {
        command.pre_exec(|| {
            let limits = libc::rlimit {
                rlim_cur: 60,
                rlim_max: 120,
            };
            if libc::setrlimit(libc::RLIMIT_CPU, &limits) == 0 {
                Ok(())
            } else {
                Err(std::io::Error::last_os_error())
            }
        });
    }
    let output = command
        .args([
            "-c",
            r#"ulimit -t
ulimit -t -H
ulimit -S -t -- 30 || exit 90
ulimit -S -S -t
ulimit -H -t 90 || exit 91
ulimit -S -t
ulimit -H -t
ulimit -t 45 || exit 92
(ulimit -t; ulimit -H -t)
case "$(ulimit -a)" in
    *'CPU time (1-unit, -t) 45'*) : ;;
    *) exit 93 ;;
esac"#,
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(output.stdout, b"60\n120\n30\n30\n90\n45\n45\n");
    assert!(output.stderr.is_empty(), "{output:?}");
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
printf 'multiple:%s\n' "$?"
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
fn for_and_case_classify_reserved_tokens_by_grammar_position() {
    let home = tempfile::tempdir().unwrap();
    check(
        home.path(),
        r#"
for in in do done in esac if; do printf '<%s>' "$in"; done
case in in in) printf case;; esac
case esac in (esac) printf paren;; esac
case esac in other|esac) printf alternative;; esac
case esac in "esac") printf quoted;; esac
"#,
        "<do><done><in><esac><if>caseparenalternativequoted",
    );
    for source in [
        "for 'name' in item; do printf wrong; done",
        "for name 'in' item; do printf wrong; done",
        "for name 'do' printf wrong; done",
        "for name in item; do printf wrong; 'done'",
        "case item 'in' item) printf wrong;; esac",
        "case esac in esac) printf wrong;; esac",
        "case item in item) printf wrong;; 'esac'",
    ] {
        let output = shell(home.path()).args(["-c", source]).output().unwrap();
        assert_eq!(output.status.code(), Some(2), "{source}: {output:?}");
        assert!(output.stdout.is_empty(), "{source}: {output:?}");
        assert!(
            output.stderr.starts_with(b"zledsh:"),
            "{source}: {output:?}"
        );
    }
}

// POSIX.1-2024 §2.8.1. Run each recoverable-input row in both shell modes.
#[test]
fn consequences_of_shell_errors_by_utility_class_and_mode() {
    let home = tempfile::tempdir().unwrap();
    fs::create_dir(home.path().join("directory")).unwrap();
    let cases = [
        ("syntax", ")", true, true),
        ("special utility", "shift 1", true, false),
        ("special via command", "command shift 1", false, false),
        ("dot read error", ". ./directory", true, false),
        (
            "dot read via command",
            "command . ./directory",
            false,
            false,
        ),
        ("other utility", "cd ./missing", false, false),
        ("special redirection", ": < ./missing", true, true),
        (
            "compound redirection",
            "{ printf wrong; } < ./missing",
            false,
            true,
        ),
        (
            "function redirection",
            "f() { printf wrong; } < ./missing; f",
            false,
            true,
        ),
        ("other redirection", "printf wrong < ./missing", false, true),
        (
            "assignment",
            "readonly fixed=original; fixed=new printf wrong",
            true,
            true,
        ),
        (
            "expansion",
            "unset missing; printf '%s' \"${missing:?required}\"",
            true,
            true,
        ),
        ("command not found", "./missing", false, true),
    ];
    for (label, failure, batch_exits, shell_diagnostic) in cases {
        let source = format!("{failure}\nprintf 'continued:%s\\n' \"$?\"\n");
        let path = home.path().join("commands");
        fs::write(&path, &source).unwrap();
        for (args, interactive) in [
            (["-c", source.as_str()].as_slice(), false),
            (["-ic", source.as_str()].as_slice(), true),
            (["-s"].as_slice(), false),
            (["-is"].as_slice(), true),
            (["./commands"].as_slice(), false),
            (["-i", "./commands"].as_slice(), true),
        ] {
            let out = shell(home.path())
                .env("PS1", "")
                .env("PS2", "")
                .args(args)
                .stdin(fs::File::open(&path).unwrap())
                .output()
                .unwrap();
            let context = format!("{label} {args:?}: {out:?}");
            if !interactive && batch_exits {
                assert!(matches!(out.status.code(), Some(1..=125)), "{context}");
                assert!(out.stdout.is_empty(), "{context}");
            } else {
                assert_eq!(out.status.code(), Some(0), "{context}");
                let status = std::str::from_utf8(&out.stdout)
                    .unwrap()
                    .strip_prefix("continued:")
                    .and_then(|rest| rest.strip_suffix('\n'))
                    .and_then(|rest| rest.parse::<u8>().ok());
                assert!(status.is_some_and(|code| code != 0), "{context}");
                if label == "command not found" {
                    assert_eq!(status, Some(127), "{context}");
                }
            }
            if shell_diagnostic {
                assert!(out.stderr.starts_with(b"zledsh:"), "{context}");
            }
        }
    }
}

#[test]
fn lookup_distinguishes_functions_intrinsics_and_first_path_hit() {
    use std::os::unix::fs::symlink;
    let home = tempfile::tempdir().unwrap();
    for directory in ["first", "second"] {
        fs::create_dir(home.path().join(directory)).unwrap();
    }
    for name in ["cd", "printf", "export", "ordinary"] {
        symlink("/bin/echo", home.path().join("first").join(name)).unwrap();
    }
    symlink("/usr/bin/false", home.path().join("second/ordinary")).unwrap();
    check(
        home.path(),
        r#"PATH=./first:./second
printf() { command printf 'function\n'; }
ordinary() { command printf 'ordinary function\n'; }
printf
command printf 'intrinsic\n'
ordinary
command ordinary first-hit
cd .
export value=kept
command printf '%s\n' "$value"
PATH=./second:./first
command ordinary unexpected
command printf '%s\n' "$?"
./first/printf slash-bypasses-intrinsic
"#,
        "function\nintrinsic\nordinary function\nfirst-hit\nkept\n1\nslash-bypasses-intrinsic\n",
    );
}

#[test]
fn function_headers_require_an_unquoted_name_and_compound_body() {
    let home = tempfile::tempdir().unwrap();
    for invalid in ["'fn'", "f\"n\"", "f\\n", "2fn", "one-two", "a.b", "$name"] {
        let source = format!("{invalid}() {{ : > wrong; }}; : > wrong");
        let out = shell(home.path()).args(["-c", &source]).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{source}: {out:?}");
        assert!(
            out.stdout.is_empty() && !out.stderr.is_empty(),
            "{source}: {out:?}"
        );
        assert!(!home.path().join("wrong").exists());
    }
    for source in ["name(x) { :; }", "name() : > wrong"] {
        let out = shell(home.path()).args(["-c", source]).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{source}: {out:?}");
        assert!(
            out.stdout.is_empty() && !out.stderr.is_empty(),
            "{source}: {out:?}"
        );
        assert!(!home.path().join("wrong").exists());
    }
    check(
        home.path(),
        "_name2 ()\n{ printf '%s' \"$1\"; }\n_name2 valid",
        "valid",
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
"#, "outer", env!("CARGO_BIN_EXE_zledsh")]).output().unwrap();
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

#[test]
fn command_function_takes_precedence_over_the_intrinsic_wrapper() {
    let home = tempfile::tempdir().unwrap();
    check(
        home.path(),
        r#"
command() { printf 'function:<%s>:<%s>\n' "$1" "$2"; }
command -v command
command export sample=~
command -v printf | /bin/cat
unset -f command
printf() { /usr/bin/printf 'shadowed\n'; }
command command printf 'intrinsic\n'
"#,
        "function:<-v>:<command>\nfunction:<export>:<sample=~>\nfunction:<-v>:<printf>\nintrinsic\n",
    );
}

#[test]
fn intrinsic_inventory_dispatches_before_path_and_after_functions() {
    use std::{
        fmt::Write,
        os::unix::fs::{PermissionsExt, symlink},
    };

    let home = tempfile::tempdir().unwrap();
    let root = home.path();
    let tools = root.join("tools");
    fs::create_dir(&tools).unwrap();
    fs::write(root.join("external"), "exit 88\n").unwrap();
    fs::set_permissions(root.join("external"), fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(root.join("input"), "value\n").unwrap();
    fs::write(root.join("sourced"), ":\n").unwrap();
    let required = [
        ("alias", "", 0),
        ("bg", "%1", 1),
        ("cd", ".", 0),
        ("command", "-v :", 0),
        ("fg", "%1", 1),
        ("getopts", "a option -a", 0),
        ("hash", "-r", 0),
        ("jobs", "", 0),
        ("kill", "-s 0 \"$$\"", 0),
        ("read", "value < ./input", 0),
        ("type", ":", 0),
        ("ulimit", "-f", 0),
        ("umask", "", 0),
        ("unalias", "-a", 0),
        ("wait", "", 0),
        // UP: the native fc reports an error without interactive history.
        ("fc", "-l", 1),
    ];
    let additional = [
        ("compgen", "-W alpha -- a", 0),
        ("complete", "-F lookup tool", 0),
        ("dirs", "", 0),
        ("false", "", 1),
        ("local", "variable", 2),
        ("popd", "", 1),
        ("print", "native", 0),
        ("printf", "native", 0),
        ("pushd", ".", 0),
        ("pwd", "", 0),
        ("source", "./sourced", 0),
        ("true", "", 0),
    ];
    let mut source = String::from("PATH=./tools\n");
    let mut expected = String::new();
    for (name, args, code) in required.into_iter().chain(additional) {
        symlink("../external", tools.join(name)).unwrap();
        writeln!(source, "command -v {name}").unwrap();
        writeln!(source, "./tools/{name}; external=$?").unwrap();
        writeln!(source, "({name} {args}) >/dev/null 2>&1; native=$?").unwrap();
        writeln!(source, "{name}() {{ return 47; }}").unwrap();
        writeln!(source, "{name} {args}; overridden=$?").unwrap();
        // Once command itself is shadowed, the function must be removed before
        // the intrinsic wrapper can be used again.
        if name == "command" {
            writeln!(source, "unset -f {name}").unwrap();
        }
        writeln!(
            source,
            "(command {name} {args}) >/dev/null 2>&1; wrapped=$?"
        )
        .unwrap();
        writeln!(source, "unset -f {name}").unwrap();
        writeln!(
            source,
            "printf '%s:%s:%s:%s\\n' \"$external\" \"$native\" \"$overridden\" \"$wrapped\""
        )
        .unwrap();
        writeln!(expected, "{name}\n88:{code}:47:{code}").unwrap();
    }
    check(root, &source, &expected);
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
fn portable_names_are_distinct_from_alias_names_and_inherited_environment_keys() {
    let home = tempfile::tempdir().unwrap();
    let out = shell(home.path())
        .env("_A9", "inherited")
        .env("9A", "not a name")
        .env("dash-name", "not a name")
        .env("é", "not a name")
        .args([
            "-c",
            r#"
printf '%s\n' "$_A9"
_A9=variable
_A9() { printf '%s\n' "$_A9"; }
_A9
alias dash-name='printf alias'
dash-name
set > vars
"#,
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert_eq!(out.stdout, b"inherited\nvariable\nalias");
    assert!(out.stderr.is_empty(), "{out:?}");
    let vars = fs::read_to_string(home.path().join("vars")).unwrap();
    for key in ["9A=", "dash-name=", "é="] {
        assert!(!vars.lines().any(|line| line.starts_with(key)), "{vars}");
    }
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
