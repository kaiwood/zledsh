use super::*;

#[test]
fn conditionals_in_command_and_redirected_input() {
    let home = tempfile::tempdir().unwrap();
    let source = r#"if /usr/bin/false; then
  printf wrong > skipped
elif /usr/bin/true; then
  if /usr/bin/true; then selected=right; else selected=wrong; fi
fi
printf '%s:%s\n' "$selected" "$?"
if /usr/bin/false; then printf wrong; fi
printf '%s\n' "$?"
"#;
    assert_output(
        shell(home.path()).args(["-c", source]).output().unwrap(),
        0,
        "right:0\n0\n",
        "",
    );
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
    assert_output(child.wait_with_output().unwrap(), 0, "right:0\n0\n", "");
    assert!(!home.path().join("skipped").exists());
}

// Shell Command Language 2.9.2 and 2.9.3: status, precedence, and laziness.
// The last stage drains the pipe before returning 1, so the producer cannot race a close.

#[test]
fn boolean_lists_short_circuit_with_pipeline_status() {
    let home = tempfile::tempdir().unwrap();
    let source = r#"false && printf wrong > skipped || printf fallback
true || printf wrong > skipped && printf ':left'
if ! printf hidden | /usr/bin/grep -q '^never$' &&
  true; then printf ':negated'; fi
! true
printf ':%s' "$?"
"#;
    assert_output(
        shell(home.path()).args(["-c", source]).output().unwrap(),
        0,
        "fallback:left:negated:1",
        "",
    );
    assert!(!home.path().join("skipped").exists());
}

// Shell Command Language 2.6.2 and 2.6.3: lazy defaults and nested substitution.

#[test]
fn for_headers_accept_inline_do_and_linebreak_before_in() {
    let home = tempfile::tempdir().unwrap();
    let source = r#"set -- first second
for item do printf '%s\n' "$item"; done
for item
 do printf '%s\n' "$item"; done
for item
 in listed words
 do printf '%s\n' "$item"; done
for item
 in; do printf unexpected; done
"#;
    assert_output(
        shell(home.path()).args(["-c", source]).output().unwrap(),
        0,
        "first\nsecond\nfirst\nsecond\nlisted\nwords\n",
        "",
    );
}

// POSIX.1-2024 break/continue: an excessive level targets the outermost loop.

#[test]
fn loop_control_clamps_excessive_levels_to_the_outermost_loop() {
    let home = tempfile::tempdir().unwrap();
    let source = r#"for x in a b; do
    for y in inner; do printf '%s\n' "$x"; continue 999999999999999999999999999999; done
    printf unexpected
 done
for x in c d; do
    while true; do printf '%s\n' "$x"; break 99; done
    printf unexpected
 done
printf 'done:%s\n' "$?"
"#;
    assert_output(
        shell(home.path()).args(["-c", source]).output().unwrap(),
        0,
        "a\nb\nc\ndone:0\n",
        "",
    );
}

#[test]
fn loop_control_defaults_to_the_innermost_loop() {
    let home = tempfile::tempdir().unwrap();
    let source = r#"for x in a b; do
    for y in one two; do printf '%s:%s\n' "$x" "$y"; continue; printf unexpected; done
    for y in one two; do printf '%s:%s\n' "$x" "$y"; break; done
    printf 'tail:%s\n' "$x"
 done
"#;
    assert_output(
        shell(home.path()).args(["-c", source]).output().unwrap(),
        0,
        "a:one\na:two\na:one\ntail:a\nb:one\nb:two\nb:one\ntail:b\n",
        "",
    );
}

#[test]
fn compound_commands_report_selected_body_status_or_zero() {
    let home = tempfile::tempdir().unwrap();
    let source = r#"for item in; do exit 98; done; printf 'empty-for:%s\n' "$?"
for item in first last; do printf '%s:' "$item"; (exit 7); done
printf 'for:%s\n' "$?"
while false; do exit 98; done; printf 'empty-while:%s\n' "$?"
until true; do exit 98; done; printf 'empty-until:%s\n' "$?"
flag=before
while [ "$flag" = before ]; do flag=after; (exit 8); done
printf 'while:%s\n' "$?"
until [ "$flag" = done ]; do flag=done; (exit 9); done
printf 'until:%s\n' "$?"
if false; then exit 98; elif true; then (exit 10); else exit 98; fi
printf 'if:%s\n' "$?"
if false; then exit 98; fi; printf 'empty-if:%s\n' "$?"
case missing in found) exit 98;; esac; printf 'no-match:%s\n' "$?"
case found in found) (exit 11); esac; printf 'case:%s\n' "$?"
"#;
    assert_output(
        shell(home.path()).args(["-c", source]).output().unwrap(),
        0,
        "empty-for:0\nfirst:last:for:7\nempty-while:0\nempty-until:0\nwhile:8\nuntil:9\nif:10\nempty-if:0\nno-match:0\ncase:11\n",
        "",
    );
}

