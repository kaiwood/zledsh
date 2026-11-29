use super::*;

// Issue 8 §2.6.3: preserve captured output except for trailing newlines.
#[test]
fn assigns_more_than_sixteen_mib_from_command_substitution() {
    let home = tempfile::tempdir().unwrap();
    let mut expected = vec![b'x'; 17 * 1024 * 1024];
    expected[1] = b'\n';
    let mut payload = expected.clone();
    payload.extend_from_slice(b"\n\n\n");
    fs::write(home.path().join("payload"), payload).unwrap();
    check(
        home.path(),
        r#"set -e
value=$(/bin/cat payload)
printf '%s\n' "${#value}"
print -rn -- "$value" > captured"#,
        "17825792\n",
    );
    assert_eq!(fs::read(home.path().join("captured")).unwrap(), expected);
}

// Issue 8 §2.6.3 permits nested substitution, including mixed forms.
#[test]
fn command_substitution_crosses_the_old_depth_limit() {
    let home = tempfile::tempdir().unwrap();
    for depth in [15, 16, 17, 33] {
        let source = format!(
            "set -e; {}print -rn ok{}\n",
            "value=$(".repeat(depth),
            "); print -rn -- \"$value\"".repeat(depth),
        );
        check(home.path(), &source, "ok");
    }
    let source = format!(
        "set -e; value=`{}print -rn ok{}`; print -rn -- \"$value\"",
        "value=$(".repeat(16),
        "); print -rn -- \"$value\"".repeat(16),
    );
    check(home.path(), &source, "ok");
    // These substitutions arise at execution time, not from nested syntax.
    check(
        home.path(),
        r#"set -e
f() {
    if [ "$1" = 0 ]; then print -rn ok
    else value=$(f "$(($1-1))"); print -rn -- "$value"
    fi
}
f 17"#,
        "ok",
    );
}

// Issue 8 §2.9.4 and §2.10.2 allow a compound list inside a compound command.
#[test]
fn compound_commands_cross_the_old_depth_limit() {
    let home = tempfile::tempdir().unwrap();
    for depth in [31, 32, 33, 96] {
        let source = format!("{}print -rn ok{}", "{ ".repeat(depth), "; }".repeat(depth));
        check(home.path(), &source, "ok");
        // The same AST also has to survive transfer to a native worker.
        check(home.path(), &format!("( {source} )"), "ok");
    }
}

// Issue 8 §2.6.2 expands parameter expansions within an operative word.
#[test]
fn parameter_expansion_crosses_the_old_depth_limit() {
    let home = tempfile::tempdir().unwrap();
    for depth in [31, 32, 33, 64] {
        let source = format!(
            "unset missing; printf '%s' \"{}ok{}\"",
            "${missing:-".repeat(depth),
            "}".repeat(depth),
        );
        check(home.path(), &source, "ok");
    }
}

#[test]
fn deeply_nested_source_does_not_crash_when_stack_space_runs_out() {
    let home = tempfile::tempdir().unwrap();
    let depth = 16_384;
    for (open, close) in [("{ ", "; }"), ("value=$(", ")"), ("${missing:-", "}")] {
        let source = format!("{}:{}\n", open.repeat(depth), close.repeat(depth));
        fs::write(home.path().join("deep"), &source).unwrap();
        let out = shell(home.path()).args(["-n", "deep"]).output().unwrap();
        assert!(out.stdout.is_empty(), "{open}: {out:?}");
        // The successful depth depends on the OS stack and build profile.
        match out.status.code() {
            Some(0) => assert!(out.stderr.is_empty(), "{open}: {out:?}"),
            Some(2) => assert!(
                String::from_utf8_lossy(&out.stderr).contains("shell stack space exhausted"),
                "{open}: {out:?}"
            ),
            _ => panic!("{open}: {out:?}"),
        }
    }
}

