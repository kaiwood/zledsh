use super::*;

#[test]
fn word_deletion_and_tab_complete_a_name_with_spaces() {
    let mut tty = Terminal::start("edit> ", &[], |home| {
        fs::write(home.join("file with space"), "completed-content\n").unwrap()
    });
    tty.expect("edit> ");
    tty.send("/bin/cat wrong\x17fi\t\n");
    tty.expect("\r\ncompleted-content\r\n");
    tty.expect("edit> ");
    tty.finish();
}

#[test]
fn tab_inserts_all_glob_matches_as_literal_arguments() {
    let mut tty = Terminal::start("glob> ", &[], |home| {
        for name in ["alpha.md", "beta $draft.md", ".hidden.md", "other.txt"] {
            fs::write(home.join(name), "").unwrap();
        }
    });
    tty.expect("glob> ");
    tty.send("printf '<%s>\\n' *.md\t");
    tty.expect("glob> printf '<%s>\\n' alpha.md 'beta $draft.md' ");
    tty.send("\n");
    tty.expect("\r\n<alpha.md>\r\n<beta $draft.md>\r\n");
    tty.expect("glob> ");

    // Replace only the word to the left of the cursor, preserving the tail.
    tty.send("printf '<%s>\\n' [ab]*'.md' tail");
    tty.send(&"\x1b[D".repeat(" tail".len()));
    tty.send("\t");
    tty.expect("glob> printf '<%s>\\n' alpha.md 'beta $draft.md' tail");
    tty.send("\n");
    tty.expect("\r\n<alpha.md>\r\n<beta $draft.md>\r\n<tail>\r\n");
    tty.expect("glob> ");
    tty.finish();
}

#[test]
fn tab_expands_globstar_without_changing_execution_options() {
    let mut tty = Terminal::start("glob> ", &[], |home| {
        fs::create_dir_all(home.join("docs/deep")).unwrap();
        std::os::unix::fs::symlink("docs", home.join("link")).unwrap();
        for name in ["docs/deep/b.md", "docs/a.md", "root.md"] {
            fs::write(home.join(name), "").unwrap();
        }
    });
    tty.expect("glob> ");
    tty.send("printf '<%s>\\n' **/*.md\t");
    tty.expect("docs/a.md docs/deep/b.md root.md ");
    tty.send("\n");
    tty.expect("\r\n<docs/a.md>\r\n<docs/deep/b.md>\r\n<root.md>\r\n");
    tty.expect("glob> ");
    tty.send("printf '<%s>\\n' **/*.md\n");
    tty.expect("\r\n<docs/a.md>\r\n<link/a.md>\r\n");
    tty.expect("glob> ");
    tty.finish();
}

#[test]
fn tab_leaves_literal_and_unmatched_patterns_alone() {
    let mut tty = Terminal::start("glob> ", &[], |home| {
        fs::write(home.join("alpha.md"), "").unwrap();
    });
    tty.expect("glob> ");
    for pattern in ["'*.md'", "\\*.md", "*.missing"] {
        tty.send(&format!("printf '<%s>\\n' {pattern}\t\n"));
        let literal = pattern.trim_matches('\'').trim_start_matches('\\');
        tty.expect(&format!("\r\n<{literal}>\r\n"));
        tty.expect("glob> ");
    }
    tty.send("set -f\n");
    tty.expect("glob> ");
    tty.send("printf '<%s>\\n' *.md\t\n");
    tty.expect("\r\n<*.md>\r\n");
    tty.expect("glob> ");
    tty.finish();
}

#[test]
fn erasing_a_completion_does_not_repeat_the_multiline_prompt_header() {
    let mut tty = Terminal::start("prompt header\n$ ", &[], |home| {
        fs::write(home.join("report"), "").unwrap();
    });
    tty.expect("prompt header\r\n$ ");
    tty.send("printf '%s\\n' rep\t");
    tty.expect("report ");
    tty.send("\x7f\x7f\x7f\x7f\x7f\x7f\x7freplacement\n");
    let output = tty.expect("\r\nreplacement\r\n");
    assert!(!output.contains("prompt header"), "{output:?}");
    tty.expect("prompt header\r\n$ ");
    tty.send("\x0c");
    tty.expect("\x1b[H\x1b[2Jprompt header\r\n\r\x1b[J$ ");
    tty.finish();
}

#[test]
fn completion_uses_live_home_without_replacing_the_tilde() {
    let mut tty = Terminal::start("home> ", &[], |home| {
        let notes = home.join("other home/notes");
        fs::create_dir_all(&notes).unwrap();
        fs::write(notes.join("report draft"), "home-completed-content\n").unwrap();
    });
    tty.expect("home> ");
    tty.send("HOME=\"$HOME/other home\"\n");
    tty.expect("\x1b[?2004hhome> ");
    tty.send("/bin/cat ~\t");
    tty.expect("/bin/cat ~/");
    tty.send("no\t");
    tty.expect("notes/");
    tty.send("re\t");
    tty.expect("report\\ draft ");
    tty.send("\n");
    tty.expect("\r\nhome-completed-content\r\n");
    tty.expect("home> ");
    tty.finish();
}

