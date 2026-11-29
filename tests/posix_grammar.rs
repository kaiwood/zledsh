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

// Rule 1 applies at cmd_name (via 7a) and when a keyword is the only
// valid next token. After cmd_prefix, cmd_word uses 7b instead.
#[test]
fn reserved_words_follow_grammar_position_not_spelling_alone() {
    let home = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink("/bin/echo", home.path().join("then")).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_zledsh"))
        .env_clear()
        .env("HOME", home.path())
        .env("PATH", ".:/usr/bin:/bin")
        .current_dir(home.path())
        .args([
            "-c",
            r#"alias then='printf wrong'
if true; th\
en printf '%s\n' then; fi
> redirected then after-redirect
mark=yes then after-assignment
then_word=then; "$then_word" after-expansion
/bin/cat redirected
"#,
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert_eq!(
        out.stdout,
        b"then\nafter-assignment\nafter-expansion\nafter-redirect\n"
    );
    assert!(out.stderr.is_empty(), "{out:?}");
    assert_eq!(
        fs::read(home.path().join("redirected")).unwrap(),
        b"after-redirect\n"
    );
}

#[test]
fn self_delimited_compound_terms_can_end_before_reserved_words() {
    check(&[
        (
            "if condition without trailing separator",
            "if (:)then printf yes; fi",
            "yes",
        ),
        (
            "brace body without trailing separator",
            "{ { printf group; } }",
            "group",
        ),
        (
            "while condition without trailing separator",
            "while (false) do printf wrong; done",
            "",
        ),
        (
            "last case body without trailing separator",
            "case x in x) (printf case) esac",
            "case",
        ),
        (
            "AND-OR condition ending with compound stage",
            "if : && : | (:) then printf yes; fi",
            "yes",
        ),
    ]);
}

// Rule 8 classifies a raw NAME in fname, not an expanded or quote-removed word.
#[test]
fn rule_eight_distinguishes_function_tokens_from_words() {
    check(&[
        (
            "portable continued Name",
            "_f\\\n2 ()\n(printf '%s' \"$1\")\n_f2 name",
            "name",
        ),
        (
            "same spelling as variable",
            "f=value; f() { printf '%s' \"$f\"; }; f",
            "value",
        ),
        (
            "Name spelling as ordinary argument",
            "printf '%s' _f2",
            "_f2",
        ),
    ]);
    reject(&[
        ("reserved name", "then() { : > touched; }"),
        ("quoted name", "'name'() { : > touched; }"),
        ("escaped name", "n\\ame() { : > touched; }"),
        ("expanded name", "${name}() { : > touched; }"),
        ("assignment-like candidate", "name=value() { : > touched; }"),
        ("invalid identifier", "2name() { : > touched; }"),
    ]);
}

fn reject(cases: &[(&str, &str)]) {
    for &(reason, source) in cases {
        let home = tempfile::tempdir().unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_zledsh"))
            .env_clear()
            .env("HOME", home.path())
            .env("PATH", "/usr/bin:/bin")
            .env("LC_ALL", "C")
            .current_dir(home.path())
            .args(["-c", source])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2), "{reason}: {source:?}: {out:?}");
        assert!(out.stdout.is_empty(), "{reason}: {out:?}");
        assert!(out.stderr.starts_with(b"zledsh:"), "{reason}: {out:?}");
        assert!(!home.path().join("touched").exists(), "{reason}");
    }
}

#[test]
fn published_productions_reject_missing_symbols_and_wrong_separators() {
    reject(&[
        (
            "complete_command cannot start with a separator",
            "; : > touched",
        ),
        ("pipeline requires command after pipe", ": > touched |"),
        ("AND-OR list requires right pipeline", ": > touched &&"),
        (
            "pipe_sequence expects command, not pipeline negation",
            ": > touched | ! true",
        ),
        ("compound_list cannot be empty", "{ } > touched"),
        ("subshell requires compound_list", "() > touched"),
        (
            "term requires separator between commands",
            "{ (:) (:) } > touched",
        ),
        ("if condition cannot be empty", "if then : > touched; fi"),
        ("if requires unquoted then", "if :; 'then' : > touched; fi"),
        (
            "if command still needs then after simple command arguments",
            "if : then : > touched; fi",
        ),
        (
            "if requires nonempty else",
            "if :; then : > touched; else fi",
        ),
        (
            "while requires unquoted do",
            "while (false) 'do' : > touched; done",
        ),
        (
            "for name cannot be quoted",
            "for 'name'; do : > touched; done",
        ),
        (
            "for wordlist requires sequential separator",
            "for x in 1 & do : > touched; done",
        ),
        (
            "case requires unquoted in",
            "case x 'in' x) : > touched;; esac",
        ),
        (
            "case pattern list cannot end in pipe",
            "case x in x|) : > touched;; esac",
        ),
        ("case terminator is not a list separator", ": > touched;; :"),
        (
            "function parentheses cannot contain a word",
            "f(x) { : > touched; }",
        ),
        (
            "function body must be a compound command",
            "f() : > touched",
        ),
        ("redirection must have a word operand", ": > touched <"),
        ("here-document requires delimiter word", ": > touched <<"),
    ]);
}

// XCU 2.10.2: exercise minimal alternatives that can share output only
// when the parser accepts them in the prescribed positions.
#[test]
fn grammar_distinguishes_case_items_words_and_redirection_prefixes() {
    check(&[
        (
            "single wordlist word",
            "for k in a; do printf %s \"$k\"; done",
            "a",
        ),
        ("case empty final item", "case x in x)\nesac", ""),
        (
            "case final item with unterminated body",
            "case x in x) (printf x) esac",
            "x",
        ),
        (
            "case terminated items",
            "case x in y);; x) printf x;; esac",
            "x",
        ),
        (
            "literal esac pattern",
            "case esac in (esac) printf x;; esac",
            "x",
        ),
        (
            "recursive pattern list",
            "case esac in a|b|esac) printf x;; esac",
            "x",
        ),
        (
            "cmd_prefix followed by cmd_word without suffix",
            ">out v=x :; test -f out; printf %s \"$v\"",
            "x",
        ),
        (
            "repeated redirects before cmd_word",
            ">out >other printf x; /bin/cat out other",
            "x",
        ),
        (
            "repeated assignments before cmd_word",
            "x=a y=b :; printf %s \"$x$y\"",
            "ab",
        ),
        (
            "assignment and redirect suffix interleave",
            "x=a printf '%s' >out x; /bin/cat out",
            "x",
        ),
        (
            "embedded equals does not make an assignment",
            "unset v; ${v:-printf$(unused='='; :)} '%s' '='",
            "=",
        ),
    ]);
}

#[test]
fn rule_seven_requires_a_portable_name_before_the_assignment_equals() {
    use std::os::unix::fs::symlink;

    let home = tempfile::tempdir().unwrap();
    for name in ["=leading", "invalid-name=value", "quoted=value"] {
        symlink("/bin/echo", home.path().join(name)).unwrap();
    }
    let out = Command::new(env!("CARGO_BIN_EXE_zledsh"))
        .current_dir(home.path())
        .env_clear()
        .env("HOME", home.path())
        .env("PATH", ".:/usr/bin:/bin")
        .env("LC_ALL", "C")
        .args([
            "-c",
            r#"=leading leading
invalid-name=value invalid
quoted\=value quoted
A_2='one two' /usr/bin/printenv A_2
${unset:-printf$(nested='='; :)} '%s\n' nested"#,
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert_eq!(out.stdout, b"leading\ninvalid\nquoted\none two\nnested\n");
    assert!(out.stderr.is_empty(), "{out:?}");
}
