use std::{fs, process::Command};

fn assert_paths(files: &[&str], source: &str, expected: &str) {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let work = dir.path().join("work");
    fs::create_dir(&home).unwrap();
    fs::create_dir(&work).unwrap();
    for name in files {
        let path = work.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "file contents\n").unwrap();
    }
    let output = Command::new(env!("CARGO_BIN_EXE_zledsh"))
        .current_dir(work)
        .env_clear()
        .env("HOME", home)
        .env("PATH", "/usr/bin:/bin")
        .env("LC_ALL", "C")
        .args(["-c", source])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    assert_eq!(String::from_utf8(output.stdout).unwrap(), expected);
}

// POSIX.1-2024 Shell Command Language 2.6.6 and 2.14.3.
#[test]
fn basic_patterns_expand_and_unmatched_patterns_are_unchanged() {
    assert_paths(
        &["a space.txt", "b.txt", "c.log"],
        r#"printf '<%s>\n' a*.txt ?.txt *.missing"#,
        "<a space.txt>\n<b.txt>\n<*.missing>\n",
    );
}

#[test]
fn wildcard_widths_distinguish_zero_one_and_many_characters() {
    assert_paths(
        &["x", "xa", "xab", "y"],
        r#"printf '<%s>\n' x* x? x?? xy*"#,
        "<x>\n<xa>\n<xab>\n<xa>\n<xab>\n<xy*>\n",
    );
}

#[test]
fn only_unquoted_metacharacters_are_active() {
    assert_paths(
        &["x*1.txt", "x?2.txt", "xy3.txt"],
        r#"pattern='xy?.txt'
printf '<%s>\n' 'x*.txt' x\?.txt x"*"?.txt x\??.txt "$pattern" $pattern $(printf 'xy*.txt')
"#,
        "<x*.txt>\n<x?.txt>\n<x*1.txt>\n<x?2.txt>\n<xy?.txt>\n<xy3.txt>\n<xy3.txt>\n",
    );
}

#[test]
fn bracket_expressions_match_lists_ranges_negation_and_classes() {
    assert_paths(
        &["x1", "x2", "x3", "xa", "xb", "x-", "x]", "x[1]"],
        r#"printf '<%s>\n' x[13] x[1-3] x[!2ab] x[[:digit:]] x[1'-'3] x[]] x\[1\] x[unterminated
"#,
        "<x1>\n<x3>\n<x1>\n<x2>\n<x3>\n<x->\n<x1>\n<x3>\n<x]>\n<x1>\n<x2>\n<x3>\n<x->\n<x1>\n<x3>\n<x]>\n<x[1]>\n<x[unterminated>\n",
    );
}

#[test]
fn pathname_components_and_explicit_leading_dots() {
    assert_paths(
        &[
            "tree/one/a.txt",
            "tree/one/.hidden.txt",
            "tree/two/b.txt",
            "tree/.secret/c.txt",
            "tree/plain.txt",
            "m[n/o]p.txt",
        ],
        r#"printf '<%s>\n' tree/*.txt tree/*/?.txt tree/.*/*.txt tree/*/"."*.txt m[n/o]p.*
"#,
        "<tree/plain.txt>\n<tree/one/a.txt>\n<tree/two/b.txt>\n<tree/.secret/c.txt>\n<tree/one/.hidden.txt>\n<m[n/o]p.txt>\n",
    );
}

#[test]
fn argument_and_for_list_patterns_expand_but_redirections_and_assignments_do_not() {
    assert_paths(
        &["report-1.txt", "report-2.txt", "report-?.txt"],
        r#"saved=report-?.txt
export other=report-[12].txt
printf '<%s>\n' "$saved" "$other"
for entry in report-[12].txt; do printf '<%s>\n' "$entry"; done
printf 'only the literal file\n' >report-?.txt
/bin/cat <$(printf 'report-?.txt') | /bin/cat
/bin/cat <report-1.txt
/bin/cat <<EOF
report-[12].txt
$saved
EOF
"#,
        "<report-?.txt>\n<report-[12].txt>\n<report-1.txt>\n<report-2.txt>\nonly the literal file\nfile contents\nreport-[12].txt\nreport-?.txt\n",
    );
}