#[test]
fn loops_keep_state_and_control_nested_iterations() {
    let home = tempfile::tempdir().unwrap();
    let source = r#"for item; do
  if [ "$item" = skip ]; then continue; fi
  if [ "$item" = stop ]; then break; fi
  printf '%s' "$item"
done
for outer in 1 2; do
  for inner in x y; do
    printf ':%s%s' "$outer" "$inner"
    continue 2
  done
  printf wrong
done
value=start
while [ "$value" = start ]; do value=next; done
until [ "$value" = done ]; do value=done; done
for item in; do printf wrong; done
printf ':%s:%s' "$value" "$?"
"#;
    assert_output(
        shell(home.path())
            .args(["-c", source])
            .args(["fixture", "a b", "skip", "c", "stop", "wrong"])
            .output()
            .unwrap(),
        0,
        "a bc:1x:2x:done:0",
        "",
    );
}

// zledsh extension: local scope. Positional parameters and return: 2.9.5.
// POSIX.1-2024 2.9.5: a function body can be any standard compound command.

#[test]
fn functions_accept_compound_bodies_and_defer_their_redirections() {
    let home = tempfile::tempdir().unwrap();
    let source = r#"value=parent
isolated() (value=child; printf '<%s:%s>\n' "$0" "$1")
choose() if true; then printf '%s\n' "$1"; fi >"$destination"
select_word() case $1 in word) printf '%s\n' matched;; esac
iterate() for item do printf '%s\n' "$item"; done
printf '%s\n' "$?"
[ ! -e record ] || exit 98
destination=record
choose first
choose second
isolated arg
select_word word
iterate one two
printf '%s:%s\n' "$value" "$1"
"#;
    assert_output(
        shell(home.path())
            .args(["-c", source, "fixture", "original"])
            .output()
            .unwrap(),
        0,
        "0\n<fixture:arg>\nmatched\none\ntwo\nparent:original\n",
        "",
    );
    assert_eq!(fs::read(home.path().join("record")).unwrap(), b"second\n");
}

#[test]
fn functions_restore_locals_and_arguments() {
    let home = tempfile::tempdir().unwrap();
    let source = r#"value=outside
show() {
  local value="${1:-fallback}"
  if [ "$#" -gt 0 ]; then shift; fi
  printf '%s:%s' "$value" "$#"
  return 7
  printf wrong
}
show direct extra
printf ':%s:%s:%s\n' "$?" "$value" "$1"
reply=$(show 'two words' extra)
printf '%s:%s:%s:%s' "$?" "$reply" "$value" "$1"
"#;
    assert_output(
        shell(home.path())
            .args(["-c", source])
            .args(["fixture", "caller"])
            .output()
            .unwrap(),
        0,
        "direct:1:7:outside:caller\n7:two words:1:outside:caller",
        "",
    );
}

// Shell Command Language 2.9.4.3: first match and lazy arms.

#[test]
fn case_selects_the_first_match_and_expands_only_the_chosen_body() {
    let home = tempfile::tempdir().unwrap();
    let source = r#"value=rehash
case "$value" in
  shell|rehash) printf 'first';;
  *) printf wrong > skipped;;
esac
printf ':%s' "$(case x in (x) printf yes;; esac)"
unset value
printf ':%s' "${value+x}"
value=
printf ':%s:%s' "${value+x}" "${value:+x}"
"#;
    assert_output(
        shell(home.path()).args(["-c", source]).output().unwrap(),
        0,
        "first:yes::x:",
        "",
    );
    assert!(!home.path().join("skipped").exists());
}

#[test]
fn case_patterns_match_text_without_pathname_rules() {
    let home = tempfile::tempdir().unwrap();
    let source = r#"
pattern='.*[0-9]'
case '/.app/7' in
  '/.*[0-9]') printf wrong;;
  /$pattern) printf 'matched\n';;
  *) printf wrong;;
esac
case 'a*b' in
  a\*b|x?) printf 'literal\n';;
  *) printf wrong;;
esac
case '.hidden' in [!x]hidden) printf 'leading dot\n';; esac
case 'a/b' in a?b) printf 'slash\n';; esac
case 'a*b' in
  a*b) printf 'first\n';;
  "$(printf wrong > skipped)") printf wrong;;
esac
"#;
    assert_output(
        shell(home.path()).args(["-c", source]).output().unwrap(),
        0,
        "matched\nliteral\nleading dot\nslash\nfirst\n",
        "",
    );
    assert!(!home.path().join("skipped").exists());
}

// POSIX.1-2024 2.9.4.1: brace grouping uses the current shell environment.

