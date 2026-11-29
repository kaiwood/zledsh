use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Output, Stdio},
};

fn shell(home: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_zledsh"));
    command
        .env_clear()
        .env("HOME", home)
        .env("PATH", "/usr/bin:/bin")
        .env("LC_ALL", "C")
        .current_dir(home);
    command
}

fn assert_output(output: Output, status: i32, stdout: &str, stderr: &str) {
    assert_output_bytes(output, status, stdout.as_bytes(), stderr);
}

fn assert_output_bytes(output: Output, status: i32, stdout: &[u8], stderr: &str) {
    assert_eq!(output.status.code(), Some(status), "{output:?}");
    assert_eq!(output.stdout, stdout);
    assert_eq!(output.stderr, stderr.as_bytes());
}

#[test]
fn dollar_quotes_preserve_native_bytes_and_escape_boundaries() {
    let home = tempfile::tempdir().unwrap();
    assert_output_bytes(
        shell(home.path())
            .args([
                "-c",
                r#"printf '<%s>' $'\377' pre$'\3777'$'\001'post $'' $'keep\000discard'"#,
            ])
            .output()
            .unwrap(),
        0,
        b"<\xff><pre\xff7\x01post><><keep>",
        "",
    );
}

// sh OPTIONS (-c), STDIN, and Shell Command Language 2.7.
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
fn shell_pid_is_stable_in_subshells_substitutions_and_pipeline_stages() {
    let home = tempfile::tempdir().unwrap();
    let source = r#"printf '%s:%s\n' "$$" "${$}"
(printf '%s\n' "$$")
printf '%s\n' "$(printf '%s' "${$}")"
printf '%s\n' "$$" | /bin/cat
"#;
    let child = shell(home.path())
        .args(["-c", source])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let pid = child.id();
    assert_output(
        child.wait_with_output().unwrap(),
        0,
        &format!("{pid}:{pid}\n{pid}\n{pid}\n{pid}\n"),
        "",
    );
}

// POSIX.1-2024 2.5.2 and 2.6.2: special symbols also work in braces.
#[test]
fn braced_status_and_background_parameters_match_their_short_forms() {
    let home = tempfile::tempdir().unwrap();
    let source = r#"printf '<%s>\n' "${!-unset}"
false
printf '<%s:%s>\n' "$?" "${?}"
(exit 17) &
[ "${!}" = "$!" ] || exit 99
wait "${!}"
printf '<%s:%s>\n' "${?}" "${?:-unexpected}"
"#;
    assert_output(
        shell(home.path()).args(["-c", source]).output().unwrap(),
        0,
        "<unset>\n<1:1>\n<17:17>\n",
        "",
    );
}

#[test]
fn nested_parameter_defaults_distinguish_unset_and_empty() {
    let home = tempfile::tempdir().unwrap();
    let source = r#"unset RBENV_ROOT
printf '%s\n' "${RBENV_ROOT:-$HOME/.rbenv}/shims"
RBENV_ROOT=
printf '<%s> <%s>\n' "${RBENV_ROOT-fallback}" "${RBENV_ROOT:-fallback}"
"#;
    assert_output(
        shell(home.path()).args(["-c", source]).output().unwrap(),
        0,
        &format!("{}/.rbenv/shims\n<> <fallback>\n", home.path().display()),
        "",
    );
}

// zledsh extension: alias replacement uses the state at the start of the input unit.
#[test]
fn alias_prints_each_requested_definition_even_after_a_missing_name() {
    let home = tempfile::tempdir().unwrap();
    let source = r#"alias a=one b=two
alias -- a missing b || printf '%s\n' partial
alias a=replaced
alias
"#;
    assert_output(
        shell(home.path()).args(["-c", source]).output().unwrap(),
        0,
        "a='one'\nb='two'\npartial\na='replaced'\nb='two'\n",
        "zledsh: alias: missing: alias not found\n",
    );
}

#[test]
fn unalias_processes_every_operand_even_after_a_missing_name() {
    let home = tempfile::tempdir().unwrap();
    let source = r#"alias first='printf unexpected' second='printf unexpected'
unalias -- first missing second || printf '%s\n' partial
alias
alias a=one b=two
unalias -a
alias
"#;
    assert_output(
        shell(home.path()).args(["-c", source]).output().unwrap(),
        0,
        "partial\n",
        "zledsh: unalias: missing: alias not found\n",
    );
}

#[test]
fn simple_aliases_use_the_next_input_unit() {
    let home = tempfile::tempdir().unwrap();
    let source = r#"alias say='printf old'
alias say='printf new'; say
say
alias printf='false'
"printf" ':literal'
unalias printf
printf ':removed'
"#;
    assert_output(
        shell(home.path()).args(["-c", source]).output().unwrap(),
        0,
        "oldnew:literal:removed",
        "",
    );
}

// Shell Command Language 2.9.2, 2.9.3.1 and wait.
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
fn substitution_and_lazy_parameter_defaults() {
    let home = tempfile::tempdir().unwrap();
    let source = r#"word=parent
result=$(word=child; printf '%s\n\n' "$word"; exit 7)
printf '%s:%s:%s\n' "$?" "$result" "$word"
printf '<%s>' $(printf 'a b') "$(printf '%s' "$(printf '%s' ')')")"
printf '%s' "${word:-$(printf wrong > skipped)}"
"#;
    assert_output(
        shell(home.path()).args(["-c", source]).output().unwrap(),
        0,
        "7:child:parent\n<a><b><)>parent",
        "",
    );
    assert!(!home.path().join("skipped").exists());
}

