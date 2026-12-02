use std::{fs, process::Command};

// POSIX.1-2024 Shell Command Language 2.7.1 (descriptor 0), 2.9.1 and 2.9.5.
// https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#tag_19_07_01
#[test]
fn input_redirect_is_local_to_the_command_and_works_for_builtins_and_children() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("input file"), "file line\nfile tail\n").unwrap();
    let stdin = dir.path().join("stdin");
    fs::write(&stdin, "original stdin\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_zledsh"))
        .current_dir(dir.path())
        .stdin(fs::File::open(stdin).unwrap())
        .args([
            "-c",
            r#"name='input file'
consume() { read -r line; /bin/cat; }
consume 0<"$name"
printf '<%s>\n' "$line"
/bin/cat
"#,
        ])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, b"file tail\n<file line>\noriginal stdin\n");
    assert!(output.stderr.is_empty());
}

// POSIX.1-2024 2.2.1, 2.3, and 2.7: continuations don't break redirects.
#[test]
fn continued_redirection_operators_keep_their_meaning() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("record"), b"first\n").unwrap();
    let source = concat!(
        "printf '%s\\n' second >\\\n>record\n",
        "printf '%s\\n' diagnostic >\\\n&2\n",
        "/bin/cat <\\\n<\\\n-'BODY'\n",
        "\t$literal\\\n\tstill literal\n\tBODY\n",
    );
    let output = Command::new(env!("CARGO_BIN_EXE_zledsh"))
        .current_dir(dir.path())
        .env_clear()
        .env("HOME", dir.path())
        .args(["-c", source])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(output.stdout, b"$literal\\\nstill literal\n");
    assert_eq!(output.stderr, b"diagnostic\n");
    assert_eq!(
        fs::read(dir.path().join("record")).unwrap(),
        b"first\nsecond\n"
    );
}

#[test]
fn continued_redirect_operands_allow_indentation() {
    let dir = tempfile::tempdir().unwrap();
    let source = r#"printf '%s\n' stored > \
  record
/bin/cat < \
  record
/bin/cat <<< \
  inline
"#;
    let output = Command::new(env!("CARGO_BIN_EXE_zledsh"))
        .current_dir(dir.path())
        .env_clear()
        .env("HOME", dir.path())
        .args(["-c", source])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(output.stdout, b"stored\ninline\n");
    assert!(output.stderr.is_empty(), "{output:?}");
}

// POSIX.1-2024 2.7: descriptor defaults and open/close behavior.
#[test]
fn default_redirects_create_truncate_and_close_the_expected_descriptors() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("existing"), b"old longer contents\n").unwrap();
    let source = r#"printf '%s\n' first > created
printf '%s\n' short > existing
/bin/cat < created
: 8<&- 8<&- 9>&- 9>&-
printf 'close:%s\n' "$?"
"#;
    let output = Command::new(env!("CARGO_BIN_EXE_zledsh"))
        .current_dir(dir.path())
        .env_clear()
        .env("HOME", dir.path())
        .args(["-c", source])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(output.stdout, b"first\nclose:0\n");
    assert!(output.stderr.is_empty());
    assert_eq!(fs::read(dir.path().join("created")).unwrap(), b"first\n");
    assert_eq!(fs::read(dir.path().join("existing")).unwrap(), b"short\n");
}

// Sections 2.7 and 2.9.2: no field splitting on the operand; redirects override pipes.
#[test]
fn pipeline_input_can_be_overridden_by_an_explicit_redirect() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("file with spaces"), "from file\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_zledsh"))
        .current_dir(dir.path())
        .args([
            "-c",
            "printf 'from pipe\\n' 2> producer-errors | /bin/cat <$(printf 'file with spaces') | /bin/cat",
        ])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, b"from file\n");
    assert!(output.stderr.is_empty());
}

// Sections 2.7 and 2.8.1: an open failure prevents the utility from running.
#[test]
fn failed_input_redirect_skips_the_command_and_leaves_input_intact() {
    let dir = tempfile::tempdir().unwrap();
    let stdin = dir.path().join("stdin");
    fs::write(&stdin, "still here\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_zledsh"))
        .current_dir(dir.path())
        .stdin(fs::File::open(stdin).unwrap())
        .args([
            "-c",
            "printf wrong < missing; printf 'status=%s\\n' \"$?\"; /bin/cat",
        ])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, b"status=1\nstill here\n");
    assert!(String::from_utf8_lossy(&output.stderr).contains("missing"));
}