#[test]
fn brace_group_runs_in_the_live_shell() {
    let home = tempfile::tempdir().unwrap();
    fs::create_dir(home.path().join("child")).unwrap();
    let source = r#"
value=outside
{ value=inside; cd child; { printf '%s:' "$value"; false; }; } || printf 'failed:'
printf '%s:' "$value"
pwd
"#;
    assert_output(
        shell(home.path()).args(["-c", source]).output().unwrap(),
        0,
        &format!(
            "inside:failed:inside:{}\n",
            home.path().join("child").canonicalize().unwrap().display()
        ),
        "",
    );
}

// POSIX.1-2024 2.9.4.1 and 2.13: a subshell inherits the live environment
// and open descriptors, but its changes and exit do not escape the group.

#[test]
fn parenthesized_group_isolates_state_and_exit() {
    let home = tempfile::tempdir().unwrap();
    fs::create_dir(home.path().join("child")).unwrap();
    let source = r#"
value=outer
send() { printf '%s\n' "$value" >&3; }
run() {
    ( value=inner; cd child; send; printf 'pwd:%s\n' "$(pwd)"; printf 'redirected\n' 3>local-file >&3; exit 17; printf wrong )
    printf 'status:%s value:%s\n' "$?" "$value"
    send
}
run 3>shared
pwd
printf 'captured:%s\n' "$( (printf nested) )"
"#;
    let output = shell(home.path()).args(["-c", source]).output().unwrap();
    let root = home.path().canonicalize().unwrap();
    assert_output(
        output,
        0,
        &format!(
            "pwd:{}/child\nstatus:17 value:outer\n{}\ncaptured:nested\n",
            root.display(),
            root.display()
        ),
        "",
    );
    assert_eq!(fs::read(root.join("shared")).unwrap(), b"inner\nouter\n");
    assert_eq!(
        fs::read(root.join("child/local-file")).unwrap(),
        b"redirected\n"
    );
}

#[test]
fn case_terminators_can_span_continued_lines() {
    let dir = tempfile::tempdir().unwrap();
    let source = concat!(
        "case first in\n",
        " first) printf '%s\\n' first ;\\\n&\n",
        " other) printf '%s\\n' second ;\\\n;\n",
        " *) printf '%s\\n' unexpected ;;\n",
        "esac\n",
    );
    assert_output(
        shell(dir.path()).args(["-c", source]).output().unwrap(),
        0,
        "first\nsecond\n",
        "",
    );
}

#[test]
fn case_fallthrough_runs_bodies_without_expanding_their_patterns() {
    let home = tempfile::tempdir().unwrap();
    let source = r#"
case yes in
  no) printf wrong ;&
  yes) printf first ;&
  "$(printf wrong > skipped)") printf ':next'; false ;&
  unused) ;;
  *) printf wrong ;;
esac
printf ':%s\n' "$?"
"#;
    assert_output(
        shell(home.path()).args(["-c", source]).output().unwrap(),
        0,
        "first:next:1\n",
        "",
    );
    assert!(!home.path().join("skipped").exists());
}

#[test]
fn for_and_case_preserve_status_until_a_body_runs() {
    let home = tempfile::tempdir().unwrap();
    for (source, status) in [
        ("false; for item in one; do exit; done", 1),
        ("false; case yes in yes) exit;; esac", 1),
        ("false; case yes in yes) ;& other) exit;; esac", 1),
        ("false; for item in; do exit 9; done", 0),
        ("false; case yes in no) exit 9;; esac", 0),
        ("false; case yes in yes) ;; esac", 0),
    ] {
        assert_output(
            shell(home.path()).args(["-c", source]).output().unwrap(),
            status,
            "",
            "",
        );
    }
}

#[test]
fn readonly_for_assignment_stops_noninteractive_execution() {
    let home = tempfile::tempdir().unwrap();
    let source = r#"
trap 'printf "exit:%s\n" "$?"' EXIT
readonly item=old
for item in new; do printf body; done
printf 'after:%s:%s\n' "$?" "$item"
"#;
    for (mode, status, stdout) in [("-c", 2, "exit:2\n"), ("-ic", 0, "after:2:old\nexit:0\n")] {
        assert_output(
            shell(home.path()).args([mode, source]).output().unwrap(),
            status,
            stdout,
            "zledsh: item: read-only variable\n",
        );
    }
}

