use super::*;

#[test]
fn option_listing_reports_state_and_replays_without_resetting_arguments() {
    let home = tempfile::tempdir().unwrap();
    let source = r#"set -- original
set -Cfu -o pipefail
set -o > states
set +o > saved
set +Cfu +o pipefail
. ./saved
printf '%s:%s:%s\n' "$-" "$#" "$1"
false | true
printf '%s\n' "$?"
"#;
    assert_output(
        shell(home.path()).args(["-c", source]).output().unwrap(),
        0,
        "Cfu:1:original\n1\n",
        "",
    );
    let states = fs::read_to_string(home.path().join("states")).unwrap();
    for state in [
        "noclobber on",
        "noglob on",
        "nounset on",
        "pipefail on",
        "errexit off",
    ] {
        assert!(
            states.lines().any(|line| line == state),
            "{state}: {states}"
        );
    }
}

#[test]
fn shift_uses_default_zero_and_explicit_counts_without_changing_zero() {
    let home = tempfile::tempdir().unwrap();
    let source = r#"set -- first second third fourth
shift 0; printf '%s:%s\n' "$#" "$1"
shift; printf '%s:%s\n' "$#" "$1"
shift 2; printf '%s:%s:%s\n' "$0" "$#" "$1"
shift; printf '%s:%s\n' "$0" "$#"
"#;
    assert_output(
        shell(home.path())
            .args(["-c", source, "fixture"])
            .output()
            .unwrap(),
        0,
        "4:first\n3:second\nfixture:1:fourth\nfixture:0\n",
        "",
    );
}

#[test]
fn set_listing_preserves_empty_values_and_trailing_whitespace() {
    let dir = tempfile::tempdir().unwrap();
    assert_output(
        shell(dir.path())
            .args([
                "-c",
                r#"LIST_EMPTY=; LIST_SPACE=$'text \t\n\n'; set > saved"#,
            ])
            .output()
            .unwrap(),
        0,
        "",
        "",
    );
    assert_output(
        shell(dir.path())
            .args([
                "-c",
                r#". ./saved; printf '<%s><%s>' "${LIST_EMPTY-unset}" "$LIST_SPACE""#,
            ])
            .output()
            .unwrap(),
        0,
        "<><text \t\n\n>",
        "",
    );
}

