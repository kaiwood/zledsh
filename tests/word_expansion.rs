use std::{ffi::OsStr, os::unix::ffi::OsStrExt, process::Command};

fn assert_expansion(source: &str, args: &[&str], expected: &str) {
    let args: Vec<_> = args.iter().map(|arg| arg.as_bytes()).collect();
    assert_expansion_bytes(source, &args, "C", expected.as_bytes());
}

fn assert_expansion_bytes(source: &str, args: &[&[u8]], locale: &str, expected: &[u8]) {
    let dir = tempfile::tempdir().unwrap();
    let script = format!(
        "show() {{ printf 'argc=%s\\n' \"$#\"; for arg; do printf '<%s>\\n' \"$arg\"; done; }}\n{source}"
    );
    let output = Command::new(env!("CARGO_BIN_EXE_zledsh"))
        .current_dir(dir.path())
        .env_clear()
        .env("HOME", dir.path())
        .env("PATH", "/usr/bin:/bin")
        .env("LC_ALL", locale)
        .env("IFS", ":") // An invoked shell must initialize its own IFS (2.5.3).
        .args(["-c", &script, "expansion-test"])
        .args(args.iter().map(|arg| OsStr::from_bytes(arg)))
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output);
    assert!(output.stderr.is_empty(), "{:?}", output);
    assert_eq!(output.stdout, expected);
}

// POSIX.1-2024 2.3: blank, comment, operator, and EOF token boundaries.
#[test]
fn token_boundaries_distinguish_comments_blanks_operators_and_eof() {
    assert_expansion(
        "show \t word#suffix '#quoted' \\#escaped \t # ignored\\\nshow next;show final",
        &[],
        "argc=3\n<word#suffix>\n<#quoted>\n<#escaped>\nargc=1\n<next>\nargc=1\n<final>\n",
    );
}

// XBD 3.45 and 3.413: lexical blanks are not the POSIX space class.
#[test]
fn nonblank_whitespace_is_word_data_and_default_ifs_does_not_split_it() {
    assert_expansion(
        "show a\t b\u{000b}c\u{000c}d\re\nshow $1",
        &["a b\u{000b}c\u{000c}d\re"],
        "argc=2\n<a>\n<b\u{000b}c\u{000c}d\re>\nargc=2\n<a>\n<b\u{000b}c\u{000c}d\re>\n",
    );
}

// POSIX.1-2024 2.5.1 and 2.6.2: an unbraced positional index is one digit.
#[test]
fn unbraced_expansion_consumes_the_longest_name_even_when_unset() {
    assert_expansion(
        r#"short=left; short_suffix=all; digit2=two
show "$short_suffix" "${short}_suffix" "$digit2" "$digit2missing""#,
        &[],
        "argc=4\n<all>\n<left_suffix>\n<two>\n<>\n",
    );
}

#[test]
fn multidigit_positional_parameters_require_braces() {
    assert_expansion(
        r#"set -- first 2 3 4 5 6 7 8 9 tenth ''
show "$10" "${10}" "$11" "${11}" "$#"
f() { show "$#" "$1"; }
f ''
show "$#" "${10}"
"#,
        &[],
        "argc=5\n<first0>\n<tenth>\n<first1>\n<>\n<11>\nargc=2\n<1>\n<>\nargc=2\n<11>\n<tenth>\n",
    );
}

#[test]
fn field_splitting_preserves_non_delimiter_bytes() {
    assert_expansion_bytes(
        "IFS=:; value=$1; show $value",
        &[b"\xff:left\x80:\xfe"],
        "C",
        b"argc=3\n<\xff>\n<left\x80>\n<\xfe>\n",
    );
}

