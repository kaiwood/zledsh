use std::process::{Command, Output};

fn run(script: &str) -> Output {
    let home = tempfile::tempdir().unwrap();
    Command::new(env!("CARGO_BIN_EXE_zledsh"))
        .current_dir(home.path())
        .env_clear()
        .env("HOME", home.path())
        .env("PATH", "/nonexistent")
        .env("LC_ALL", "C")
        .args(["-c", script])
        .output()
        .unwrap()
}

#[test]
fn test_and_bracket_are_native_and_distinguish_false_from_errors() {
    let output = run(r#"
command -v test '['
test; printf 'empty:%s\n' "$?"
[ '!' = '!' ] && [ 'abc' != 'a*' ] && test ! -z x && test ! 00 -eq 1 && echo match
[ ! -f absent ] && test ! -t 1 >/dev/null && echo descriptors
: > file
/bin/ln -s file link && test -L link && test file -ef link && test file -nt absent && echo files
[ -n ]; printf 'single:%s\n' "$?"
[ -n x; printf 'missing-bracket:%s\n' "$?"
test 2 -gt wrong; printf 'invalid-integer:%s\n' "$?"
"#);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"test\n[\nempty:1\nmatch\ndescriptors\nfiles\nsingle:0\nmissing-bracket:2\ninvalid-integer:2\n");
    assert_eq!(
        output.stderr,
        b"zledsh: [: missing closing ]\nzledsh: test: expected an integer\n"
    );
}

#[test]
fn output_builtins_format_bytes_and_honor_redirections_without_path() {
    let output = run(r#"
command -v printf echo
echo 'line\tdata' --
echo -n x
echo 'end\c' discarded
printf '<%2$s:%1$s>\n' one two three four
printf '[%+05d/%#x/%.3o/%#.0o/%.2s/%c]\n' -8 0x11 010 0 abc whole
printf '%s:%d\n' sample
printf '\377%b discarded\n' 'A\0000B\c' argument
printf '%s' "$1" >&2
printf '%s\n' $'\377'
printf 'n=%d\n' 5bad 12; printf 'status=%d\n' "$?"
"#);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"printf\necho\nline\tdata --\n-n x\nend<two:one>\n<four:three>\n[-0008/0x11/010/0/ab/w]\nsample:0\n\xffA\0B\xff\nn=5\nn=12\nstatus=1\n");
    assert_eq!(
        output.stderr,
        b"zledsh: printf: invalid numeric operand: '5bad'\n"
    );
}

#[test]
fn printf_formats_floats_and_continues_after_a_bad_operand() {
    let output = run(r#"printf -- '%.2f:%+.1e\n' 0x10.1p2 0.125 bad 2"#);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(output.stdout, b"64.25:+1.2e-01\n0.00:+2.0e+00\n");
    assert_eq!(
        output.stderr,
        b"zledsh: printf: invalid numeric operand: 'bad'\n"
    );
}

#[test]
fn builtin_bypasses_functions_and_never_uses_an_external_program() {
    let output = run(r#"
echo() { printf 'function:%s\n' "$1"; }
echo one
builtin echo two
builtin /bin/echo nope; printf 'status=%s\n' "$?"
builtin
"#);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"function:one\ntwo\nstatus=1\n");
    assert_eq!(
        output.stderr,
        b"zledsh: builtin: no such builtin: /bin/echo\n"
    );
}

#[test]
fn let_declarations_and_whence_share_native_shell_state() {
    let output = run(r#"
declare value=outer
readonly protected=global
f() {
    typeset value=$(printf 'two words')
    typeset protected=local
    typeset -g other=created
    typeset -x exported=env-value
    let 'n=4' 'n+=3'
    printf '%s:%s:%s\n' "$value" "$protected" "$n"
    let 'n=0'; printf 'zero=%s\n' "$?"
}
f
printf '%s:%s:%s:%s\n' "$value" "$protected" "$other" "$exported"
typeset -p value
whence -w f printf if missing /bin/sh || echo unresolved
"#);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"two words:local:7\nzero=1\nouter:global:created:env-value\ntypeset value='outer'\nf: function\nprintf: builtin\nif: reserved\nmissing: none\n/bin/sh: command\nunresolved\n");
    assert!(output.stderr.is_empty(), "{output:?}");
}