// POSIX Shell Command Language 2.9.1: expand ordinary arguments before redirection.
#[test]
fn argument_substitution_reads_output_file_before_redirection_truncates_it() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("data");
    for suffix in ["", " | /bin/cat"] {
        fs::write(&file, b"original\n").unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_zledsh"))
            .current_dir(dir.path())
            .env("HOME", dir.path())
            .args([
                "-c",
                &format!(r#"printf '%s\n' "$(/bin/cat data)" >data{suffix}"#),
            ])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert!(output.stdout.is_empty(), "{output:?}");
        assert!(output.stderr.is_empty(), "{output:?}");
        assert_eq!(fs::read(&file).unwrap(), b"original\n", "suffix {suffix:?}");
    }
}

// POSIX Shell Command Language 2.7.2 and 2.7.3.
#[test]
fn append_preserves_existing_output_and_force_write_replaces_it() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("log"), "first\n").unwrap();
    fs::write(dir.path().join("replace"), "old longer contents\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_zledsh"))
        .current_dir(dir.path())
        .args([
            "-c",
            r#"printf 'second\n' >>log
printf 'third\n' 2>>log 1>&2
printf 'created\n' >>new-log
printf 'replacement\n' >|replace
"#,
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output.stderr);
    assert!(output.stdout.is_empty());
    assert!(output.stderr.is_empty());
    assert_eq!(
        fs::read(dir.path().join("log")).unwrap(),
        b"first\nsecond\nthird\n"
    );
    assert_eq!(fs::read(dir.path().join("new-log")).unwrap(), b"created\n");
    assert_eq!(
        fs::read(dir.path().join("replace")).unwrap(),
        b"replacement\n"
    );
}

// POSIX Shell Command Language 2.7.7.
#[test]
fn read_write_redirection_creates_files_without_truncating_existing_files() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("data"), "head\ntail\n").unwrap();
    fs::write(dir.path().join("output"), "old suffix\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_zledsh"))
        .current_dir(dir.path())
        .args([
            "-c",
            r#"edit() { read -r head; /bin/sh -c 'printf "new!" >&0'; }
edit <>data
printf '<%s>\n' "$head"
printf '%s' new 1<>output
: <>created
"#,
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output.stderr);
    assert_eq!(output.stdout, b"<head>\n");
    assert!(output.stderr.is_empty());
    assert_eq!(fs::read(dir.path().join("data")).unwrap(), b"head\nnew!\n");
    assert_eq!(
        fs::read(dir.path().join("output")).unwrap(),
        b"new suffix\n"
    );
    assert!(fs::read(dir.path().join("created")).unwrap().is_empty());
}

// POSIX Shell Command Language 2.7.4.
// POSIX.1-2024 2.2.1 and 2.7.4: a line join does not quote a delimiter.
#[test]
fn here_document_joins_lines_before_testing_the_delimiter() {
    let dir = tempfile::tempdir().unwrap();
    let source = "value=expanded\n/bin/cat <<END\nnot a delimiter: \\\nEND\n$value:$((1 + 2)):$(printf word)\n END\nEND";
    let output = Command::new(env!("CARGO_BIN_EXE_zledsh"))
        .current_dir(dir.path())
        .env_clear()
        .env("HOME", dir.path())
        .args(["-c", source])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(
        output.stdout,
        b"not a delimiter: END\nexpanded:3:word\n END\n"
    );
    assert!(output.stderr.is_empty());
}

#[test]
fn continued_here_delimiters_keep_their_quoting_mode() {
    let dir = tempfile::tempdir().unwrap();
    let source = r#"value=expanded
/bin/cat << \
  BO\
DY
$value
BODY
/bin/cat <<$\
'\105ND'
$value
END
"#;
    let output = Command::new(env!("CARGO_BIN_EXE_zledsh"))
        .current_dir(dir.path())
        .env_clear()
        .env("HOME", dir.path())
        .args(["-c", source])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(output.stdout, b"expanded\n$value\n");
    assert!(output.stderr.is_empty(), "{output:?}");
}