// Match the same names used by locale(1) on macOS and Debian. An absent
// optional locale is reported, never substituted with a different encoding.
fn available_locale(candidates: &[&'static str]) -> Option<&'static str> {
    for &name in candidates {
        let name_bytes = std::ffi::CString::new(name).unwrap();
        // The name is NUL-terminated; no existing locale handle is supplied.
        let locale = unsafe {
            libc::newlocale(
                libc::LC_CTYPE_MASK,
                name_bytes.as_ptr(),
                std::ptr::null_mut(),
            )
        };
        if !locale.is_null() {
            unsafe { libc::freelocale(locale) };
            return Some(name);
        }
    }
    eprintln!("skipping locale-specific fixture: none of {candidates:?} available");
    None
}

// POSIX.1-2024 set: names follow the active collation sequence.
#[test]
fn set_listing_orders_names_by_lc_collate() {
    let Some(locale) = available_locale(&["en_US.UTF-8", "en_US.utf8"]) else {
        return;
    };
    assert_expansion_bytes(
        r#"LC_ALL=; LC_COLLATE=$1; unset LANG
I8Z=z I8a=a I8B=b I8c=c
set | /usr/bin/grep '^I8'
LC_ALL=C; set | /usr/bin/grep '^I8'
"#,
        &[locale.as_bytes()],
        "C",
        b"I8a='a'\nI8B='b'\nI8c='c'\nI8Z='z'\nI8B='b'\nI8Z='z'\nI8a='a'\nI8c='c'\n",
    );
}

// POSIX.1-2024 2.5.2: quoted $* uses the first IFS character.
#[test]
fn quoted_star_uses_the_first_native_ifs_character() {
    let Some(locale) = available_locale(&["en_US.ISO8859-1", "en_US.iso88591"]) else {
        return;
    };
    assert_expansion_bytes(
        r#"IFS=$1; shift; show "$*"; joined=$*; show "$joined""#,
        &[b"\xe9:", b"left\xff", b"right"],
        locale,
        b"argc=1\n<left\xff\xe9right>\nargc=1\n<left\xff\xe9right>\n",
    );
}

#[test]
fn length_expansion_accepts_the_positional_count_symbol() {
    assert_expansion(
        r#"set -- a b c d e f g h i j
show "${#}" "${##}"
set --; show "${#}" "${##}""#,
        &[],
        "argc=2\n<10>\n<2>\nargc=2\n<0>\n<1>\n",
    );
}

// POSIX.1-2024 2.6.2: length is in characters, not UTF-8 units.
#[test]
fn parameter_length_uses_the_selected_character_locale() {
    let Some(latin1) = available_locale(&["en_US.ISO8859-1", "en_US.iso88591"]) else {
        return;
    };
    let Some(utf8) = available_locale(&["en_US.UTF-8", "C.UTF-8"]) else {
        return;
    };
    assert_expansion_bytes(
        r#"value=$1; LC_ALL=$2; show "${#value}" "${#1}"
LC_ALL=$3; show "${#value}" "${#1}"
"#,
        &[b"\xc3\xa9", latin1.as_bytes(), utf8.as_bytes()],
        "C",
        b"argc=2\n<2>\n<2>\nargc=2\n<1>\n<1>\n",
    );
}

#[test]
fn field_splitting_uses_native_latin1_ifs() {
    let Some(locale) = available_locale(&["en_US.ISO8859-1", "en_US.iso88591"]) else {
        return;
    };
    assert_expansion_bytes(
        "IFS=$1; value=$2; show $value",
        &[b"\xe9", b"left\xe9right"],
        locale,
        b"argc=2\n<left>\n<right>\n",
    );
}

#[test]
fn field_splitting_matches_utf8_ifs_only_within_each_expansion() {
    let Some(locale) = available_locale(&["en_US.UTF-8", "C.UTF-8"]) else {
        return;
    };
    assert_expansion_bytes(
        r#"IFS=$1; value=$2; left=$3; right=$4
show $value "$value"
show $left$right
show ${left}"$right"
"#,
        &[b"\xc3\xa9", b"a\xff\xc3\xa9\xc3\xa9b\xc3\xa9", b"left\xc3", b"\xa9right"],
        locale,
        b"argc=4\n<a\xff>\n<>\n<b>\n<a\xff\xc3\xa9\xc3\xa9b\xc3\xa9>\nargc=1\n<left\xc3\xa9right>\nargc=1\n<left\xc3\xa9right>\n",
    );
}

#[test]
fn field_splitting_ignores_invalid_ifs_bytes_without_defaulting_to_whitespace() {
    let Some(locale) = available_locale(&["en_US.UTF-8", "C.UTF-8"]) else {
        return;
    };
    assert_expansion_bytes(
        "IFS=$1; value=$2; show $value",
        &[b"\xff:", b"a b\xff:c"],
        locale,
        b"argc=2\n<a b\xff>\n<c>\n",
    );
}

#[test]
fn field_splitting_selects_lc_all_then_ctype_then_lang() {
    let Some(latin1) = available_locale(&["en_US.ISO8859-1", "en_US.iso88591"]) else {
        return;
    };
    let Some(utf8) = available_locale(&["en_US.UTF-8", "C.UTF-8"]) else {
        return;
    };
    assert_expansion_bytes(
        r#"IFS=$1; value=$2
LC_ALL=$3; LC_CTYPE=$4; LANG=$4; show $value
LC_ALL=; LC_CTYPE=$3; show $value
unset LC_CTYPE; show $value
LC_ALL=not_a_zledsh_test_locale; IFS=:; show 'fixed' $value
"#,
        &[b"\xe9", b"left\xe9:right", utf8.as_bytes(), latin1.as_bytes()],
        "C",
        b"argc=1\n<left\xe9:right>\nargc=1\n<left\xe9:right>\nargc=2\n<left>\n<:right>\nargc=3\n<fixed>\n<left\xe9>\n<right>\n",
    );
}

// POSIX.1-2024 Shell Command Language 2.6.5.
#[test]
fn default_and_unset_ifs_split_only_unquoted_expansions() {
    assert_expansion(
        r#"value='  a	b
c  '
show $value
unset IFS
show ${value} "$value" $(printf '  d\te\nf\n\n')
show left${value}right left"$value"right
"#,
        &[],
        "argc=3\n<a>\n<b>\n<c>\nargc=7\n<a>\n<b>\n<c>\n<  a\tb\nc  >\n<d>\n<e>\n<f>\nargc=6\n<left>\n<a>\n<b>\n<c>\n<right>\n<left  a\tb\nc  right>\n",
    );
}

#[test]
fn custom_ifs_distinguishes_whitespace_and_non_whitespace_terminators() {
    assert_expansion(
        r#"IFS=' :'
value='  : a  : :b:  '
show $value
show literal:colon a\ b \: $value/tail
left='a '; right=': b'; show $left$right
unset missing; show ${missing:-a:b} ${missing:-$left$right}
"#,
        &[],
        "argc=4\n<>\n<a>\n<>\n<b>\nargc=8\n<literal:colon>\n<a b>\n<:>\n<>\n<a>\n<>\n<b>\n</tail>\nargc=2\n<a>\n<b>\nargc=4\n<a>\n<b>\n<a>\n<b>\n",
    );
}

#[test]
fn null_ifs_still_drops_implicit_empty_fields_but_not_quoted_ones() {
    assert_expansion(
        r#"unset missing; empty=; spaces='   '
show $missing $empty $spaces $(printf '')
show "$missing" "$empty" '' $empty"" pre${empty}post
IFS=
show $missing $empty $spaces $(printf '')
show "$missing" "$empty" '' $empty"" pre${empty}post
"#,
        &[],
        "argc=0\nargc=5\n<>\n<>\n<>\n<>\n<prepost>\nargc=1\n<   >\nargc=5\n<>\n<>\n<>\n<>\n<prepost>\n",
    );
}

// Sections 2.7, 2.7.4 and 2.9.1.1: these scalar contexts do not split.
#[test]
fn assignments_redirection_operands_and_here_documents_do_not_split() {
    assert_expansion(
        r#"IFS=' :'
value='a b:c'
saved=$value
export other=$(printf 'a b:c')
show "$saved" "$other" plain=$value
printf 'from file\n' >$value
/bin/cat <$(printf 'a b:c') | /bin/cat
/bin/cat <<EOF
$value
$(printf 'a b:c')
EOF
"#,
        &[],
        "argc=5\n<a b:c>\n<a b:c>\n<plain=a>\n<b>\n<c>\nfrom file\na b:c\na b:c\n",
    );
}

#[test]
fn pipeline_stages_and_explicit_for_lists_split_expansions() {
    assert_expansion(
        r#"IFS=':'; value='x y::z'
printf '<%s>\n' $value | /bin/cat
for item in $value; do show "$item"; done
"#,
        &[],
        "<x y>\n<>\n<z>\nargc=1\n<x y>\nargc=1\n<>\nargc=1\n<z>\n",
    );
}

// POSIX.1-2024 Shell Command Language 2.5.2: separate fields and edge attachment.
#[test]
fn quoted_at_preserves_boundaries_and_unquoted_at_splits_each_parameter() {
    assert_expansion(
        r#"show "$@"
show "pre${@}post"
show $@
show pre${@}post
IFS=
show $@
show pre${@}post
"#,
        &["", "a b", ""],
        "argc=3\n<>\n<a b>\n<>\nargc=3\n<pre>\n<a b>\n<post>\nargc=2\n<a>\n<b>\nargc=4\n<pre>\n<a>\n<b>\n<post>\nargc=1\n<a b>\nargc=3\n<pre>\n<a b>\n<post>\n",
    );
}

#[test]
fn star_joins_without_splitting_but_preserves_initial_fields_when_unquoted() {
    assert_expansion(
        r#"unset IFS
show "$*"
show $*
IFS=': '
show "pre${*}post"
show pre${*}post
saved=$*
show "$saved"
IFS=
show "$*"
show $*
"#,
        &["a b", "", "c:d"],
        "argc=1\n<a b  c:d>\nargc=3\n<a>\n<b>\n<c:d>\nargc=1\n<prea b::c:dpost>\nargc=4\n<prea>\n<b>\n<c>\n<dpost>\nargc=1\n<a b::c:d>\nargc=1\n<a bc:d>\nargc=2\n<a b>\n<c:d>\n",
    );
}

#[test]
fn zero_parameters_do_not_create_at_fields_or_remove_adjacent_text_or_quotes() {
    assert_expansion(
        r#"show "$@" $@ $*
show "$*" "pre$@post" pre${@}post "pre${*}post" pre${*}post
show "$@"'' ''$@
unset missing; show "${missing:-$@}" "${missing:-}"
IFS=; show "$@" $@ "$*" $*
"#,
        &[],
        "argc=0\nargc=5\n<>\n<prepost>\n<prepost>\n<prepost>\n<prepost>\nargc=2\n<>\n<>\nargc=1\n<>\nargc=1\n<>\n",
    );
}

// POSIX.1-2024 2.6.1: assignment tildes are recognized after '=' and ':'.
#[test]
fn continued_tilde_prefixes_remain_eligible() {
    assert_expansion(
        r#"HOME='/with space'
value=~\
/bin:~\
/lib
show ~\
/bin "$value"
"#,
        &[],
        "argc=2\n</with space/bin>\n</with space/bin:/with space/lib>\n",
    );
}

#[test]
fn tilde_expands_only_in_eligible_unquoted_positions() {
    assert_expansion(
        r#"HOME='/with space/'
x=~:~/bin:pre~:~no_such_zledsh_test_login/path:'~':\~
export y=~/lib:~
show "$x" "$y" ~/bin '~no_such_zledsh_test_login' ~no_such_zledsh_test_login ordinary=~/bin "~" \~/bin
"#,
        &[],
        "argc=8\n</with space/:/with space/bin:pre~:~no_such_zledsh_test_login/path:~:~>\n</with space/lib:/with space/>\n</with space/bin>\n<~no_such_zledsh_test_login>\n<~no_such_zledsh_test_login>\n<ordinary=~/bin>\n<~>\n<~/bin>\n",
    );
}

#[test]
fn tilde_preserves_native_home_bytes_and_explicit_empty_fields() {
    assert_expansion_bytes(
        r#"HOME=$1; show ~/bin ~; HOME=; show ~ ~/bin; unset HOME; show ~"#,
        &[b"/native\xff path*/"],
        "C",
        b"argc=2\n</native\xff path*/bin>\n</native\xff path*/>\nargc=2\n<>\n</bin>\nargc=1\n<~>\n",
    );
}

#[test]
fn named_tilde_looks_up_home_independently_of_shell_home() {
    // SAFETY: root is a terminated login string; this integration test is the
    // only caller of getpwnam in this process and copies the result immediately.
    let home = unsafe {
        let entry = libc::getpwnam(c"root".as_ptr());
        assert!(!entry.is_null(), "test platform has no root account");
        std::ffi::CStr::from_ptr((*entry).pw_dir)
            .to_str()
            .unwrap()
            .to_owned()
    };
    let prefix = home.strip_suffix('/').unwrap_or(&home);
    assert_expansion(
        r#"HOME=/not-root
value=~root/lib:~root
show ~root ~root/bin "$value" "~root/bin"
"#,
        &[],
        &format!("argc=4\n<{home}>\n<{prefix}/bin>\n<{prefix}/lib:{home}>\n<~root/bin>\n"),
    );
}

// POSIX.1-2024 2.6.2: test null only with the colon, and expand words lazily.
#[test]
fn parameter_length_assignment_and_quoted_operator_words() {
    assert_expansion(
        r#"HOME=/home-fixture
unset missing untouched never
empty=
show "${#missing}" "${#empty}" "${empty=not assigned}" "${empty:=filled}" "$empty"
show ${missing='a b'} "$missing" "${#missing}" "${missing:=ignored}"
show ${untouched:-"a } b"} ${untouched:-a\}b} ${untouched:-''} ${untouched:-~/bin}
show "${missing?${never=bad}}" "${#never}"
"#,
        &[],
        "argc=5\n<0>\n<0>\n<>\n<filled>\n<filled>\nargc=5\n<a>\n<b>\n<a b>\n<3>\n<a b>\nargc=4\n<a } b>\n<a}b>\n<>\n</home-fixture/bin>\nargc=2\n<a b>\n<0>\n",
    );
}

#[test]
fn parameter_modifier_matrix_distinguishes_unset_empty_and_nonempty() {
    assert_expansion(
        r#"unset missing skipped
empty=; value=actual
show "${missing-fallback}" "${empty-fallback}" "${value-fallback}"
show "${missing:-fallback}" "${empty:-fallback}" "${value:-fallback}"
show "${missing+${skipped=bad}}" "${empty+alternate}" "${value+alternate}"
show "${missing:+${skipped=bad}}" "${empty:+${skipped=bad}}" "${value:+alternate}"
show "${empty=bad}" "${empty:=filled}" "${missing=filled}" "${value:=${skipped=bad}}"
show "$empty" "$missing" "$value" "${skipped-unset}" ${value:+''}
"#,
        &[],
        concat!(
            "argc=3\n<fallback>\n<>\n<actual>\n",
            "argc=3\n<fallback>\n<fallback>\n<actual>\n",
            "argc=3\n<>\n<alternate>\n<alternate>\n",
            "argc=3\n<>\n<>\n<alternate>\n",
            "argc=4\n<>\n<filled>\n<filled>\n<actual>\n",
            "argc=5\n<filled>\n<filled>\n<actual>\n<unset>\n<>\n",
        ),
    );
}

#[test]
fn command_substitution_removes_only_trailing_newlines_and_keeps_data_literal() {
    assert_expansion(
        r#"value=parent
show "$(value=child; printf 'first\n%s\n\n' '; printf not-syntax')" "$value"
show $(printf '%s' 'left;right')
"#,
        &[],
        "argc=2\n<first\n; printf not-syntax>\n<parent>\nargc=1\n<left;right>\n",
    );
}

#[test]
fn parameter_error_terminates_noninteractive_execution() {
    let dir = tempfile::tempdir().unwrap();
    for command in [
        "printf '%s' ${value:?\"required value\"}",
        "printf wrong >${value:?\"required value\"}",
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_zledsh"))
            .current_dir(dir.path()).env_clear().env("HOME", dir.path()).env("PATH", "/usr/bin:/bin")
            .args(["-c", &format!("value=; printf '<%s>\\n' \"${{value?unused}}\"; {command}; printf wrong > continued")])
            .output().unwrap();
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        assert_eq!(output.stdout, b"<>\n");
        assert_eq!(output.stderr, b"zledsh: value: required value\n");
        assert!(!dir.path().join("continued").exists());
    }
}

#[test]
fn parameter_trimming_uses_shortest_or_longest_text_match() {
    assert_expansion(
        r#"value='.a/b/c.txt.txt'; slash='*/'; tail='.*'
show "${value#$slash}" "${value##$slash}" "${value%$tail}" "${value%%$tail}"
show "${value#nomatch}" "${value#*}" "${value##*}" "${value%*}" "${value%%*}"
value='*a*b'; star='*'
show "${value#"$star"}" "${value#\*a}" "${value%"*b"}" "${value##[!*]}"
unset value; show "${value#*}" ${value%*}
"#,
        &[],
        "argc=4\n<b/c.txt.txt>\n<c.txt.txt>\n<.a/b/c.txt>\n<>\nargc=5\n<.a/b/c.txt.txt>\n<.a/b/c.txt.txt>\n<>\n<.a/b/c.txt.txt>\n<>\nargc=4\n<a*b>\n<*b>\n<*a>\n<*a*b>\nargc=1\n<>\n",
    );
}

// POSIX.1-2024 2.2 and 2.6: joins precede recognition of expansion syntax.
#[test]
fn continued_parameter_expansion_names_and_operators_are_joined() {
    assert_expansion(
        r#"name=abcb
unset missing
show $na\
me "${na\
me\
}" "${missing:\
-name}" "${name#\
#*b}" "$\
name"
show "$\
(printf '%s' word)" "$((1 + 2)\
)" $\
'\101'
show "\
" "$@"
"#,
        &[],
        "argc=5\n<abcb>\n<abcb>\n<name>\n<>\n<abcb>\nargc=3\n<word>\n<3>\n<A>\nargc=1\n<>\n",
    );
}

// POSIX.1-2024 2.2: quoting preserves data without changing nested syntax.
#[test]
fn quote_contexts_keep_literal_characters_and_nested_expansions() {
    assert_expansion(
        r#"unset missing
value='a*tail'
show ' |&;<>()$`\"'
show a\ b \# \* \; \$ \\ \"
show "literal; * # \q \$ \` \\ \""
show a\
b "a\
b" 'a\
b'
show "$(printf '%s' ')')" "${missing:-${missing:-a\}b}}"
show "${value#*}" "${value##*}" "${value%*}" "${value%%*}" "${value#a\*}"
"#,
        &[],
        "argc=1\n< |&;<>()$`\\\">\nargc=7\n<a b>\n<#>\n<*>\n<;>\n<$>\n<\\>\n<\">\nargc=1\n<literal; * # \\q $ ` \\ \">\nargc=3\n<ab>\n<ab>\n<a\\\nb>\nargc=2\n<)>\n<a}b>\nargc=5\n<a*tail>\n<>\n<a*tail>\n<>\n<tail>\n",
    );
}

#[test]
fn dollar_single_quotes_decode_named_control_escapes() {
    assert_expansion(
        r#"show $'\a\b\e\f\n\r\t\v\cA\c\\' $'\047\"\\'"#,
        &[],
        "argc=2\n<\x07\x08\x1b\x0c\n\r\t\x0b\x01\x1c>\n<'\"\\>\n",
    );
}

// POSIX.1-2024 2.2.4: escaped bytes are protected from splitting and globbing.
#[test]
fn dollar_single_quotes_preserve_escaped_text_as_one_argument() {
    assert_expansion(
        r#"show $'one\ttwo\nthree' pre$''post $'' $'\101\x42\xC3\xA9' $'\'\"\\*?' $'\cA\c?\e' $'keep\000discard'"#,
        &[],
        "argc=7\n<one\ttwo\nthree>\n<prepost>\n<>\n<ABé>\n<'\"\\*?>\n<\x01\x7f\x1b>\n<keep>\n",
    );
    assert_expansion(
        r#"unset value
show ${value:-$'a\tb'} "$'literal'"
/bin/cat <<$'E\x4eD'
$value
END
"#,
        &[],
        "argc=2\n<a\tb>\n<$'literal'>\n$value\n",
    );
}

// POSIX.1-2024 2.6.3: both substitution forms execute native shell code.
#[test]
fn backquoted_substitution_preserves_status_quoting_and_nested_documents() {
    assert_expansion(
        r#"result=`printf 'a b\n\n'; exit 7`
show "$?" "$result" `printf 'a b'` "`printf 'a b'`"
show `printf '<%s>' \`printf nested\``
/bin/cat <<END
`printf 'document value'`
\`literal\`
END
show "`/bin/cat <<'BODY'
quoted $value
BODY
`"
"#,
        &[],
        "argc=5\n<7>\n<a b>\n<a>\n<b>\n<a b>\nargc=1\n<<nested>>\ndocument value\n`literal`\nargc=1\n<quoted $value>\n",
    );
}

// POSIX.1-2024 2.6.4: integer expressions retain assignment side effects.
#[test]
fn arithmetic_expands_operands_and_short_circuits_without_side_effects() {
    assert_expansion(
        r#"n=-2; offset=2
show "$((n * 3 + 010 + 0xA))" "$((($offset + 1) << 2))" "$((n))" "$(( $n ))"
show "$((a = 4, a += 3))" "$a" "$((a > 5 && a < 9))"
show "$((0 && (a = 90)))" "$((1 || (1 / 0)))" "$((0 ? (a = 80) : 6))" "$a"
show "$(( $(printf 9) + $((1 + 2)) ))"
/bin/cat <<END
sum=$((a + 1))
END
"#,
        &[],
        "argc=4\n<12>\n<12>\n<-2>\n<-2>\nargc=3\n<7>\n<7>\n<1>\nargc=4\n<0>\n<1>\n<6>\n<7>\nargc=1\n<12>\nsum=8\n",
    );
}

#[test]
fn arithmetic_reports_invalid_variables_and_division() {
    for (script, message) in [
        (
            "printf '%s' $((1 / 0)); printf wrong",
            "invalid arithmetic division",
        ),
        (
            "n=bad; printf '%s' $((n + 1)); printf wrong",
            "arithmetic variable is not an integer",
        ),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_zledsh"))
            .args(["-c", script])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        assert_eq!(
            String::from_utf8(output.stderr).unwrap(),
            format!("zledsh: arithmetic expansion: {message}\n")
        );
    }
}

#[test]
fn brace_expansion_is_lexical_and_preserves_literal_braces() {
    let home = tempfile::tempdir().unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_zledsh"))
        .current_dir(home.path())
        .env_clear()
        .env("HOME", home.path())
        .args([
            "-c",
            r#"
value='{x,y}'
printf '<%s>\n' pre{a,{b,c}}{1,2} '{q,r}' \{e,f\} {literal} "$value" {,z}
printf '<%s>\n' {03..01..2} {x..z}
"#,
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"<prea1>\n<prea2>\n<preb1>\n<preb2>\n<prec1>\n<prec2>\n<{q,r}>\n<{e,f}>\n<{literal}>\n<{x,y}>\n<>\n<z>\n<03>\n<01>\n<x>\n<y>\n<z>\n");
    assert!(output.stderr.is_empty(), "{output:?}");
}

// POSIX.1-2024 §§2.5.2 and 2.6: a selected operator word can retain
// positional fields, but quotes must prevent other expansions from splitting.
#[test]
fn nested_defaults_preserve_only_eligible_field_boundaries() {
    assert_expansion(
        r#"
unset missing absent
show pre${missing:-${absent:-"$@"}}post
show "${missing:-$(printf 'x y')}" "$((1 + 2))" "${missing:-{a,b}}"
set --
show ${missing:-${absent:-"$@"}}
show ""${missing:-${absent:-"$@"}}
show pre${missing:-${absent:-"$@"}}post
"#,
        &["first value", "", "last value"],
        "argc=3\n<prefirst value>\n<>\n<last valuepost>\nargc=3\n<x y>\n<3>\n<{a,b}>\nargc=0\nargc=1\n<>\nargc=1\n<prepost>\n",
    );
}

#[test]
fn nested_substitution_lookahead_joins_only_unquoted_continuations() {
    assert_expansion(
        r#"unset absent
show "${absent:-$\
(printf '%s' "$\
(\
(1 + 2)\
)")}"
show "$(printf '%s' 'one\
two')"
value=`printf '%s' 'one\
two'`
show "$value"
show "`printf '%s' 'one\
two'`"
"#,
        &[],
        "argc=1\n<3>\nargc=1\n<one\\\ntwo>\nargc=1\n<one\\\ntwo>\nargc=1\n<onetwo>\n",
    );
}

#[test]
fn continued_extension_tokens_share_logical_lookahead() {
    assert_expansion(
        r#"((\
 n = 7 ))
[[ yes == yes &\
& yes == yes ]] && show "$n"
a\
=(zero one)
show "${a[\
1\
]\
}"
"#,
        &[],
        "argc=1\n<7>\nargc=1\n<one>\n",
    );
}

#[test]
fn named_control_escape_can_delimit_a_quoted_here_document() {
    assert_expansion(
        concat!("/bin/cat <<$'\\e\\cA'\n", "literal $HOME\\\n", "\x1b\x01\n"),
        &[],
        "literal $HOME\\\n",
    );
}

#[test]
fn trim_uses_native_multibyte_character_boundaries() {
    let Some(locale) = available_locale(&["ja_JP.SJIS", "ja_JP.sjis", "ja_JP.Shift_JIS"]) else {
        return;
    };
    assert_expansion_bytes(
        r#"value=$1; show "${value#?}" "${value%?}" "${value#??}" "${value%%?*}""#,
        &[b"\x83\x5c\x83\x5c"],
        locale,
        b"argc=4\n<\x83\x5c>\n<\x83\x5c>\n<>\n<>\n",
    );
}

#[test]
fn czech_collating_elements_and_equivalence_classes_match_in_pattern_runs() {
    let Some(locale) = available_locale(&["cs_CZ.UTF-8", "cs_CZ.utf8"]) else {
        return;
    };
    assert_expansion_bytes(
        r#"
for value in a á b; do case $value in [[=a=]]) printf 'equivalent:%s\n' "$value";; esac; done
for value in ch c h; do case $value in [[.ch.]]) printf 'element:%s\n' "$value";; esac; done
for value in ch7 chmiddle7 ch chmiddlex c7; do
    case $value in [[.ch.]]*[[:digit:]]) printf 'run:%s\n' "$value";; esac
done
value=chmiddle7
show "${value#[[.ch.]]}" "${value##[[.ch.]]*}" "${value%[[:digit:]]}"
"#,
        &[],
        locale,
        "equivalent:a\nequivalent:á\nelement:ch\nrun:ch7\nrun:chmiddle7\nargc=3\n<middle7>\n<>\n<chmiddle>\n".as_bytes(),
    );
}

// XCU 2.2: test the escape and quote contexts independently of glob results.
#[test]
fn quoting_preserves_portable_metacharacters_and_contextual_punctuation() {
    assert_expansion(
        r#"show \|\&\;\<\>\(\)\$\`\\\"\'\ \*\?\[\]\^\-\!\#\~\=\%\{\,\}
show '|&;<>()$`\" 	.
' 'a'\''b'
show "literal*?[#~{};'" "\$\`\\\"\!" "$'literal'"
show "$(printf '%s' ')')" "${missing:-a\}b}" "${missing:-'q'}"
v='a*tail'; p='a*'; show "${v#$p}" "${v#"$p"}" "${v##$p}" "${v##"$p"}""#,
        &[],
        "argc=1\n<|&;<>()$`\\\"' *?[]^-!#~=%{,}>\nargc=2\n<|&;<>()$`\\\" \t.\n>\n<a'b>\nargc=3\n<literal*?[#~{};'>\n<$`\\\"\\!>\n<$'literal'>\nargc=3\n<)>\n<a}b>\n<'q'>\nargc=4\n<*tail>\n<tail>\n<>\n<tail>\n",
    );
}

// XCU 2.2.4: octal stops at three digits; hex stops at a non-digit.
// More than two hex digits are unspecified and are not part of this test.
#[test]
fn numeric_quote_escapes_stop_without_consuming_following_text() {
    assert_expansion_bytes(
        r"show $'\7x\1012\x4g\x41g\377\xFE\'tail'",
        &[],
        "POSIX",
        b"argc=1\n<\x07xA2\x04gAg\xff\xfe'tail>\n",
    );
}

// XCU 2.6.4 applies double-quote backslash rules before evaluation.
#[test]
fn arithmetic_escaped_substitution_markers_do_not_execute_commands() {
    for source in [
        r#"printf '%s' "$((1 + \$( : > marker; printf 2 )))""#,
        r#"printf '%s' "$((1 + \` : > marker; printf 2 \` ))""#,
    ] {
        let home = tempfile::tempdir().unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_zledsh"))
            .env_clear()
            .env("HOME", home.path())
            .env("LC_ALL", "C")
            .current_dir(home.path())
            .args(["-c", source])
            .output()
            .unwrap();
        assert!(!home.path().join("marker").exists(), "{source}: {output:?}");
        assert_eq!(output.status.code(), Some(2), "{source}: {output:?}");
        assert!(output.stdout.is_empty(), "{source}: {output:?}");
        assert!(
            output.stderr.starts_with(b"zledsh: arithmetic expansion:"),
            "{source}: {output:?}"
        );
    }
}

// XCU 2.6.3: adjacent “((” prefers arithmetic. A separated closing
// parenthesis can disambiguate the input in favor of command substitution.
#[test]
fn arithmetic_delimiter_disambiguates_a_subshell_substitution() {
    assert_expansion(
        r#"show "$((1 + 2))" "$((printf right) )" "$( (printf portable) )"
show "$((printf separated)
)""#,
        &[],
        "argc=3\n<3>\n<right>\n<portable>\nargc=1\n<separated>\n",
    );
}