#[test]
fn matches_are_sorted_per_pattern_in_c_locale() {
    assert_paths(
        &[
            "order-zoo",
            "order-apple",
            "order-Zebra",
            "order-2",
            "a/end",
            "a-/end",
        ],
        r#"printf '<%s>\n' order-z* order-* a*//end"#,
        "<order-zoo>\n<order-2>\n<order-Zebra>\n<order-apple>\n<order-zoo>\n<a-//end>\n<a//end>\n",
    );
}

#[test]
fn globbing_follows_splitting_but_never_resplits_or_reglobs_the_matches() {
    assert_paths(
        &["item one.txt", "item*.txt", "item2.txt", "next space.log"],
        r#"patterns='item*.txt:next*.log'; IFS=' :'
show() { printf 'argc=%s\n' "$#"; for arg; do printf '<%s>\n' "$arg"; done; }
show $patterns "$patterns" item"*".txt
"#,
        "argc=6\n<item one.txt>\n<item*.txt>\n<item2.txt>\n<next space.log>\n<item*.txt:next*.log>\n<item*.txt>\n",
    );
}

// POSIX.1-2024 §2.6: initial expansions run left to right before splitting
// and globbing, and quote removal must not activate a protected wildcard.
#[test]
fn mixed_word_expands_left_to_right_before_splitting_and_globbing() {
    assert_paths(
        &["7 space.txt", "8 space.txt"],
        r#"
IFS=' :'
unset pattern
printf '<%s>\n' $((n=7))${pattern:=$(printf ':%s*.txt' "$n")} "*"
printf 'pattern=<%s>\n' "$pattern"
"#,
        "<7>\n<7 space.txt>\n<*>\npattern=<:7*.txt>\n",
    );
}

#[test]
fn backslashes_from_unquoted_expansions_can_escape_pattern_characters() {
    assert_paths(
        &["q*1.txt", "q21.txt", "r\\1.txt"],
        r#"match='q\*?.txt'; missing='q\*?.missing'; inactive='q\*1.txt'
printf '<%s>\n' $match $missing $inactive 'r\'?.txt
"#,
        "<q*1.txt>\n<q\\*?.missing>\n<q\\*1.txt>\n<r\\1.txt>\n",
    );
}

#[test]
fn noglob_preserves_field_splitting_and_does_not_disable_case_patterns() {
    assert_paths(
        &["a.txt", "b.txt"],
        r#"
set -f -- keep
words='*.txt extra'
printf '<%s>\n' "$-" "$1" $words
for value in *.txt; do printf '<%s>\n' "$value"; done
case a.txt in *.txt) printf 'matched\n';; esac
( set +o noglob; printf '<%s>\n' *.txt )
printf '<%s>\n' *.txt
true | eval 'printf "<%s>\n" *.txt'
set +f
printf '<%s>\n' *.txt
"#,
        "<f>\n<keep>\n<*.txt>\n<extra>\n<*.txt>\nmatched\n<a.txt>\n<b.txt>\n<*.txt>\n<*.txt>\n<a.txt>\n<b.txt>\n",
    );
}