#[test]
fn here_document_quotes_and_tab_stripping_control_expansion() {
    let output = Command::new(env!("CARGO_BIN_EXE_zledsh"))
        .args([
            "-c",
            concat!(
                "name=world\n",
                "/bin/cat <<-END\n",
                "\thello \"$name\" $(printf '%s' 'two words') \\$name \\\\\n",
                "\tjoined \\\n",
                "line\n",
                "\tEND\n",
                "/bin/cat <<'LIT'\n",
                "$name $(printf ignored) \\\n",
                "LIT\n",
                "/bin/cat <<$marker\n",
                "unexpanded delimiter\n",
                "$marker",
            ),
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output.stderr);
    assert_eq!(
        output.stdout,
        b"hello \"world\" two words $name \\\njoined line\n$name $(printf ignored) \\\nunexpanded delimiter\n"
    );
    assert!(output.stderr.is_empty());
}

#[test]
fn here_document_bodies_are_read_in_order_but_only_expanded_if_executed() {
    let dir = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_zledsh"))
        .current_dir(dir.path())
        .args([
            "-c",
            r#"false && /bin/cat <<SKIP
$(printf wrong > unexpected)
SKIP
read -r value <<FIRST <<SECOND; /bin/cat <<THIRD
first
FIRST
second
SECOND
third
THIRD
printf '<%s>\n' "$value"
"#,
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output.stderr);
    assert_eq!(output.stdout, b"third\n<second>\n");
    assert!(output.stderr.is_empty());
    assert!(!dir.path().join("unexpected").exists());
}

#[test]
fn nested_substitution_reads_its_own_here_documents() {
    let output = Command::new(env!("CARGO_BIN_EXE_zledsh"))
        .args([
            "-c",
            r#"name=inside
/bin/cat <<OUTER | /bin/cat
$(/bin/cat <<INNER
$name
INNER
)
OUTER
<<FIRST /bin/cat"$(printf '' <<INNER
ignored
INNER
)" <<SECOND
first
FIRST
second
SECOND
"#,
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output.stderr);
    assert_eq!(output.stdout, b"inside\nsecond\n");
    assert!(output.stderr.is_empty());
}

#[test]
fn here_document_larger_than_a_pipe_buffer_is_delivered_in_full() {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("large.zledsh");
    let body = "x".repeat(512 * 1024);
    fs::write(&script, format!("/bin/cat <<'EOF'\n{body}\nEOF\n")).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_zledsh"))
        .arg(script)
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output.stderr);
    assert_eq!(output.stdout.len(), body.len() + 1);
    assert!(output.stdout.starts_with(body.as_bytes()));
    assert_eq!(output.stdout.last(), Some(&b'\n'));
    assert!(output.stderr.is_empty());
}

#[test]
fn unterminated_here_document_does_not_execute_its_command() {
    let output = Command::new(env!("CARGO_BIN_EXE_zledsh"))
        .args(["-c", "printf wrong <<EOF\nunterminated\n"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("missing here-document delimiter"));
}

// POSIX Shell Command Language 2.7.5–2.7.6: each duplication snapshots its source.
#[test]
fn descriptor_duplication_obeys_redirection_order_and_uses_the_pipeline() {
    let dir = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_zledsh"))
        .current_dir(dir.path())
        .args([
            "-c",
            r#"/bin/sh -c 'printf out; printf err >&2' >both 2>&1
/bin/sh -c 'printf out; printf err >&2' 2>&1 >only-out
/bin/sh -c 'printf out; printf err >&2' 2>&1 >pipeline-out | /bin/cat
printf '%s' built-in 3>via-three 1>&3 3>&-
"#,
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output.stderr);
    assert_eq!(output.stdout, b"errerr");
    assert!(output.stderr.is_empty());
    assert_eq!(fs::read(dir.path().join("both")).unwrap(), b"outerr");
    assert_eq!(fs::read(dir.path().join("only-out")).unwrap(), b"out");
    assert_eq!(fs::read(dir.path().join("pipeline-out")).unwrap(), b"out");
    assert_eq!(fs::read(dir.path().join("via-three")).unwrap(), b"built-in");
}

#[test]
fn a_function_shares_open_descriptors_with_builtins_and_children() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("input"), "first\nrest\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_zledsh"))
        .current_dir(dir.path())
        .args([
            "-c",
            r#"consume() { read -r first 0<&3; /bin/cat <&3; printf '<%s>\n' "$first" >&9; }
consume 3<input 9>result
printf 'after\n'
/bin/cat 8<<'END' <&8
via heredoc
END
"#,
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output.stderr);
    assert_eq!(output.stdout, b"rest\nafter\nvia heredoc\n");
    assert!(output.stderr.is_empty());
    assert_eq!(fs::read(dir.path().join("result")).unwrap(), b"<first>\n");
}

#[test]
fn closing_an_inherited_descriptor_is_local_to_one_command() {
    let dir = tempfile::tempdir().unwrap();
    let output = Command::new("/bin/sh")
        .current_dir(dir.path())
        .args([
            "-c",
            "exec \"$1\" -c \"$2\" 9>inherited",
            "fixture",
            env!("CARGO_BIN_EXE_zledsh"),
            r#"printf before >&9
/bin/sh -c 'if ( : >&9 ) 2>/dev/null; then exit 77; fi' 9>&-
printf 'child=%s\n' "$?"
printf wrong 9>&- >&9
printf 'bad-dup=%s\n' "$?"
printf after >&9
: 9>&- 9>&-
"#,
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output.stderr);
    assert_eq!(output.stdout, b"child=0\nbad-dup=1\n");
    assert!(String::from_utf8_lossy(&output.stderr).contains("9: bad file descriptor"));
    assert_eq!(
        fs::read(dir.path().join("inherited")).unwrap(),
        b"beforeafter"
    );
}

#[test]
fn a_builtin_with_closed_standard_descriptors_fails_without_leaking_the_close() {
    let output = Command::new(env!("CARGO_BIN_EXE_zledsh"))
        .args([
            "-c",
            r#"true | print wrong >&-
printf 'write=%s\n' "$?"
read -r value <&-
printf 'read=%s\n' "$?"
"#,
        ])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, b"write=1\nread=2\n");
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(errors.contains("zledsh: print:"));
    assert!(errors.contains("zledsh: read:"));
}

#[test]
fn shell_private_descriptors_are_not_available_as_duplication_sources() {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("private.zledsh");
    fs::write(
        &script,
        "printf wrong 9>first-out >&3\nprintf 'first=%s\\n' \"$?\"\nprintf wrong >&9\nprintf 'second=%s\\n' \"$?\"\n",
    )
    .unwrap();
    let output = Command::new("/bin/sh")
        .current_dir(dir.path())
        .args([
            "-c",
            "exec \"$1\" \"$2\" 3>&- 4>&- 5>&- 6>&- 7>&- 8>&- 9>&-",
            "fixture",
            env!("CARGO_BIN_EXE_zledsh"),
        ])
        .arg(script)
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, b"first=1\nsecond=1\n");
    assert!(fs::read(dir.path().join("first-out")).unwrap().is_empty());
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(errors.contains("3: bad file descriptor"));
    assert!(errors.contains("9: bad file descriptor"));
}