// XCU 2.6.2: '#' is itself a parameter, not just the string-length prefix.
#[test]
fn count_parameter_modifiers_are_distinct_from_string_length() {
    assert_expansion(
        r#"set -- 1 2 3 4 5 6 7 8 9 10
show "${#}" "${##}" "${#-default}" "${#:-default}" "${#+alternate}" "${#:+alternate}"
set --
show "${#?unreachable}" "${#:+zero-is-set}" "${#-$(printf 'should not run' >&2)}""#,
        &[],
        "argc=6\n<10>\n<2>\n<10>\n<10>\n<alternate>\n<alternate>\nargc=3\n<0>\n<zero-is-set>\n<0>\n",
    );
}

#[test]
fn arithmetic_ambiguity_probes_literal_syntax_without_evaluating_it() {
    assert_expansion(
        r#"show "$((printf adjacent))" "$((printf '%s' 'two words'))"
a=0; show "$((a+=2))" "$a" "$((1+2*3))""#,
        &[],
        "argc=2\n<adjacent>\n<two words>\nargc=3\n<2>\n<2>\n<7>\n",
    );
}

#[test]
fn unquoted_at_with_empty_ifs_keeps_nonempty_arguments_distinct() {
    assert_expansion(
        r#"IFS=; show $@; show pre$@post"#,
        &["a b", "c:d"],
        "argc=2\n<a b>\n<c:d>\nargc=2\n<prea b>\n<c:dpost>\n",
    );
}