#[cfg(target_os = "linux")]
#[test]
fn lowering_the_stack_limit_refreshes_the_resource_guard() {
    let home = tempfile::tempdir().unwrap();
    let source = format!(
        "ulimit -S -s 384 || exit 1\n{}:{}\n",
        "{ ".repeat(2048),
        "; }".repeat(2048)
    );
    fs::write(home.path().join("deep"), source).unwrap();
    let out = shell(home.path()).arg("deep").output().unwrap();
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert!(out.stdout.is_empty(), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("shell stack space exhausted"),
        "{out:?}"
    );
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

// Issue 8 §2.9.5 and the eval and dot descriptions require current-shell
// execution. Exercise each path independently across the former shared cap.
#[test]
fn recursive_functions_eval_and_dot_cross_the_old_depth_limit() {
    let home = tempfile::tempdir().unwrap();
    fs::write(
        home.path().join("recurse"),
        r#"
visits=$((visits + 1))
if [ "$visits" -lt "$limit" ]; then . ./recurse; else return 19; fi
"#,
    )
    .unwrap();
    for depth in [31, 32, 33, 64] {
        let source = format!(
            r#"
limit={depth}
recurse() {{
    visits=$((visits + 1))
    if [ "$1" -gt 1 ]; then recurse "$(( $1 - 1 ))"; else return 17; fi
}}
visits=0
set -- caller
recurse "$limit"
printf 'function:%s:%s:%s\n' "$?" "$visits" "$1"
visits=0
code='visits=$((visits + 1)); if [ "$visits" -lt "$limit" ]; then eval "$code"; else (exit 18); fi'
eval "$code"
printf 'eval:%s:%s\n' "$?" "$visits"
visits=0
. ./recurse
printf 'dot:%s:%s\n' "$?" "$visits"
"#
        );
        check(
            home.path(),
            &source,
            &format!("function:17:{depth}:caller\neval:18:{depth}\ndot:19:{depth}\n"),
        );
    }
}

#[cfg(target_os = "linux")]
#[test]
fn recursive_calls_report_stack_exhaustion_without_crashing() {
    let home = tempfile::tempdir().unwrap();
    fs::write(home.path().join("recurse"), ". ./recurse\n").unwrap();
    for recurse in [
        "f() { f; }; f",
        "code='eval \"$code\"'; eval \"$code\"",
        ". ./recurse",
    ] {
        let out = shell(home.path())
            .args(["-c", &format!("ulimit -S -s 512 || exit 99\n{recurse}")])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2), "{recurse}: {out:?}");
        assert!(out.stdout.is_empty(), "{recurse}: {out:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("shell stack space exhausted"),
            "{recurse}: {out:?}"
        );
    }
}

// Issue 8 §2.6 permits brace expansion only at an opening brace that does
// not immediately follow an unquoted dollar sign in the original word.
#[test]
fn brace_expansion_keeps_dollar_adjacent_braces_literal() {
    let home = tempfile::tempdir().unwrap();
    check(
        home.path(),
        r#"
set -- $${a,b}
printf 'argc:%s\n' "$#"
case $1 in "$$"'{a,b}') printf 'literal\n';; esac
set -- ${$}{a,b}
printf 'argc:%s\n' "$#"
case $1:$2 in "$$"a:"$$"b) printf 'braced-pid\n';; esac
set -- \${a,b}
printf '<%s>\n' "$@"
"#,
        "argc:1\nliteral\nargc:2\nbraced-pid\n<$a>\n<$b>\n",
    );
}

// Issue 8 §2.3.1: recursively consider eligible tokens, but do not
// substitute a token produced by expanding the same alias earlier.
#[test]
fn acyclic_alias_expansion_crosses_the_old_limit() {
    let home = tempfile::tempdir().unwrap();
    for count in [63, 64, 65, 256] {
        let mut source = (0..count - 1)
            .map(|i| format!("alias chain{i}=chain{}\n", i + 1))
            .collect::<String>();
        source.push_str(&format!("alias chain{}='printf ok'\n", count - 1));
        source.push_str("chain0\nprintf ':%s' \"$(chain0)\"\n");
        check(home.path(), &source, "ok:ok");
    }
}