#[test]
fn compound_and_function_redirects_are_ordered_and_scoped() {
    let dir = tempfile::tempdir().unwrap();
    let source = r#"
path=initial
f() { printf 'function\n'; printf 'diagnostic\n' >&2; } >"$path" 2>&1
path=called
f
{ printf 'group\n'; printf 'group-err\n' >&2; } 2>&1 >group
( printf 'subshell\n' ) >sub
{ printf wrong; } >partial <missing || printf 'failed\n'
f 3>&1 <missing || printf 'failed call\n'
printf 'restored\n'
"#;
    let output = Command::new(env!("CARGO_BIN_EXE_zledsh"))
        .current_dir(dir.path())
        .args(["-c", source])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"group-err\nfailed\nfailed call\nrestored\n");
    assert_eq!(
        String::from_utf8_lossy(&output.stderr)
            .matches("missing")
            .count(),
        2
    );
    assert!(!dir.path().join("initial").exists());
    for (file, expected) in [
        ("called", "function\ndiagnostic\n"),
        ("group", "group\n"),
        ("sub", "subshell\n"),
        ("partial", ""),
    ] {
        assert_eq!(fs::read_to_string(dir.path().join(file)).unwrap(), expected);
    }
}

#[test]
fn here_strings_preserve_the_value_and_follow_redirection_order() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("glob.txt"), b"wrong").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_zledsh"))
        .current_dir(dir.path())
        .env_clear()
        .env("HOME", dir.path())
        .env("PATH", "/usr/bin:/bin")
        .args([
            "-c",
            r#"
value='two words *.txt'
/bin/cat <<<$value
true | /bin/cat <<<"$(printf 'pipeline\n')"
/bin/cat 3<<<'fd three' <&3
read -r result <<<"$value"
printf '<%s>\n' "$result"
/bin/cat <<<''
"#,
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        output.stdout,
        b"two words *.txt\npipeline\nfd three\n<two words *.txt>\n\n"
    );
    assert!(output.stderr.is_empty(), "{output:?}");
}

