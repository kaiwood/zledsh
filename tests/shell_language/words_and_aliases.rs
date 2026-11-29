use super::*;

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