// Issue 8 §2.6.4: grouping, assignment, and short-circuit evaluation apply
// inside arithmetic expansion, not just the standalone arithmetic extension.
#[test]
fn arithmetic_grouping_crosses_the_old_limit() {
    let home = tempfile::tempdir().unwrap();
    for depth in [63, 64, 65, 512] {
        let open = "(".repeat(depth);
        let close = ")".repeat(depth);
        let source = format!(
            "x=0; printf '%s:%s:%s' \"$(( {open}x=7{close} ))\" \"$(( 0 && {open}(x=99)/0{close} ))\" \"$x\""
        );
        check(home.path(), &source, "7:0:7");
        // Invalid only after expansion: a literal could instead be a subshell.
        let invalid = format!("bad=1+; printf '%s' \"$(( {open}$bad{close} ))\"");
        let out = shell(home.path()).args(["-c", &invalid]).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{out:?}");
        assert!(out.stdout.is_empty(), "{out:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("expected arithmetic operand"),
            "{out:?}"
        );
    }
}

#[cfg(target_os = "linux")]
#[test]
fn arithmetic_and_alias_generated_syntax_report_stack_exhaustion() {
    let home = tempfile::tempdir().unwrap();
    let arithmetic = format!(
        "printf '%s' \"$(( {}1{} ))\"",
        "(".repeat(8192),
        ")".repeat(8192)
    );
    let aliased = format!(
        "alias deep='{}:{}'\ndeep",
        "{ ".repeat(2048),
        "; }".repeat(2048)
    );
    for (name, source) in [("arithmetic", arithmetic), ("alias", aliased)] {
        let program = format!("ulimit -S -s 512 || exit 99\n{source}");
        let out = shell(home.path()).args(["-c", &program]).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{name}: {out:?}");
        assert!(out.stdout.is_empty(), "{name}: {out:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("shell stack space exhausted"),
            "{name}: {out:?}"
        );
    }
}

// Dot and return must still recognize the innermost source past 255 calls.
#[test]
fn deeply_sourced_return_crosses_the_old_counter_width() {
    let home = tempfile::tempdir().unwrap();
    for i in 0..256 {
        fs::write(
            home.path().join(format!("source{i}")),
            format!(". ./source{}\n", i + 1),
        )
        .unwrap();
    }
    fs::write(home.path().join("source256"), "return 17\nprintf wrong\n").unwrap();
    for first in [2, 1, 0] {
        check(
            home.path(),
            &format!(". ./source{first}; printf 'status:%s' \"$?\""),
            "status:17",
        );
    }
}

// §§2.2, 2.3.1 and 2.6: the replacement's trailing blank makes the next
// unquoted word eligible, but a quoted or expanded spelling is not an alias.
#[test]
fn alias_eligibility_distinguishes_quoted_and_expanded_arguments() {
    let home = tempfile::tempdir().unwrap();
    check(
        home.path(),
        r#"
alias show='printf "<%s>\n" '
alias token='matched'
word=token
show to\
ken
show 'token'
show "$word"
"#,
        "<matched>\n<token>\n<token>\n",
    );
}

// XCU 2.1 and 2.9.1.1: argument expansions run in order before redirection
// creation; a later status comes from executing the selected utility.
#[test]
fn simple_command_phases_order_argument_expansion_redirection_and_status() {
    let home = tempfile::tempdir().unwrap();
    check(
        home.path(),
        r#"emit() { printf '%s:%s\n' "$1" "$2"; return 17; }
emit "$(test ! -e output && printf 'first' > order; printf a)" "$(printf 'second' >> order; printf b)" > "$(printf 'redirect' >> order; printf output)"
result=$?; /bin/cat output order; printf ':%s\n' "$result""#,
        "a:b\nfirstsecondredirect:17\n",
    );
    assert_eq!(fs::read(home.path().join("output")).unwrap(), b"a:b\n");
    assert_eq!(
        fs::read(home.path().join("order")).unwrap(),
        b"firstsecondredirect"
    );
}