#[test]
fn parameter_length_counts_shift_jis_characters_not_trail_bytes() {
    let Some(locale) = available_locale(&["ja_JP.SJIS", "ja_JP.sjis"]) else {
        return;
    };
    assert_expansion_bytes(
        r#"value=$1; show "${#value}" "${#1}"
LC_ALL=POSIX; show "${#value}" "${#1}""#,
        &[b"a\x83\x5cb"],
        locale,
        b"argc=2\n<3>\n<3>\nargc=2\n<4>\n<4>\n",
    );
}

#[test]
fn arithmetic_precedence_and_associativity_follow_c_operator_groups() {
    assert_expansion(
        r#"show "$((20 / 5 * 2 % 3))" "$((20 - 8 - 3))" "$((1 + 2 << 2 + 1))" "$((32 >> 2 >> 1))"
show "$((2 == 1 < 2))" "$((1&2==2))" "$((7^3&1))" "$((1|2^3))" "$((0 && 1 | 1))" "$((1 || 0 && 0))"
show "$((0 ? 8 : 1 ? 2 : 3))" "$((!0 + -2 * +3 + (~0 == -1)))"
a=0; b=0; show "$((a=b=7, a+=1, a+b))" "$a" "$b""#,
        &[],
        "argc=4\n<2>\n<9>\n<24>\n<4>\nargc=6\n<0>\n<1>\n<6>\n<1>\n<0>\n<1>\nargc=2\n<2>\n<-4>\nargc=3\n<15>\n<8>\n<7>\n",
    );
}