#[test]
fn noclobber_rejects_existing_regular_files_but_allows_force_append_and_devices() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("existing"), b"original").unwrap();
    std::os::unix::fs::symlink("existing", dir.path().join("link")).unwrap();
    std::os::unix::fs::symlink("missing", dir.path().join("dangling")).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_zledsh"))
        .current_dir(dir.path())
        .env_clear()
        .env("HOME", dir.path())
        .env("PATH", "/usr/bin:/bin")
        .args([
            "-c",
            "-C",
            r#"
printf '%s\n' "$-"
printf bad > existing || printf 'blocked regular\n'
( printf bad > link ) || printf 'blocked symlink\n'
printf bad > dangling || printf 'blocked dangling\n'
/bin/cat existing
printf '\n'
printf new > fresh
printf quiet > /dev/null
printf forced >| existing
printf appended >> existing
printf '%s\n' "$(/bin/cat existing fresh)"
set +o noclobber
printf reset > existing
"#,
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        output.stdout,
        b"C\nblocked regular\nblocked symlink\nblocked dangling\noriginal\nforcedappendednew\n"
    );
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert_eq!(stderr.lines().count(), 3, "{stderr}");
    for target in ["existing", "link", "dangling"] {
        assert!(
            stderr
                .lines()
                .any(|line| line.starts_with(&format!("zledsh: {target}:"))),
            "{stderr}"
        );
    }
    assert_eq!(fs::read(dir.path().join("existing")).unwrap(), b"reset");
    assert_eq!(fs::read(dir.path().join("fresh")).unwrap(), b"new");
    assert!(!dir.path().join("missing").exists());
}

#[test]
fn exec_redirections_persist_across_lists_and_nested_execution() {
    let dir = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_zledsh"))
        .current_dir(dir.path())
        .env_clear()
        .env("HOME", dir.path())
        .env("PATH", "/usr/bin:/bin")
        .args([
            "-c",
            r#"
exec 3>log && printf 'first\n' >&3
f() { exec 4>&3; }
f
( exec 3>isolated; printf 'child\n' >&3 )
eval 'exec 3>&-
printf "second\n" >&4'
/bin/echo third >&4
printf 'bad\n' >&3 || printf 'closed\n'
"#,
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"closed\n");
    assert_eq!(output.stderr, b"zledsh: 3: bad file descriptor\n");
    assert_eq!(
        fs::read(dir.path().join("log")).unwrap(),
        b"first\nsecond\nthird\n"
    );
    assert_eq!(fs::read(dir.path().join("isolated")).unwrap(), b"child\n");
}

#[test]
fn exec_stdin_redirect_changes_the_input_for_commands_and_stdin_scripts() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("data"), b"first\nsecond\n").unwrap();
    fs::write(dir.path().join("next"), b"printf 'replacement\\n'\n").unwrap();
    let shell = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_zledsh"));
        command
            .current_dir(dir.path())
            .env_clear()
            .env("HOME", dir.path());
        command
    };
    let output = shell()
        .args([
            "-c",
            r#"exec < data; read -r line; printf '%s\n' "$line"; /bin/cat"#,
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"first\nsecond\n");
    assert!(output.stderr.is_empty(), "{output:?}");
    fs::write(
        dir.path().join("initial"),
        b"exec < next\nprintf unexpected\n",
    )
    .unwrap();
    let output = shell()
        .stdin(fs::File::open(dir.path().join("initial")).unwrap())
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"replacement\n");
    assert!(output.stderr.is_empty(), "{output:?}");
}