#[test]
fn ambiguous_completion_lists_and_cycles_in_both_directions() {
    let mut tty = Terminal::start("suggest> ", &[], |home| {
        fs::create_dir(home.join(".zled-dir")).unwrap();
        fs::write(home.join(".zledsh notes"), "selected-file-content\n").unwrap();
        fs::write(home.join(".zledshrc.example"), "different-file-content\n").unwrap();
    });
    tty.expect("suggest> ");
    tty.send("/bin/cat ~/.zled\t");
    tty.expect("suggest> /bin/cat ~/.zled\r\x1bD.zled-dir/  .zledsh\\ notes  .zledshrc.example");
    tty.expect("\x1b[1A\r");
    for (key, candidate) in [
        ("\t", ".zled-dir/"),
        ("\t", ".zledsh\\ notes"),
        ("\t", ".zledshrc.example"),
        ("\t", ".zled-dir/"),
        ("\x1b[Z", ".zledshrc.example"),
        ("\x1b[Z", ".zledsh\\ notes"),
    ] {
        tty.send(key);
        tty.expect(&format!("suggest> /bin/cat ~/{candidate}\r\x1bD"));
        tty.expect(&format!("\x1b[7m{candidate}\x1b[27m"));
        tty.expect("\x1b[1A\r");
    }
    tty.send("\n");
    assert!(
        tty.expect("\r\nselected-file-content\r\n")
            .contains("\x1b[1B\r\x1b[J")
    );
    tty.expect("suggest> ");
    tty.finish();
}

#[test]
fn completion_extends_shared_prefix_and_restarts_after_edit() {
    let mut tty = Terminal::start("suggest> ", &[], |home| {
        fs::write(home.join("report-a"), "report-a-content\n").unwrap();
        fs::write(home.join("report-b"), "report-b-content\n").unwrap();
    });
    tty.expect("suggest> ");
    tty.send("/bin/cat ~/re\t");
    tty.expect("suggest> /bin/cat ~/report-\r\x1bDreport-a  report-b");
    tty.expect("\x1b[1A\r");
    tty.send("b\t");
    assert!(tty.expect("b ").contains("\x1b[1B\r\x1b[J"));
    tty.send("\n");
    tty.expect("\r\nreport-b-content\r\n");
    tty.expect("suggest> ");
    tty.finish();
}

#[test]
fn slow_completion_does_not_stall_editor_or_leave_worker_running() {
    let mut tty = Terminal::start("complete> ", &[], |home| {
        fs::write(
            home.join(".zledshrc"),
            r#"_slow() { /bin/sh -c 'echo $$ > worker; exec /bin/sleep 15'; }
complete -F _slow printf
"#,
        )
        .unwrap()
    });
    tty.expect("complete> ");
    tty.send("printf survived\t\n");
    tty.expect("\r\nsurvived");
    tty.expect("complete> ");
    let worker = fs::read_to_string(tty.home().join("worker")).unwrap();
    until(|| {
        let state = Command::new("/bin/ps")
            .args(["-o", "stat=", "-p", worker.trim()])
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&state.stdout);
        (text.trim().is_empty() || text.trim().starts_with('Z')).then_some(())
    });
    tty.finish();
}

#[test]
fn completion_keeps_paths_inside_quotes_and_respects_typed_escapes() {
    let mut tty = Terminal::start("quote-tab> ", &[], |home| {
        fs::write(home.join("mid path.txt"), b"original path\n").unwrap();
        fs::create_dir(home.join("some directory")).unwrap();
        fs::write(home.join("some directory/file name"), b"escaped path\n").unwrap();
        fs::write(home.join("a'b.txt"), b"single quote\n").unwrap();
        fs::write(home.join("x$y.txt"), b"double quote\n").unwrap();
    });
    tty.expect("quote-tab> ");
    for (command, expected) in [
        ("/bin/cat some\\ directory/fi\t\n", "escaped path"),
        ("/bin/cat 'a\t\n", "single quote"),
        ("/bin/cat \"x\t\n", "double quote"),
    ] {
        tty.send(command);
        tty.expect(&format!("\r\n{expected}\r\n"));
        tty.expect("quote-tab> ");
    }
    let tail = " path.txt'";
    tty.send(&format!(
        "/bin/cat 'mid{tail}{}\t\n",
        "\x1b[D".repeat(tail.len())
    ));
    tty.expect("\r\noriginal path\r\n");
    tty.expect("quote-tab> ");
    tty.finish();
}

// Optional because Git is not required by the regular Cargo suite.

#[test]
#[ignore = "requires Git on the system PATH"]
fn git_switch_completes_a_real_local_branch() {
    let mut tty = Terminal::start("git-tab> ", &[], |home| {
        for args in [
            &["init", "-q", "-b", "main"][..],
            &[
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "commit",
                "-qm",
                "Initial",
                "--allow-empty",
            ],
            &["branch", "topic-release"],
        ] {
            let output = Command::new("git")
                .env_clear()
                .env("PATH", "/usr/bin:/bin")
                .env("HOME", home)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .current_dir(home)
                .args(args)
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
        }
        fs::write(
            home.join(".zledshrc"),
            r#"_git_branches() {
  COMPREPLY=()
  if [ "${COMP_WORDS[1]}" = switch ]; then
    local branches=$(git for-each-ref --format='%(refname:short)' refs/heads)
    COMPREPLY=( $(compgen -W "$branches" -- "${COMP_WORDS[COMP_CWORD]}") )
  fi
}
complete -F _git_branches git
"#,
        )
        .unwrap();
    });
    tty.expect("git-tab> ");
    tty.send("git switch 'topic-r\t\n");
    tty.expect("Switched to branch 'topic-release'");
    tty.expect("git-tab> ");
    assert_eq!(
        fs::read_to_string(tty.home().join(".git/HEAD")).unwrap(),
        "ref: refs/heads/topic-release\n"
    );
    tty.finish();
}
