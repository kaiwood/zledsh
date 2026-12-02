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

#[test]
fn let_supports_increment_decrement_and_power_without_changing_posix_arithmetic() {
    let output = run(r#"
let 'i=4' 'old=i++' 'new=--i' 'power=2**3**2' 'power**=2'
let '0 && i++'; printf '%s:%s:%s:%s:%s\n' "$old" "$new" "$i" "$power" "$?"
printf '%s\n' "$((1++2))"
"#);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"4:4:4:262144:1\n3\n");
    assert!(output.stderr.is_empty(), "{output:?}");
}

#[test]
fn printf_accepts_dynamic_fields_and_stores_replayable_quoting() {
    let output = run(r#"
printf '<%*.*s>\n' -5 2 abcdef
printf '<%3$*1$.*2$s>\n' 5 2 abcdef 4 1 xyz
printf -v quoted '%q' "some 'text'"
eval "set -- $quoted"
printf '<%s:%s>\n' "$#" "$1"
typeset -a results
printf -v results '[%s:%d]' first 1 second 2
printf '%s\n' "${results[@]}"
"#);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        output.stdout,
        b"<ab   >\n<   ab>\n<   x>\n<1:some 'text'>\n[first:1]\n[second:2]\n"
    );
    assert!(output.stderr.is_empty(), "{output:?}");
}

#[test]
fn function_queries_include_source_even_in_workers() {
    let output = run("say() {\n\tprintf hello\n}\nwhence -cx2 say\n( typeset -f say )\n");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        output.stdout,
        b"say () {\n  printf hello\n}\nsay () {\n\tprintf hello\n}\n"
    );
    assert!(output.stderr.is_empty(), "{output:?}");
}

#[test]
fn whence_shows_intermediate_directory_and_file_symlinks() {
    let output = run(r#"
/bin/mkdir real
# Keep the endpoint in the fixture; /bin can itself be a symlink.
/bin/cp /bin/echo real/target
/bin/ln -s target real/b
/bin/ln -s b real/a
/bin/ln -s real linked
whence -pS "$PWD/linked/a"
"#);
    assert!(output.status.success(), "{output:?}");
    let text = std::str::from_utf8(&output.stdout).unwrap();
    assert!(text.contains("/linked/a -> "), "{text:?}");
    assert!(text.contains("/real/a -> "), "{text:?}");
    let (link, target) = text.rsplit_once(" -> ").unwrap();
    assert!(link.ends_with("/real/b"), "{text:?}");
    assert!(target.ends_with("/real/target\n"), "{text:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
}

#[test]
fn inline_declarations_initialize_indexed_arrays_with_function_scope() {
    let output = run(r#"
declare -a items=(one 'two words')
f() { typeset items=(inside); printf '%s\n' "${items[@]}"; }
f
printf '%s\n' "${items[@]}"
"#);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"inside\none\ntwo words\n");
    assert!(output.stderr.is_empty(), "{output:?}");
}

#[test]
fn let_evaluates_floats_and_preserves_integer_precision() {
    let output = run(r#"
let 'f=1e-1 * 5' 'twice=f*2' 'half=2**-1' 'large=9007199254740993 + 1'
let '0.5 - half'; printf '%s:%s:%s:%s:%s\n' "$f" "$twice" "$half" "$large" "$?"
"#);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"0.5:1.0:0.5:9007199254740994:1\n");
    assert!(output.stderr.is_empty(), "{output:?}");
}

#[test]
fn numeric_declarations_keep_attributes_and_precision_across_assignments() {
    let output = run(r#"
typeset -i count=2+3
typeset -F2 price=1/8.0
declare -E3 rate=0.25
count='count*2'
let 'unrounded=price*8'
printf '%s:%s:%s:%s\n' "$count" "$price" "$rate" "$unrounded"
( count='count+1'; printf '%s\n' "$count" )
f() { typeset -i price=8/3; printf '%s\n' "$price"; }
f
printf '%s:%s\n' "$count" "$price"
typeset -p price
"#);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        output.stdout,
        b"10:0.12:2.50e-01:1.0\n11\n2\n10:0.12\ntypeset -F2 price='0.125'\n"
    );
    assert!(output.stderr.is_empty(), "{output:?}");
}

#[test]
fn let_accepts_radices_and_native_precedence_without_changing_posix_arithmetic() {
    let output = run(r#"
let 'total=16#ff + [2]10 + 0B11 + 1_000' 'shift=2+1<<2' 'decimal=010'
let 'short=0' 'short &&= (total=0)'
printf '%s:%s:%s:%s\n' "$total" "$shift" "$decimal" "$((2+1<<2))"
typeset -i16 h=-255
let 'h += 1'
printf '%s:%s\n' "$h" "$((h+1))"
( printf '%s\n' "$h" )
typeset -p h
"#);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        output.stdout,
        b"1260:6:10:12\n-16#FE:-253\n-16#FE\ntypeset -i16 h='-254'\n"
    );
    assert!(output.stderr.is_empty(), "{output:?}");
}

#[test]
fn printf_counts_bytes_per_pass_and_evaluates_numeric_expressions() {
    let output = run(r#"
base=6
printf -v captured '%s%n' abc first longer second
printf '%s:%d:%.2f:%x\n' "$captured" 'base+2' '3/2.0' '16#ff'
printf '%s:%s\n' "$first" "$second"
readonly locked=5
printf 'prefix%n' locked; printf ':%s:%s\n' "$?" "$locked"
"#);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"abclonger:8:1.50:ff\n3:6\nprefix:1:5\n");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("locked"),
        "{output:?}"
    );
}

#[test]
fn declares_associative_arrays_and_preserves_scope_and_worker_state() {
    let output = run(r#"
typeset -A menu=(tea hot 7 seven)
f() { declare -A menu=(tea cold); printf '%s\n' "${menu[tea]}"; }
f
( printf '%s:%s:%s\n' "${menu[tea]}" "${menu[7]}" "${#menu}" )
unset 'menu[tea]'
typeset -p menu
"#);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        output.stdout,
        b"cold\nhot:seven:2\ntypeset -A menu=('7' 'seven')\n"
    );
    assert!(output.stderr.is_empty(), "{output:?}");
}

#[test]
fn tied_parameters_update_both_directions_and_restore_temporary_values() {
    let output = run(r#"
typeset -T ITEMS='a,,c' items ,
printf '<%s>\n' "${items[@]}"
items=(x y)
show() { printf '%s:%s\n' "$ITEMS" "${items[0]}"; }
( show )
ITEMS=temporary show
show
unset items
printf '%s\n' "${ITEMS-unset}"
"#);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        output.stdout,
        b"<a>\n<>\n<c>\nx,y:x\ntemporary:temporary\nx,y:x\nunset\n"
    );
    assert!(output.stderr.is_empty(), "{output:?}");
}

#[test]
fn function_attributes_enable_tracing_and_load_a_native_body_from_fpath() {
    let output = run(r#"
FPATH=$PWD
printf '%s\n' 'printf "loaded:%s\n" "$1"' > lazy
typeset -fu lazy
typeset -f lazy
lazy one
printf '%s\n' 'printf wrong' > lazy
lazy two
f() { printf traced; }
typeset -ft f
f
typeset -f +t f
f
"#);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        output.stdout,
        b"typeset -fu lazy\nloaded:one\nloaded:two\ntracedtraced"
    );
    let trace = String::from_utf8_lossy(&output.stderr);
    assert_eq!(trace.matches("printf traced").count(), 1, "{trace:?}");
}