#[test]
fn arithmetic_command_sets_status_and_updates_live_variables() {
    let home = tempfile::tempdir().unwrap();
    let source = r#"
count=1
(( count -= 1 )) || printf 'zero:%s\n' "$count"
if (( count += 4 )); then printf 'nonzero:%s\n' "$count"; fi
(( 0 && (count = 99) ))
printf 'short:%s value:%s\n' "$?" "$count"
(( 1 / 0 ))
printf 'error:%s value:%s\n' "$?" "$count"
"#;
    assert_output(
        shell(home.path()).args(["-c", source]).output().unwrap(),
        0,
        "zero:0\nnonzero:4\nshort:1 value:4\nerror:1 value:4\n",
        "zledsh: arithmetic command: invalid arithmetic division\n",
    );
}

#[test]
fn errexit_uses_pipeline_status_and_respects_tested_lists() {
    let home = tempfile::tempdir().unwrap();
    let output = shell(home.path())
        .args([
            "-ec",
            r#"
f() { false; printf 'function\n'; }
if false; printf 'condition\n'; then :; fi
while false; do printf 'unexpected\n'; done
until true; do printf 'unexpected\n'; done
! true
false && printf 'unexpected\n'
{ false && :; }
f && printf 'tested\n'
( false; printf 'subshell\n' ) && :
( false; printf 'unexpected\n' ) | /bin/cat
printf '<%s>\n' "$(false; printf unexpected)"
set -o pipefail
exit 7 | true
printf 'unexpected\n'
"#,
        ])
        .output()
        .unwrap();
    assert_output(output, 7, "condition\nfunction\ntested\nsubshell\n<>\n", "");
}

#[test]
fn errexit_checks_the_final_and_or_command_and_can_be_disabled() {
    let home = tempfile::tempdir().unwrap();
    for (source, status, stdout) in [
        ("set -e; true && false; printf unexpected", 1, ""),
        ("set -e; (false && :); printf unexpected", 1, ""),
        ("set -e; value=$(exit 9); printf unexpected", 9, ""),
        (
            "set -e; set +o errexit; false; printf continued",
            0,
            "continued",
        ),
    ] {
        let output = shell(home.path()).args(["-c", source]).output().unwrap();
        assert_output(output, status, stdout, "");
    }
}

#[test]
fn double_brackets_use_patterns_without_field_splitting_and_short_circuit() {
    let home = tempfile::tempdir().unwrap();
    fs::write(home.path().join("two words"), b"content").unwrap();
    let output = shell(home.path())
        .args([
            "-c",
            r#"
name='two words'
pattern='two*'
[[ -f $name && $name == $pattern && $name != "$pattern" ]] && printf 'matched\n'
[[ a < z && ( ! -z $name || ${missing:?unexpected} ) ]] && printf 'ordered\n'
[[ 2 + 1 ]] || printf 'unexpected\n'
"#,
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert_eq!(output.stdout, b"matched\nordered\n");
    assert!(String::from_utf8_lossy(&output.stderr).contains("expected ]]"));
}

#[test]
fn double_brackets_support_numeric_comparisons_regex_and_pipeline_status() {
    let home = tempfile::tempdir().unwrap();
    let output = shell(home.path())
        .args([
            "-c",
            r#"
n=2
regex='^a(b|c)+$'
[[ n+1 -eq 3 && abc =~ $regex ]] && printf 'true\n'
[[ abc =~ "$regex" ]]
printf 'quoted=%s\n' "$?"
set -o pipefail
[[ -z $n ]] | true
printf 'pipeline=%s\n' "$?"
invalid='['
[[ a =~ $invalid ]]
printf 'invalid=%s\n' "$?"
"#,
        ])
        .output()
        .unwrap();
    assert_output(
        output,
        0,
        "true\nquoted=1\npipeline=1\ninvalid=2\n",
        "zledsh: [[: invalid regular expression\n",
    );
}

#[test]
fn return_unwinds_only_the_innermost_sourced_file_or_function() {
    let home = tempfile::tempdir().unwrap();
    fs::write(
        home.path().join("inner"),
        "printf 'inner:%s\n' \"$1\"\nreturn 7\nprintf unreachable\n",
    )
    .unwrap();
    fs::write(home.path().join("outer"), ". ./inner nested || printf 'inner-status:%s\n' \"$?\"\nprintf 'outer:%s\n' \"$1\"\nfalse\nreturn\nprintf unreachable\n").unwrap();
    let output = shell(home.path())
        .args([
            "-c",
            r#"
set -- caller
. ./outer top || printf 'outer-status:%s\n' "$?"
f() {
    . ./inner function || printf 'source-status:%s\n' "$?"
    printf 'function:%s\n' "$1"
    return 9
}
f arg || printf 'function-status:%s\n' "$?"
printf 'caller:%s\n' "$1"
"#,
        ])
        .output()
        .unwrap();
    assert_output(
        output,
        0,
        "inner:nested\ninner-status:7\nouter:top\nouter-status:1\ninner:function\nsource-status:7\nfunction:arg\nfunction-status:9\ncaller:caller\n",
        "",
    );
}