#[test]
fn arithmetic_probe_yields_to_shell_quotes_and_nested_substitution() {
    assert_expansion(
        r#"v=word
show "$((printf '%s' "$v"))" "$((printf '%s' '((('))" "$((printf '%s' "$(printf nested)"))"
show "$((1 + $(printf 2)))" "$((3 + ${missing:-4}))""#,
        &[],
        "argc=3\n<word>\n<(((>\n<nested>\nargc=2\n<3>\n<7>\n",
    );
}

#[test]
fn arithmetic_probe_accepts_nonidentifier_command_names_and_shell_lists() {
    let dir = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink("/bin/echo", dir.path().join("1tool")).unwrap();
    let source = r#"printf '<%s>\n' "$((1tool native))" "$((printf a; printf b # (((
))" "$((printf '%s' "$((1 + 2))"))""#;
    let out = Command::new(env!("CARGO_BIN_EXE_zledsh"))
        .env_clear()
        .env("HOME", dir.path())
        .env("LC_ALL", "C")
        .env("PATH", ".:/usr/bin:/bin")
        .current_dir(dir.path())
        .args(["-c", source])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert_eq!(out.stdout, b"<native>\n<ab>\n<3>\n");
    assert!(out.stderr.is_empty(), "{out:?}");
}