// Shell Command Language 2.9.4: loop conditions and control flow.
// POSIX.1-2024 2.10.2: all four for_clause productions.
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
fn command_p_uses_the_default_lookup_path_without_changing_path() {
    let home = tempfile::tempdir().unwrap();
    let source = r#"PATH=/no-such-zledsh-search-path
command -p env
command -pv env
command -v -p env
printf '%s\n' "$PATH"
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
fn exec_replacement_probe() {
    if std::env::var_os("ZLEDSH_EXEC_PROBE").is_some() {
        println!("exec-pid={}", std::process::id());
        println!("exec-value={}", std::env::var("probe_value").unwrap());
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
fn trap_signal_probe() {
    if let Ok(mode) = std::env::var("ZLEDSH_TRAP_TEST") {
        if mode == "ignored" {
            unsafe { libc::raise(libc::SIGUSR1) };
            return;
        }
        if mode == "wait" {
            std::thread::sleep(std::time::Duration::from_millis(300));
        }
        assert_eq!(unsafe { libc::kill(libc::getppid(), libc::SIGUSR1) }, 0);
        if mode == "two" {
            assert_eq!(unsafe { libc::kill(libc::getppid(), libc::SIGUSR2) }, 0);
        }
        if mode == "wait" {
            std::thread::sleep(std::time::Duration::from_millis(500));
        } else {
            println!("foreground finished");
        }
    }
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
fn continued_function_and_for_names_are_recognized() {
    let home = tempfile::tempdir().unwrap();
    let source = r#"ca\
ll(\
) { printf '<%s>\n' "$1"; }
for it\
em\
 in first second; do ca\
ll "$item"; done
"#;
    assert_output(
        shell(home.path()).args(["-c", source]).output().unwrap(),
        0,
        "<first>\n<second>\n",
        "",
    );
}

#[test]
fn continued_assignment_and_io_number_keep_their_token_classes() {
    let home = tempfile::tempdir().unwrap();
    let source = r#"va\
r\
='two words'
printf '<%s>\n' "$var" >&2
printf '%s\n' output 1\
>&2
printf '<%s>\n' 1\
 >record
"#;
    assert_output(
        shell(home.path()).args(["-c", source]).output().unwrap(),
        0,
        "",
        "<two words>\noutput\n",
    );
    assert_eq!(fs::read(home.path().join("record")).unwrap(), b"<1>\n");
}

// POSIX.1-2024 2.2.1, 2.3.1, and 2.4: a continuation is not quoting.
#[test]
fn continued_reserved_words_and_alias_names_use_logical_tokens() {
    let home = tempfile::tempdir().unwrap();
    let source = r#"alias say='printf "<%s>\n" ' item='expanded'
i\
f false; th\
en printf wrong; el\
if true; then sa\
y \
  it\
em; el\
se printf wrong; f\
i
printf '<%s>\n' "$(sa\
y 'item')"
"#;
    assert_output(
        shell(home.path()).args(["-c", source]).output().unwrap(),
        0,
        "<expanded>\n<<item>>\n",
        "",
    );
}

#[test]
fn aliases_supply_shell_tokens_and_see_the_complete_command_boundary() {
    let home = tempfile::tempdir().unwrap();
    let output = shell(home.path())
        .args([
            "-c",
            r#"
alias save='printf "%s\n" saved > record; /bin/cat record'
save
alias collect='printf "%s\n" joined |'
collect /bin/cat
alias start='if true; then'
start printf '%s\n' conditional; fi
alias content='printf "%s\n" old'
alias content='printf "%s\n" new'; content
content
"#,
        ])
        .output()
        .unwrap();
    assert_output(output, 0, "saved\njoined\nconditional\nold\nnew\n", "");
    assert_eq!(fs::read(home.path().join("record")).unwrap(), b"saved\n");
}

#[test]
fn aliases_preserve_heredoc_bodies_and_stop_recursive_replacements() {
    let home = tempfile::tempdir().unwrap();
    let output = shell(home.path())
        .args([
            "-c",
            r#"
alias first='second' second='printf "<%s>\n" '
alias thing='expanded'
first thing
first 'thing'
alias document='/bin/cat <<EOF'
document
first thing
EOF
printf '<%s>\n' "$(first thing)"
loop() { printf '%s\n' 'recursion stopped'; }
alias loop='cycle' cycle='loop'
loop
"#,
        ])
        .output()
        .unwrap();
    assert_output(
        output,
        0,
        "<expanded>\n<thing>\nfirst thing\n<<expanded>>\nrecursion stopped\n",
        "",
    );
}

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
                "PATH=first:second; . -- setup; printf '%s' \"$state\"",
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

#[test]
fn aliases_inside_substitutions_respect_here_document_bodies() {
    let home = tempfile::tempdir().unwrap();
    let output = shell(home.path())
        .args([
            "-c",
            r#"
alias doc='again' again='/bin/cat <<EOF'
printf '<%s>\n' "$(doc
)
$(printf nested)
EOF
)"
alias outer='printf "%s\n" "$(printf from-alias)"'
outer
alias loop='cycle' cycle='loop'
loop() { printf loop; }
printf '<%s>\n' "$(loop)"
"#,
        ])
        .output()
        .unwrap();
    assert_output(output, 0, "<)\nnested>\nfrom-alias\n<loop>\n", "");
}

#[test]
fn a_substitution_requires_a_closing_token_in_its_original_input() {
    let home = tempfile::tempdir().unwrap();
    let output = shell(home.path())
        .args([
            "-c",
            "alias close='printf unexpected; )'\nprintf '%s' \"$(close)\"\n",
        ])
        .output()
        .unwrap();
    assert_output(
        output,
        2,
        "",
        "zledsh: command substitution cannot end inside an alias replacement\n",
    );
}

// POSIX.1-2024 §§2.9.1.2 and 2.15: command suppresses special-builtin
// assignment persistence, but not the assignment's utility environment.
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
