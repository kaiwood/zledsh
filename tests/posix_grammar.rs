//! Acceptance cases from POSIX.1-2024 Shell Command Language §2.10.2.
use std::{fs, process::Command};

fn check(cases: &[(&str, &str, &str)]) {
    for &(production, source, expected) in cases {
        let home = tempfile::tempdir().unwrap();
        fs::write(home.path().join("input"), b"data\n").unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_zledsh"))
            .env_clear()
            .env("HOME", home.path())
            .env("PATH", "/usr/bin:/bin")
            .env("LC_ALL", "C")
            .current_dir(home.path())
            .args(["-c", source])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(0), "{production}: {output:?}");
        assert_eq!(output.stdout, expected.as_bytes(), "{production}");
        assert!(output.stderr.is_empty(), "{production}: {output:?}");
    }
}

#[test]
fn programs_lists_and_pipelines() {
    check(&[
        ("blank program", "\n\n", ""),
        ("leading and trailing linebreak", "\n\nprintf a\n\n", "a"),
        ("complete commands", "printf a\n\nprintf b", "ab"),
        ("complete command with separator", "printf a;", "a"),
        (
            "list with both separators",
            "printf a; true & wait; printf b",
            "ab",
        ),
        (
            "and_or and linebreak",
            "true &&\n printf a; false ||\n printf b",
            "ab",
        ),
        (
            "negated pipeline",
            "! false |\n true || printf negated",
            "negated",
        ),
        (
            "term and compound list",
            "(\n printf a; printf b\n printf c); (printf d;)",
            "abcd",
        ),
    ]);
}

#[test]
fn compounds_and_case_alternatives() {
    check(&[
        ("brace group", "{ printf a; }", "a"),
        ("subshell", "(printf a)", "a"),
        ("for", "for n in a b; do printf '%s' \"$n\"; done", "ab"),
        ("case without items", "case a\n in\n esac", ""),
        ("case list", "case a in z) ;; (b|a) printf a;; esac", "a"),
        ("case list ns, one item", "case a in a) printf a; esac", "a"),
        (
            "case list ns, prior case list",
            "case a in z) ;; a)\n esac",
            "",
        ),
        (
            "case item, empty fallthrough",
            "case a in a) ;& b) printf b;; esac",
            "b",
        ),
        (
            "case item, nonempty fallthrough",
            "case a in a) printf a;& b) printf b;; esac",
            "ab",
        ),
        ("if without else", "if true; then printf a; fi", "a"),
        (
            "elif without else",
            "if false; then :; elif true; then printf a; fi",
            "a",
        ),
        (
            "elif and else",
            "if false; then :; elif false; then :; else printf a; fi",
            "a",
        ),
        (
            "standalone else",
            "if false; then :; else printf a; fi",
            "a",
        ),
        (
            "while",
            "n=a; while [ \"$n\" = a ]; do printf a; n=b; done",
            "a",
        ),
        (
            "until",
            "n=a; until [ \"$n\" = b ]; do printf a; n=b; done",
            "a",
        ),
        ("function body", "f()\n (printf a); f", "a"),
        (
            "function body redirect list",
            "f() { printf a; } > output 2> err; f; /bin/cat output",
            "a",
        ),
    ]);
}

#[test]
fn simple_words_and_redirect_productions() {
    check(&[
        (
            "command with prefix and suffix",
            "x=a /usr/bin/printenv x",
            "a\n",
        ),
        ("command with prefix", "< input /bin/cat", "data\n"),
        (
            "redirection-only prefix list",
            ">out >second; [ -f out ] && [ -f second ]",
            "",
        ),
        (
            "assignment-only prefix list",
            "x=a y=b; printf '%s%s' \"$x\" \"$y\"",
            "ab",
        ),
        ("command suffix, two words", "printf '%s' a", "a"),
        ("command without suffix", "true", ""),
        (
            "command suffix, redirect only",
            "/bin/cat < 'input'",
            "data\n",
        ),
        (
            "command suffix, two redirects",
            "/bin/cat < input > out; /bin/cat out",
            "data\n",
        ),
        (
            "compound command redirects",
            "{ /bin/cat; } 0<input 1>out; /bin/cat out",
            "data\n",
        ),
        (
            "input and output duplication",
            "/bin/cat 3<input <&3 4>&1 >&4",
            "data\n",
        ),
        (
            "append and force",
            "printf old >out; printf a >|out; printf b >>out; /bin/cat out",
            "ab",
        ),
        ("read-write", "/bin/cat <>input", "data\n"),
        ("here delimiter", "/bin/cat << END\na\nEND\n", "a\n"),
        (
            "numbered tab-stripping here",
            "/bin/cat 3<<- 'END' <&3\n\t$a\n\tEND\n",
            "$a\n",
        ),
    ]);
}

#[test]
fn opening_parentheses_delimit_reserved_words_without_blanks() {
    check(&[
        ("negated adjacent subshell", "!(false) && printf a", "a"),
        ("adjacent if and then lists", "if(:);then(printf b);fi", "b"),
        (
            "continued keyword and adjacent subshell",
            "i\\\nf(:); then printf c; fi",
            "c",
        ),
        (
            "adjacent case pattern",
            "case first in(first) printf d;;esac",
            "d",
        ),
        (
            "aliased name next to function parentheses",
            "alias fn='printf alias'\nfn() { printf body; }\n'fn'",
            "body",
        ),
    ]);
}

// POSIX.1-2024 §2.3 rules 2 and 3: extend an operator only when the
// next logical character can form part of it.
#[test]
fn operator_lookahead_uses_logical_adjacency() {
    check(&[
        (
            "continued force redirect, then a separate pipeline",
            "set -C; printf a >|out; printf b >\\\n|out|/bin/cat; /bin/cat out",
            "b",
        ),
        (
            "continued read-write and input duplication",
            "/bin/cat 3<\\\n>input <\\\n&3",
            "data\n",
        ),
        (
            "continued plain here operator",
            "/bin/cat <\\\n<END\ndata\nEND\n",
            "data\n",
        ),
        (
            "single operators delimit their neighbors",
            "(printf a);\\\n(printf b)|\\\n/bin/cat; true &\\\nwait",
            "ab",
        ),
        (
            "single case-pattern separator, then continued terminators",
            "case a in (b|\\\na) printf a;\\\n& (c) printf b;\\\n; esac",
            "ab",
        ),
        (
            "quoted second character terminates the operator",
            "printf a >'|out'; /bin/cat './|out'",
            "a",
        ),
    ]);
}

#[test]
fn operators_do_not_join_across_blanks_or_accept_invalid_neighbors() {
    for source in [
        "printf wrong & \\\n& true",
        "printf wrong | \\\n| true",
        "printf wrong > \\\n|out",
        "printf wrong ;\\\n& true",
        "case a in (b|\\\n|a) printf wrong;; esac",
    ] {
        let home = tempfile::tempdir().unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_zledsh"))
            .env_clear()
            .env("HOME", home.path())
            .env("PATH", "/usr/bin:/bin")
            .env("LC_ALL", "C")
            .current_dir(home.path())
            .args(["-c", source])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{source:?}: {output:?}");
        assert!(output.stdout.is_empty(), "{source:?}: {output:?}");
        assert!(
            output.stderr.starts_with(b"zledsh:"),
            "{source:?}: {output:?}"
        );
        assert!(!home.path().join("out").exists(), "{source:?}");
    }
}