#[test]
fn arithmetic_disambiguation_preserves_here_document_and_eof_boundaries() {
    assert_expansion(
        "show \"$((/bin/cat <<'END'\n(((\nEND\n))\"",
        &[],
        "argc=1\n<(((>\n",
    );
    let home = tempfile::tempdir().unwrap();
    for (source, diagnostic) in [
        (
            "printf %s $((1 + 2)",
            "expected )) after arithmetic expression",
        ),
        (
            r#"printf '%s' "$(printf 'a\000b')""#,
            "command substitution contains a NUL byte",
        ),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_zledsh"))
            .env_clear()
            .env("HOME", home.path())
            .env("LC_ALL", "C")
            .current_dir(home.path())
            .args(["-c", source])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        assert!(output.stdout.is_empty(), "{output:?}");
        assert_eq!(output.stderr, format!("zledsh: {diagnostic}\n").as_bytes());
    }
}

#[test]
fn arithmetic_probe_can_reject_a_literal_prefix_without_expanding_the_rest() {
    assert_expansion(
        r#"emit() { printf '%s:%s' "$1" "$2"; }
v=tail
show "$((emit ok $v))" "$((/bin/echo via $v))" "$((emit $v with two words ))" "$((emit $v with two))" "$((emit $v 1tool))" "$((emit $v a b+0))"
set -f; show "$((emit $v + * 1))"
v=2; show "$((1 + $v))" "$(( $v + -1 ))""#,
        &[],
        "argc=6\n<ok:tail>\n<via tail>\n<tail:with>\n<tail:with>\n<tail:1tool>\n<tail:a>\nargc=1\n<tail:+>\nargc=2\n<3>\n<1>\n",
    );
}