#[test]
fn set_listing_does_not_execute_literal_shell_syntax() {
    let dir = tempfile::tempdir().unwrap();
    let value = r#"'"\$(printf unexpected > marker); `printf surprise` *"#;
    assert_output(
        shell(dir.path())
            .args(["-c", "LIST_LITERAL=$1; set > saved", "set-test", value])
            .output()
            .unwrap(),
        0,
        "",
        "",
    );
    assert_output(
        shell(dir.path())
            .args(["-c", r#". ./saved; printf '%s' "$LIST_LITERAL""#])
            .output()
            .unwrap(),
        0,
        value,
        "",
    );
    assert!(!dir.path().join("marker").exists());
}

#[test]
fn set_listing_round_trips_non_utf8_values() {
    use std::os::unix::ffi::OsStrExt;
    let dir = tempfile::tempdir().unwrap();
    let value = b"text\xff7 ' \t\n\n";
    assert_output(
        shell(dir.path())
            .args(["-c", "LIST_NATIVE=$1; set > saved", "set-test"])
            .arg(std::ffi::OsStr::from_bytes(value))
            .output()
            .unwrap(),
        0,
        "",
        "",
    );
    assert_output_bytes(
        shell(dir.path())
            .args(["-c", r#". ./saved; printf '%s' "$LIST_NATIVE""#])
            .output()
            .unwrap(),
        0,
        value,
        "",
    );
}

// POSIX.1-2024 export -p: the listing can be used as shell input.

#[test]
fn export_p_round_trips_set_and_unset_exports() {
    let dir = tempfile::tempdir().unwrap();
    let source = r#"
EXPORT_INHERITED='updated'
export EXPORT_QUOTED="a 'quote' and
newline" EXPORT_EMPTY= EXPORT_UNSET
unset EXPORT_REMOVED
EXPORT_REMOVED=local
EXPORT_LOCAL=local
export -p > saved
printf 'continued\n'
"#;
    assert_output(
        shell(dir.path())
            .env("EXPORT_INHERITED", "original")
            .env("EXPORT_REMOVED", "original")
            .args(["-c", source])
            .output()
            .unwrap(),
        0,
        "continued\n",
        "",
    );
    let listing = fs::read_to_string(dir.path().join("saved")).unwrap();
    assert!(listing.lines().any(|line| line == "export EXPORT_UNSET"));
    assert!(!listing.contains("EXPORT_REMOVED") && !listing.contains("EXPORT_LOCAL"));
    assert_output(
        shell(dir.path())
            .args([
                "-c",
                r#". ./saved
printf '<%s>\n' "${EXPORT_UNSET-unset}"
/usr/bin/printenv EXPORT_INHERITED
/usr/bin/printenv EXPORT_QUOTED
/usr/bin/printenv EXPORT_EMPTY
EXPORT_UNSET=assigned
/usr/bin/printenv EXPORT_UNSET"#,
            ])
            .output()
            .unwrap(),
        0,
        "<unset>\nupdated\na 'quote' and\nnewline\n\nassigned\n",
        "",
    );
}

#[test]
fn export_p_round_trips_native_bytes_to_child_environment() {
    use std::os::unix::ffi::OsStrExt;
    let dir = tempfile::tempdir().unwrap();
    let value = b"a\xff7\n";
    assert_output(
        shell(dir.path())
            .env("NATIVE", std::ffi::OsStr::from_bytes(value))
            .args(["-c", "export -p > saved"])
            .output()
            .unwrap(),
        0,
        "",
        "",
    );
    assert_output_bytes(
        shell(dir.path())
            .args(["-c", ". ./saved; /usr/bin/printenv NATIVE"])
            .output()
            .unwrap(),
        0,
        b"a\xff7\n\n",
        "",
    );
}

#[test]
fn unset_selects_variable_or_function_without_touching_the_other_namespace() {
    let home = tempfile::tempdir().unwrap();
    let source = r#"dual() { printf '%s\n' function; }
export dual=variable
unset -v -- dual missing
printf '%s\n' "${dual-unset}"
dual
dual=retained
unset -f -- dual missing
command -v dual || printf '%s\n' removed
printf '%s\n' "$dual"
"#;
    assert_output(
        shell(home.path()).args(["-c", source]).output().unwrap(),
        0,
        "unset\nfunction\nremoved\nretained\n",
        "",
    );
}

#[test]
fn unset_without_options_keeps_functions_and_removes_export_attributes() {
    let home = tempfile::tempdir().unwrap();
    let source = r#"dual() { printf '%s\n' function; }
export dual=old
unset dual
unset dual
dual
printf '%s\n' "${dual-unset}"
dual=local
/usr/bin/printenv dual || printf '%s\n' not-exported
"#;
    assert_output(
        shell(home.path()).args(["-c", source]).output().unwrap(),
        0,
        "function\nunset\nnot-exported\n",
        "",
    );
}

#[test]
fn readonly_preserves_values_across_assignment_unset_and_export() {
    let home = tempfile::tempdir().unwrap();
    let output = shell(home.path())
        .args([
            "-c",
            r#"
value="two words'"
readonly fixed=$value missing
readonly -p
( fixed=changed; printf unexpected ) || printf 'assignment blocked\n'
true | unset fixed
printf 'worker status=%s\n' "$?"
command export fixed=changed || printf 'export assignment blocked\n'
export fixed
/usr/bin/printenv fixed
command unset fixed || printf 'unset blocked\n'
printf '<%s>\n' "$fixed" "${missing-unset}"
"#,
        ])
        .output()
        .unwrap();
    assert_output(
        output,
        0,
        "readonly fixed='two words'\\'''\nreadonly missing\nassignment blocked\nworker status=2\nexport assignment blocked\ntwo words'\nunset blocked\n<two words'>\n<unset>\n",
        "zledsh: fixed: read-only variable\nzledsh: unset: fixed: read-only variable\nzledsh: export: fixed: read-only variable\nzledsh: unset: fixed: read-only variable\n",
    );
}

#[test]
fn readonly_p_round_trips_native_empty_and_unset_values() {
    use std::os::unix::ffi::OsStrExt;
    let dir = tempfile::tempdir().unwrap();
    assert_output(
        shell(dir.path())
            .env("NATIVE", std::ffi::OsStr::from_bytes(b"a\xff7\n"))
            .args([
                "-c",
                "WRITABLE=ordinary; readonly NATIVE EMPTY= MISSING; readonly -p > saved",
            ])
            .output()
            .unwrap(),
        0,
        "",
        "",
    );
    let listing = fs::read_to_string(dir.path().join("saved")).unwrap();
    assert!(listing.lines().any(|line| line == "readonly MISSING"));
    assert!(!listing.contains("WRITABLE"));
    assert_output_bytes(
        shell(dir.path())
            .args(["-c", r#". ./saved; printf '<%s><%s><%s>' "${NATIVE-unset}" "${EMPTY-unset}" "${MISSING-unset}""#])
            .output()
            .unwrap(),
        0, b"<a\xff7\n><><unset>", "",
    );
    for (action, diagnostic) in [
        ("NATIVE=new", "NATIVE: read-only variable"),
        ("unset NATIVE", "unset: NATIVE: read-only variable"),
        ("MISSING=new", "MISSING: read-only variable"),
    ] {
        assert_output(
            shell(dir.path())
                .args(["-c", &format!(". ./saved; {action}; printf unexpected")])
                .output()
                .unwrap(),
            2,
            "",
            &format!("zledsh: {diagnostic}\n"),
        );
    }
}

#[test]
fn readonly_rejects_indirect_writes_and_does_not_leak_a_function_local() {
    let home = tempfile::tempdir().unwrap();
    let output = shell(home.path())
        .args([
            "-c",
            r#"
x=outer
f() { local x=inner; readonly x; printf '%s\n' "$x"; }
f
x=2
readonly x y
((x=3, changed=1)) || printf 'arithmetic blocked\n'
( printf '%s' "${y:=value}" ) || printf 'parameter blocked\n'
true | read x || printf 'read blocked\n'
printf '%s:%s\n' "$x" "${changed-unset}"
"#,
        ])
        .output()
        .unwrap();
    assert_output(
        output,
        0,
        "inner\narithmetic blocked\nparameter blocked\nread blocked\n2:unset\n",
        "zledsh: arithmetic command: assignment to a read-only variable\nzledsh: y: read-only variable\nzledsh: read: x: read-only variable\n",
    );
}

// POSIX.1-2024 2.9.1: an empty expansion is not the command name.

#[test]
fn empty_command_words_and_assignment_only_status_follow_expansion() {
    let home = tempfile::tempdir().unwrap();
    let source = r#"unset missing
$missing printf '%s\n' selected
value=$(printf stored; exit 23)
printf '%s:%s\n' "$?" "$value"
first=one second=$first
printf '%s:%s\n' "$?" "$second"
"#;
    assert_output(
        shell(home.path()).args(["-c", source]).output().unwrap(),
        0,
        "selected\n23:stored\n0:one\n",
        "",
    );
}

#[test]
fn assignment_prefixes_have_command_local_scope_except_for_special_builtins() {
    let home = tempfile::tempdir().unwrap();
    let output = shell(home.path())
        .args([
            "-c",
            r#"
x=outer
prefix='two words *'
x=$prefix y=$x /usr/bin/printenv y
x=$prefix /usr/bin/printenv x
printf '%s\n' "$x"
HOME=missing-prefix-directory cd || printf 'cd failed\n'
f() { printf 'function=%s\n' "$x"; x=changed; y=retained; }
x=inner f
printf 'after=%s:%s\n' "$x" "$y"
x=pipe /usr/bin/printenv x | /bin/cat
x=persistent :
x=temporary command :
printf 'final=%s\n' "$x"
"#,
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(output.stdout, b"two words *\ntwo words *\nouter\ncd failed\nfunction=inner\nafter=outer:retained\npipe\nfinal=persistent\n");
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(
        error.starts_with("zledsh: cd: missing-prefix-directory:"),
        "{error}"
    );
    assert_eq!(error.lines().count(), 1);
}

#[test]
fn assignment_prefixes_apply_after_arguments_and_redirections() {
    let home = tempfile::tempdir().unwrap();
    let output = shell(home.path())
        .args([
            "-c",
            r#"
name=before
name=after printf '%s\n' "$name" > "$name"
/bin/cat before
name=retained $missing
printf '%s\n' "$name"
readonly fixed=old
( fixed=new /usr/bin/printenv fixed; printf unexpected ) || printf 'blocked\n'
"#,
        ])
        .output()
        .unwrap();
    assert_output(
        output,
        0,
        "before\nretained\nblocked\n",
        "zledsh: fixed: read-only variable\n",
    );
    assert!(!home.path().join("after").exists());
}

#[test]
fn getopts_tracks_clusters_arguments_boundaries_and_reset() {
    let home = tempfile::tempdir().unwrap();
    let output = shell(home.path())
        .env("OPTIND", "77")
        .args([
            "-c",
            r#"
printf 'initial=%s\n' "$OPTIND"
while getopts ab: opt; do printf '%s:%s\n' "$opt" "${OPTARG-unset}"; done
printf 'end=%s:%s\n' "$opt" "$OPTIND"
shift "$((OPTIND - 1))"
printf 'remaining=%s\n' "$1"
OPTIND=1
getopts ab: opt -abnext
OPTIND=1
getopts ab: opt -b 'two words'
printf '%s:%s:%s\n' "$opt" "$OPTARG" "$OPTIND"
/usr/bin/printenv OPTIND || printf 'not exported\n'
"#,
            "demo",
            "-abvalue",
            "--",
            "operand",
        ])
        .output()
        .unwrap();
    assert_output(
        output,
        0,
        "initial=1\na:unset\nb:value\nend=?:3\nremaining=operand\nb:two words:3\nnot exported\n",
        "",
    );
}

#[test]
fn getopts_reports_missing_and_unknown_options_in_both_modes() {
    let home = tempfile::tempdir().unwrap();
    let output = shell(home.path())
        .args([
            "-c",
            r#"
getopts ':b:' opt -xb
printf '%s:%s:%s\n' "$?" "$opt" "$OPTARG"
getopts ':b:' opt -xb
printf '%s:%s:%s\n' "$?" "$opt" "$OPTARG"
OPTIND=1
getopts 'b:' opt -x -b
printf '%s:%s:%s\n' "$?" "$opt" "${OPTARG-unset}"
getopts 'b:' opt -x -b
printf '%s:%s:%s\n' "$?" "$opt" "${OPTARG-unset}"
readonly opt
getopts b opt -b
printf 'status=%s\n' "$?"
"#,
            "demo",
        ])
        .output()
        .unwrap();
    assert_output(
        output,
        0,
        "0:?:x\n0:::b\n0:?:unset\n0:?:unset\nstatus=2\n",
        "zledsh: demo: getopts: unknown option: -x\nzledsh: demo: getopts: option -b requires an argument\nzledsh: demo: getopts: opt: read-only variable\n",
    );
}

#[test]
fn allexport_marks_assignments_in_their_own_execution_environment() {
    let home = tempfile::tempdir().unwrap();
    let output = shell(home.path())
        .args([
            "-a",
            "-c",
            r#"
printf '%s\n' "$-"
BEFORE=outside
TEMP=value /usr/bin/printenv TEMP
: "${DEFAULT:=default}" "$((NUMBER=42))"
read LINE <<EOF
read
EOF
( WORKER=inside; /usr/bin/printenv WORKER )
set +a
AFTER=not-exported
for name in BEFORE DEFAULT NUMBER LINE; do /usr/bin/printenv "$name"; done
for name in TEMP AFTER WORKER; do /usr/bin/printenv "$name" || :; done
set -o allexport
NAMED=enabled
/usr/bin/printenv NAMED
"#,
        ])
        .output()
        .unwrap();
    assert_output(
        output,
        0,
        "a\nvalue\ninside\noutside\ndefault\n42\nread\nenabled\n",
        "",
    );
}

#[test]
fn nounset_distinguishes_missing_values_and_stops_noninteractive_expansion() {
    let home = tempfile::tempdir().unwrap();
    let output = shell(home.path())
        .args([
            "-u",
            "-c",
            r#"
empty=
printf '<%s>\n' "$empty" "$@" "$*" "${1-default}" "${missing:=set}"
printf '%s\n' "$((0 && absent))"
( printf '%s\n' "$1" ) || printf 'worker failed\n'
set +u
printf '<%s>\n' "$absent"
"#,
        ])
        .output()
        .unwrap();
    assert_output(
        output,
        0,
        "<>\n<>\n<default>\n<set>\n0\nworker failed\n<>\n",
        "zledsh: 1: parameter is unset\n",
    );
    for word in ["$absent", "${#absent}", "${absent#x}", "$((absent + 1))"] {
        let source = format!("printf '%s' \"{word}\"; printf unexpected");
        let output = shell(home.path())
            .args(["-o", "nounset", "-c", &source])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{word}");
        assert!(output.stdout.is_empty(), "{word}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("absent: parameter is unset"),
            "{output:?}"
        );
    }
}

#[test]
fn noexec_checks_later_syntax_without_expansion_or_side_effects() {
    let home = tempfile::tempdir().unwrap();
    let script =
        "printf '%s' \"$(printf unexpected > substitution)\" > redirect\n/bin/touch external\n";
    let output = shell(home.path())
        .args(["-n", "-c", script])
        .output()
        .unwrap();
    assert_output(output, 0, "", "");
    fs::write(home.path().join("bad"), format!("{script}if true; then\n")).unwrap();
    for args in [
        vec!["-n", "bad"],
        vec![
            "-c",
            "printf 'before\\n'; while true; do set -n; done\nif true; then\n",
        ],
    ] {
        let from_script = args[0] == "-n";
        let output = shell(home.path()).args(args).output().unwrap();
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        assert_eq!(
            output.stdout,
            if from_script {
                b"".as_slice()
            } else {
                b"before\n"
            }
        );
        assert!(!output.stderr.is_empty());
    }
    for path in ["substitution", "redirect", "external"] {
        assert!(!home.path().join(path).exists(), "{path}");
    }
}

#[test]
fn shift_errors_are_fatal_only_for_direct_noninteractive_calls() {
    let home = tempfile::tempdir().unwrap();
    for count in ["3", "-1", "nonnumeric"] {
        let source = format!("set -- one two; shift {count}; printf unreachable");
        let output = shell(home.path()).args(["-c", &source]).output().unwrap();
        assert_output(
            output,
            1,
            "",
            "zledsh: shift: expected a valid argument count\n",
        );
    }
    let output = shell(home.path())
        .args([
            "-c",
            r#"
set -- one two
command shift 3 || printf 'status:%s count:%s args:%s,%s\n' "$?" "$#" "$1" "$2"
shift 0
shift
printf 'remaining:%s\n' "$1"
"#,
        ])
        .output()
        .unwrap();
    assert_output(
        output,
        0,
        "status:1 count:2 args:one,two\nremaining:two\n",
        "zledsh: shift: expected a valid argument count\n",
    );
}