#[test]
fn command_exec_keeps_only_successful_redirections_on_failure() {
    let dir = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_zledsh"))
        .current_dir(dir.path())
        .env_clear()
        .env("LC_ALL", "C")
        .args([
            "-c",
            r#"
exec 3>original
command exec 4>&3 3>missing/file 5>skipped || printf 'status:%s\n' "$?"
printf 'fd3\n' >&3
printf 'fd4\n' >&4
"#,
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"status:1\n");
    assert!(String::from_utf8_lossy(&output.stderr).starts_with("zledsh: missing/file:"));
    assert_eq!(
        fs::read(dir.path().join("original")).unwrap(),
        b"fd3\nfd4\n"
    );
    assert!(!dir.path().join("skipped").exists());
}

#[test]
fn noclobber_allows_only_one_writer_to_create_a_path() {
    use std::process::Stdio;

    let dir = tempfile::tempdir().unwrap();
    let writer = |text| {
        Command::new(env!("CARGO_BIN_EXE_zledsh"))
            .current_dir(dir.path())
            .env_clear()
            .env("HOME", dir.path())
            .args(["-Cc", "printf '%s' \"$1\" > lock", "writer", text])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };
    let first = writer("first");
    let second = writer("second");
    let mut winner = None;
    for (text, child) in [("first", first), ("second", second)] {
        let output = child.wait_with_output().unwrap();
        assert!(output.stdout.is_empty(), "{output:?}");
        if output.status.success() {
            assert!(output.stderr.is_empty(), "{output:?}");
            assert!(winner.replace(text).is_none(), "both writers succeeded");
        } else {
            assert!(output.stderr.starts_with(b"zledsh: lock:"), "{output:?}");
        }
    }
    let content = fs::read(dir.path().join("lock")).unwrap();
    assert_eq!(
        content,
        winner.expect("one writer should succeed").as_bytes()
    );
}

#[test]
fn noclobber_allows_fifo_writes_with_and_without_a_symlink() {
    use std::io::Read;
    use std::os::unix::{ffi::OsStrExt, fs::OpenOptionsExt};

    let dir = tempfile::tempdir().unwrap();
    let fifo = dir.path().join("fifo");
    let path = std::ffi::CString::new(fifo.as_os_str().as_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
    std::os::unix::fs::symlink("fifo", dir.path().join("link")).unwrap();
    let mut reader = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(fifo)
        .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_zledsh"))
        .current_dir(dir.path())
        .env_clear()
        .env("HOME", dir.path())
        .args(["-Cc", "printf direct > fifo && printf through-link > link"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(
        output.stdout.is_empty() && output.stderr.is_empty(),
        "{output:?}"
    );
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes).unwrap();
    assert_eq!(bytes, b"directthrough-link");
}

#[test]
fn noclobber_never_writes_a_regular_file_during_symlink_replacement() {
    use std::os::unix::fs::symlink;
    use std::sync::{
        Barrier,
        atomic::{AtomicBool, Ordering},
    };

    let dir = tempfile::tempdir().unwrap();
    let link = dir.path().join("link");
    let replacement = dir.path().join("replacement");
    let regular = dir.path().join("regular");
    fs::write(&regular, b"original").unwrap();
    symlink(&regular, &link).unwrap();
    let started = Barrier::new(2);
    let done = AtomicBool::new(false);
    let output = std::thread::scope(|scope| {
        let swapper = scope.spawn(|| {
            let replace = |target: &std::path::Path| {
                symlink(target, &replacement).unwrap();
                fs::rename(&replacement, &link).unwrap();
            };
            started.wait();
            while !done.load(Ordering::Acquire) {
                replace(std::path::Path::new("/dev/null"));
                replace(&regular);
            }
        });
        started.wait();
        let output = Command::new(env!("CARGO_BIN_EXE_zledsh"))
            .current_dir(dir.path())
            .env_clear()
            .env("HOME", dir.path())
            .args(["-Cc", &"printf wrong > link || :\n".repeat(256)])
            .output();
        done.store(true, Ordering::Release);
        swapper.join().unwrap();
        output.unwrap()
    });
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .lines()
            .all(|line| line.starts_with("zledsh: link:")),
        "{output:?}"
    );
    assert_eq!(fs::read(&regular).unwrap(), b"original");
}

// XCU 2.7: redirect words are scalar; noninteractive globbing is prohibited.
// zledsh makes the permitted choice not to glob in an interactive shell either.
#[test]
fn redirect_words_expand_as_scalars_in_both_invocation_modes() {
    for mode in ["-c", "-ic"] {
        let dir = tempfile::tempdir().unwrap();
        let work = dir.path().join("work");
        fs::create_dir(&work).unwrap();
        fs::write(work.join("match 7x"), "untouched").unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_zledsh"))
            .env_clear()
            .env("HOME", dir.path())
            .env("LC_ALL", "C")
            .current_dir(&work)
            .args([
                mode,
                r#"p='match '; printf written >$p$((3+4))$(printf '*'); printf tilde >~/tilde"#,
            ])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(0), "{mode}: {out:?}");
        assert!(
            out.stdout.is_empty() && out.stderr.is_empty(),
            "{mode}: {out:?}"
        );
        assert_eq!(fs::read(work.join("match 7x")).unwrap(), b"untouched");
        assert_eq!(fs::read(work.join("match 7*")).unwrap(), b"written");
        assert_eq!(fs::read(dir.path().join("tilde")).unwrap(), b"tilde");
    }
}

// XBD 4.16: an empty pathname fails, intermediate symlinks are traversed,
// and a trailing slash requires the final component to be a directory.
#[test]
fn redirect_path_resolution_checks_empty_names_symlinks_and_trailing_slashes() {
    use std::os::unix::fs::symlink;

    let home = tempfile::tempdir().unwrap();
    fs::create_dir(home.path().join("real")).unwrap();
    fs::write(home.path().join("real/input"), b"payload\n").unwrap();
    symlink("real", home.path().join("link")).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_zledsh"))
        .current_dir(home.path())
        .env_clear()
        .env("HOME", home.path())
        .env("LC_ALL", "C")
        .args([
            "-c",
            r#"/bin/cat <link/input >link/output || exit 11
/bin/cat <'' && exit 12
/bin/cat <link/input/ && exit 13
printf 'not written' >link/output/ && exit 14
/bin/cat <real/output"#,
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert_eq!(out.stdout, b"payload\n");
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert_eq!(stderr.lines().count(), 3, "{stderr}");
    assert!(
        stderr.contains("link/input/") && stderr.contains("link/output/"),
        "{stderr}"
    );
    assert_eq!(
        fs::read(home.path().join("real/output")).unwrap(),
        b"payload\n"
    );
}

#[test]
fn file_substitution_reads_native_bytes_without_running_a_command() {
    let dir = tempfile::tempdir().unwrap();
    let contents = b"  first\xff line\n$(exit 22)\n\n";
    fs::write(dir.path().join("input file"), contents).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_zledsh"))
        .current_dir(dir.path())
        .env_clear()
        .env("HOME", dir.path())
        .env("PATH", dir.path())
        .env("LC_ALL", "C")
        .args([
            "-c",
            r#"program=$(<"${file:=input file}") || exit 10
case ${file-unset} in unset) ;; *) exit 11;; esac
/usr/bin/printf '<%s>\n' "$program" "$(
    # The input redirect can span lines and contain another substitution.
    0<"$(/usr/bin/printf '%s' 'input file')";
)""#,
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    assert_eq!(
        output.stdout,
        b"<  first\xff line\n$(exit 22)>\n<  first\xff line\n$(exit 22)>\n"
    );
    assert_eq!(fs::read(dir.path().join("input file")).unwrap(), contents);
}

#[test]
fn file_substitution_does_not_change_other_redirection_commands() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("input"), b"not printed\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_zledsh"))
        .current_dir(dir.path())
        .env_clear()
        .env("HOME", dir.path())
        .env("LC_ALL", "C")
        .args([
            "-c",
            r#"<input
/usr/bin/printf '<%s>\n' "$(<input <input)" "$(<input; /usr/bin/printf yes)" "$(<input /usr/bin/printf command)"
alias action=''
f() { /usr/bin/printf '<%s>\n' "$(<input action)" "$(<input)"; }
alias action='/usr/bin/printf deferred'
f"#,
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(
        output.stdout,
        b"<>\n<yes>\n<command>\n<deferred>\n<not printed>\n"
    );
    assert!(output.stderr.is_empty(), "{output:?}");
}

#[test]
fn file_substitution_reports_missing_files_and_rejects_nul_bytes() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("binary"), b"before\0after\n").unwrap();
    for (script, status, diagnostic) in [
        (
            "program=$(<missing)",
            1,
            "missing: No such file or directory",
        ),
        (
            "program=$(<binary)",
            2,
            "command substitution contains a NUL byte",
        ),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_zledsh"))
            .current_dir(dir.path())
            .env_clear()
            .env("HOME", dir.path())
            .env("LC_ALL", "C")
            .args(["-c", script])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(status), "{output:?}");
        assert!(output.stdout.is_empty(), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(diagnostic),
            "{output:?}"
        );
    }
}