#[test]
fn arithmetic_probe_recognizes_shell_punctuation_adjacent_to_an_expansion() {
    assert_expansion(
        r#"set -f
emit() { printf '%s' "$1"; }
v=word
show "$((emit $v[x]))" "$((emit $v{x}))" "$((emit $v@x))"
v=2; show "$((1 + ${v}))""#,
        &[],
        "argc=3\n<word[x]>\n<word{x}>\n<word@x>\nargc=1\n<3>\n",
    );
}

// XCU 2.6.3: selecting a grammar must not execute a nested substitution.
#[test]
fn arithmetic_disambiguation_runs_nested_side_effects_only_after_selection() {
    assert_expansion(
        r#"emit() { printf '%s:%s' "$1" "$2"; }
n=1
show "$((n += $(printf a >>trace; printf 2)))" "$n"
show "$((emit $(printf b >>trace; printf chosen) value extra))"
show "$(/bin/cat trace)""#,
        &[],
        "argc=2\n<3>\n<3>\nargc=1\n<chosen:value>\nargc=1\n<ab>\n",
    );
}

#[test]
fn arithmetic_probe_preserves_a_decision_made_before_quoted_text() {
    assert_expansion(
        r#"emit() { printf '%s:%s' "$1" "$2"; }
show "$((emit left \\$))" "$((emit left \\))"
emit=5; show "$((emit))" "$((1 + 2))""#,
        &[],
        "argc=2\n<left:\\$>\n<left:\\>\nargc=2\n<5>\n<3>\n",
    );
}