#[test]
fn noglob_can_be_enabled_at_invocation() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("a.txt"), "").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_zledsh"))
        .current_dir(dir.path())
        .env_clear()
        .env("HOME", dir.path())
        .args(["-fc", "printf '<%s>\\n' \"$-\" *.txt"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    assert_eq!(output.stdout, b"<f>\n<*.txt>\n");
}

#[test]
fn opt_in_globstar_matches_zero_or_more_visible_directory_levels() {
    assert_paths(
        &[
            "top.txt",
            "a/next.txt",
            "a/b/deep.txt",
            ".hidden/secret.txt",
        ],
        r#"
printf '<%s>\n' **/*.txt
set -o globstar
printf '<%s>\n' **/*.txt
printf '<%s>\n' a/**/
printf '<%s>\n' '**'/*.txt
set -f
printf '<%s>\n' **/*.txt
"#,
        "<a/next.txt>\n<a/b/deep.txt>\n<a/next.txt>\n<top.txt>\n<a/>\n<a/b/>\n<**/*.txt>\n<**/*.txt>\n",
    );
}

#[test]
fn adjacent_globstars_preserve_matches_without_following_discovered_symlinks() {
    assert_paths(
        &[
            "top.txt",
            "a/next.txt",
            "a/b/deep.txt",
            ".hidden/secret.txt",
        ],
        r#"
/bin/ln -s a linked
set -o globstar
base=$(pwd)
for path in "$base"/**/**; do printf '<%s>\n' "${path#"$base"/}"; done
printf '<%s>\n' **/**/
printf '<%s>\n' linked/**/**/deep.txt
"#,
        "<a>\n<a/b>\n<a/b/deep.txt>\n<a/next.txt>\n<linked>\n<top.txt>\n<a/>\n<a/b/>\n<linked/b/deep.txt>\n",
    );
}

#[test]
fn pathname_expansion_skips_permission_denied_and_non_directory_branches() {
    use std::os::unix::fs::{PermissionsExt, symlink};

    if unsafe { libc::geteuid() } == 0 {
        eprintln!("permission-denied fixture requires an unprivileged user");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let work = dir.path();
    for name in ["branches/open", "branches/no-search", "no-read"] {
        fs::create_dir_all(work.join(name)).unwrap();
        fs::write(work.join(name).join("leaf"), "").unwrap();
    }
    fs::create_dir(work.join("branches/no-search/child")).unwrap();
    fs::write(work.join("branches/no-search/child/leaf"), "").unwrap();
    fs::write(work.join("branches/regular"), "").unwrap();
    symlink("loop", work.join("branches/loop")).unwrap();
    let no_read = work.join("no-read");
    let no_search = work.join("branches/no-search");
    fs::set_permissions(&no_read, fs::Permissions::from_mode(0o100)).unwrap();
    fs::set_permissions(&no_search, fs::Permissions::from_mode(0o400)).unwrap();
    let read_error = fs::read_dir(&no_read).and_then(|mut entries| entries.next().transpose());
    let search_error = fs::symlink_metadata(no_search.join("leaf"));
    let out = Command::new(env!("CARGO_BIN_EXE_zledsh"))
        .env_clear()
        .env("HOME", work)
        .env("LC_ALL", "C")
        .current_dir(work)
        .args([
            "-c",
            "printf '<%s>\\n' no-read/* branches/*/leaf branches/*/le* branches/*/child/le*",
        ])
        .output();
    for path in [&no_read, &no_search] {
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }
    assert_eq!(read_error.unwrap_err().raw_os_error(), Some(libc::EACCES));
    assert_eq!(search_error.unwrap_err().raw_os_error(), Some(libc::EACCES));
    let out = out.unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert_eq!(
        out.stdout,
        b"<no-read/*>\n<branches/open/leaf>\n<branches/no-search/leaf>\n<branches/open/leaf>\n<branches/*/child/le*>\n"
    );
    assert!(out.stderr.is_empty(), "{out:?}");
}

// XCU 2.14.1: hyphen at either end of the bracket list is literal.
#[test]
fn bracket_lists_match_literal_hyphen_at_either_end() {
    assert_paths(
        &["x-", "xa", "xb", "x]"],
        "printf '<%s>\\n' x[-a] x[a-] x[!]-]",
        "<x->\n<xa>\n<x->\n<xa>\n<xa>\n<xb>\n",
    );
}