#[test]
fn substring_expansion_slices_scalars_and_evaluates_arithmetic_bounds() {
    assert_expansion(
        r#"value=abcdef; offset=1; length=2
show "${value:offset + 1:length}" "${value:3}" "${value: -3:2}" "${value:1:-2}"
show "${value:99}" "${value: -99:1}" "${value:2:0}" ${value:99} "${unset:-fallback}"
show "${value:1 ? 2 : 3:1}" "${value:(0 ? 2 : 3):1}" "${value:${unset:-1}:$(printf 2)}"
show "${value::2}" "${value:2:}" "${1:1:2}" "${value:1:\
2}"
value='!a b?'; show ${value:1:3} "${value:1:3}"
( show "${value:2:2}" )"#,
        &["wxyz"],
        concat!(
            "argc=4\n<cd>\n<def>\n<de>\n<bcd>\n",
            "argc=4\n<>\n<>\n<>\n<fallback>\n",
            "argc=3\n<c>\n<d>\n<bc>\n",
            "argc=4\n<ab>\n<>\n<xy>\n<bc>\n",
            "argc=3\n<a>\n<b>\n<a b>\n",
            "argc=1\n< b>\n",
        ),
    );
}

#[test]
fn substring_expansion_preserves_positional_list_boundaries() {
    assert_expansion(
        r#"show "${@:0:2}"
show "${@: -2}" "${@:1:0}" "${@:9}" "${@: -9}"
show pre"${@:1:2}"post
IFS=:; show "${*:1:2}" ${*:1:2}
set --; show "${@:1}" "${*:1}" "${@:0}"
"#,
        &["a b", "", "last"],
        concat!(
            "argc=2\n<expansion-test>\n<a b>\n",
            "argc=2\n<>\n<last>\n",
            "argc=2\n<prea b>\n<post>\n",
            "argc=2\n<a b:>\n<a b>\n",
            "argc=2\n<>\n<expansion-test>\n",
        ),
    );
}

#[test]
fn substring_expansion_slices_sparse_indexed_arrays() {
    assert_expansion(
        r#"items=('a b' gap '' gap tail)
unset 'items[1]' 'items[3]'
show "${items[@]:1:2}" "${items[@]: -2:1}" "${items[@]:5}" "${items[@]: -6}"
show "${items[@]:0:0}" "${items[@]:0:2}" ${items[@]:0:2}
show "${items[@\
]}" "${items[@\
]\
:4}"
IFS=:; index=0
show "${items[*]:0:2}" "${items[index]:1:2}" "${items:2}"
scalar='a b'; show "${scalar[@]:0:1}" "${scalar[0]:2}"
"#,
        &[],
        concat!(
            "argc=3\n<>\n<tail>\n<tail>\n",
            "argc=4\n<a b>\n<>\n<a>\n<b>\n",
            "argc=4\n<a b>\n<>\n<tail>\n<tail>\n",
            "argc=3\n<a b:>\n< b>\n<b>\n",
            "argc=2\n<a b>\n<b>\n",
        ),
    );
}

#[test]
fn substring_expansion_preserves_native_bytes_and_uses_character_offsets() {
    assert_expansion_bytes(
        r#"value=$1; show "${value:1:2}" "${@:1:1}""#,
        &[b"a\xff\x80z"],
        "C",
        b"argc=2\n<\xff\x80>\n<a\xff\x80z>\n",
    );
    let Some(utf8) = available_locale(&["en_US.UTF-8", "C.UTF-8"]) else {
        return;
    };
    assert_expansion_bytes(
        r#"value=$1; show "${value:1:2}" "${value: -2:1}""#,
        &[b"a\xc3\xa9\xffz"],
        utf8,
        b"argc=2\n<\xc3\xa9\xff>\n<\xff>\n",
    );
}

#[test]
fn scalar_slices_snapshot_the_displayed_value_before_evaluating_bounds() {
    assert_expansion(
        r#"value=abcd; show "${value:value=1:value=2}" "$value"
typeset -i16 number=31; show "${#number}" "${number: -2}""#,
        &[],
        "argc=2\n<bc>\n<2>\nargc=2\n<5>\n<1F>\n",
    );
}

#[test]
fn scalar_character_indices_follow_reassignment_and_locale_changes() {
    let Some(utf8) = available_locale(&["en_US.UTF-8", "C.UTF-8"]) else {
        return;
    };
    assert_expansion_bytes(
        r#"value=abc; show "${#value}" "${value: -2:1}"
value=$1; show "${#value}" "${value: -2:1}"
LC_ALL=C; show "${#value}" "${value: -2:1}"
LC_ALL=$2; show "${#value}" "${value: -2:1}""#,
        &[b"a\xc3\xa9\xff", utf8.as_bytes()],
        utf8,
        b"argc=2\n<3>\n<b>\nargc=2\n<3>\n<\xc3\xa9>\nargc=2\n<4>\n<\xa9>\nargc=2\n<3>\n<\xc3\xa9>\n",
    );
}

#[test]
fn substring_expansion_errors_stop_noninteractive_execution() {
    let dir = tempfile::tempdir().unwrap();
    for (command, diagnostic) in [
        ("${value:1 / 0}", "invalid arithmetic division"),
        ("${value:3:-2}", "end precedes offset"),
        ("${@:1:-1}", "negative list length"),
        ("${items[@]:0:-1}", "negative list length"),
        ("${missing:0:1}", "missing: parameter is unset"),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_zledsh"))
            .current_dir(dir.path())
            .env_clear()
            .env("HOME", dir.path())
            .env("PATH", "/usr/bin:/bin")
            .env("LC_ALL", "C")
            .args(["-uc", &format!("value=abcd; items=(a b); set -- a; printf '%s' \"{command}\"; printf wrong > continued")])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        assert!(output.stdout.is_empty(), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(diagnostic),
            "{output:?}"
        );
        assert!(!dir.path().join("continued").exists());
    }
}
