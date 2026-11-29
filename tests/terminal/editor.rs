use crate::pty::{Terminal, executable, until};
use std::{fs, os::unix::fs::PermissionsExt, process::Command};

#[path = "editor/completion.rs"]
mod completion;

#[path = "editor/history.rs"]
mod history;

#[path = "editor/vi.rs"]
mod vi;

#[test]
fn startup_prompt_and_cancelled_conditional() {
    let mut tty = Terminal::start(
        "unused> ",
        &[
            ("ENV", "$HOME/startup file"),
            ("PS1", "$MARK! !!> "),
            ("PS2", "more> "),
        ],
        |home| {
            fs::create_dir(home.join(".kward")).unwrap();
            fs::write(home.join(".kward/zledshrc"), "RC=primary\n").unwrap();
            fs::write(
                home.join(".zledshrc"),
                "if true; then RC=\"$RC:personal\"; fi\nENV=ignored\nPROMPT='%~ [%?] %%> '\n",
            )
            .unwrap();
            fs::write(
                home.join("startup file"),
                "printf 'startup:%s\\n' \"$RC\"\nMARK=env\n",
            )
            .unwrap();
            fs::write(home.join("ignored"), "exit 42\n").unwrap();
        },
    );
    assert!(
        tty.expect("~ [0] %> ")
            .contains("startup:primary:personal\r\n")
    );
    tty.send("cd moved; /usr/bin/false\n");
    tty.expect("~/moved [1] %> ");
    tty.send("unset PROMPT\n");
    tty.expect("env3 !> ");
    tty.send("if true; then printf not-yet > skipped\n");
    tty.expect("more> ");
    assert!(!tty.home().join("moved/skipped").exists());
    tty.send("\x03");
    tty.expect("env3 !> ");
    assert!(!tty.home().join("moved/skipped").exists());
    tty.finish();
}

#[test]
fn prompt_substitution_is_opt_in_and_runs_functions_without_changing_status() {
    let mut tty = Terminal::start("‹$(git_branch)› [%?]> ", &[], |home| {
        fs::write(
            home.join(".zledshrc"),
            r#"branch=main
git_branch() { printf '%s\n' "$branch"; branch=worker; return 7; }
"#,
        )
        .unwrap();
    });
    tty.expect("‹$(git_branch)› [0]> ");
    tty.send("set -o promptsubst\n");
    tty.expect("‹main› [0]> ");
    tty.send("branch=topic; false\n");
    tty.expect("‹topic› [1]> ");
    tty.send("printf 'status:%s branch:%s\\n' \"$?\" \"$branch\"\n");
    tty.expect("\r\nstatus:1 branch:topic\r\n");
    tty.expect("‹topic› [0]> ");
    tty.send("set +o promptsubst\n");
    tty.expect("‹$(git_branch)› [0]> ");
    tty.finish();
}

#[test]
fn command_lookup_guards_startup_path() {
    for mode in [0o644, 0o755] {
        let mut tty = Terminal::start("lookup> ", &[], |home| {
            let bin = home.join("rbenv");
            fs::write(&bin, "#!/bin/sh\nexit 0\n").unwrap();
            fs::set_permissions(&bin, fs::Permissions::from_mode(mode)).unwrap();
            fs::write(
                home.join(".zledshrc"),
                r#"export PATH="$HOME:/usr/bin:/bin"
if command -v rbenv >/dev/null 2>&1; then
  export PATH="${RBENV_ROOT:-$HOME/.rbenv}/shims:$PATH"
fi
"#,
            )
            .unwrap();
        });
        tty.expect("lookup> ");
        let home = tty.home().display();
        let path = if mode == 0o755 {
            format!("{home}/.rbenv/shims:{home}:/usr/bin:/bin")
        } else {
            format!("{home}:/usr/bin:/bin")
        };
        tty.send("printf '%s\\n' \"$PATH\"\n");
        tty.expect(&format!("\r\n{path}\r\n"));
        tty.expect("lookup> ");
        tty.finish();
    }
}

#[test]
fn cancelled_draft_leaves_the_interpreter_usable() {
    let mut tty = Terminal::start("rust> ", &[], |_| {});
    tty.expect("rust> ");
    tty.send("exit 17\x03");
    tty.expect("^C\r\n");
    tty.expect("rust> ");
    tty.send("printf '%s-%s\\n' still here\n");
    tty.expect("\r\nstill-here\r\n");
    tty.expect("rust> ");
    tty.finish();
}

#[test]
fn heredoc_prompts_for_input_and_can_be_cancelled() {
    let mut tty = Terminal::start("here> ", &[("PS2", "body> ")], |_| {});
    tty.expect("here> ");
    tty.send("printf wrong > marker <<END\n");
    tty.expect("body> ");
    tty.send("not submitted\n");
    tty.expect("body> ");
    tty.send("\x03");
    tty.expect("here> ");
    assert!(!tty.home().join("marker").exists());
    tty.send("cat <<'END'\n");
    tty.expect("body> ");
    tty.send("actual body\n");
    tty.expect("body> ");
    tty.send("END\n");
    tty.expect("\r\nactual body\r\n");
    tty.expect("here> ");
    tty.finish();
}

#[test]
fn bracketed_paste_can_be_edited_and_rejects_nul() {
    let mut tty = Terminal::start("paste> ", &[], |_| {});
    tty.expect("paste> ");
    tty.send("\x1b[200~printf first > one\r\nprintf bad > two\x1b[201~");
    tty.expect("printf first > one\r\nprintf bad > two");
    assert!(!tty.home().join("one").exists());
    assert!(!tty.home().join("two").exists());
    tty.send(&format!("{}{}good\n", "\x1b[D".repeat(6), "\x7f".repeat(3)));
    tty.expect("\x1b[?2004hpaste> ");
    assert_eq!(fs::read(tty.home().join("one")).unwrap(), b"first");
    assert_eq!(fs::read(tty.home().join("two")).unwrap(), b"good");
    tty.send("\x1b[200~printf unsafe > three\n\0\x1b[201~");
    tty.expect("\x07");
    assert!(!tty.home().join("three").exists());
    tty.finish();
}

#[test]
fn deleting_a_pasted_line_ending_and_wrap_clears_the_old_rows() {
    let mut tty = Terminal::start("prompt header\n$ ", &[], |_| {});
    tty.expect("prompt header\r\n$ ");
    // The PTY is 80 columns wide. Including the prompt, this draft wraps
    // once before the pasted trailing newline.
    let prefix = format!("# {}", "x".repeat(76));
    tty.send(&format!("\x1b[200~{prefix}stale\n\x1b[201~"));
    tty.expect(&format!("$ {prefix}stale\r\n"));

    tty.send("\x7f");
    tty.expect(&format!("\x1b[2A\r\x1b[J$ {prefix}stale"));
    tty.send("\x7f\x7f\x7f\x7f");
    tty.expect(&format!("\x1b[1A\r\x1b[J$ {prefix}s"));
    tty.send("\x7f");
    let redraw = tty.expect(&format!("\x1b[1A\r\x1b[J$ {prefix}"));
    assert!(!redraw.contains("prompt header"), "{redraw:?}");
    tty.send("\n");
    tty.expect("prompt header\r\n$ ");
    tty.finish();
}

#[test]
fn ctrl_k_deletes_to_end_of_current_line() {
    let mut tty = Terminal::start("kill-line> ", &[], |_| {});
    tty.expect("kill-line> ");
    let prefix = "printf '%s\\n' gardé";
    tty.send(&format!(
        "\x1b[200~{prefix} unwanted\nprintf 'next\\n'\x1b[201~\x01{}\x0b-edited\n",
        "\x06".repeat(prefix.chars().count())
    ));
    tty.expect("\r\ngardé-edited\r\nnext\r\n");
    tty.expect("kill-line> ");
    tty.finish();
}

#[test]
fn word_motion_and_clear_screen_keep_the_draft_editable() {
    let mut tty = Terminal::start("move> ", &[], |_| {});
    tty.expect("move> ");
    tty.send("printf '<%s>\\n' one café\x1bbpré-\x1bf-fin\x0c");
    tty.expect("\x1b[H\x1b[2J");
    tty.expect("move> printf '<%s>\\n' one pré-café-fin");
    tty.send("\n");
    tty.expect("\r\n<one>\r\n<pré-café-fin>\r\n");
    tty.expect("move> ");
    tty.finish();
}

#[test]
fn yank_restores_cuts_across_prompts_but_private_mode_clears_them() {
    let mut tty = Terminal::start("yank> ", &[], |_| {});
    tty.expect("yank> ");
    tty.send("/bin/echo first café\x17\x17\x19\n");
    tty.expect("\r\nfirst café\r\n");
    tty.expect("yank> ");
    for cut in ["/bin/echo via-u\x15\n", "/bin/echo via-k\x01\x0b\n"] {
        tty.send(cut);
        tty.expect("\x1b[?2004hyank> ");
        tty.send("\x19\n");
        tty.expect(if cut.contains("via-u") {
            "\r\nvia-u\r\n"
        } else {
            "\r\nvia-k\r\n"
        });
        tty.expect("yank> ");
    }
    tty.send("history pause\n");
    tty.expect("[private] yank> ");
    tty.send("/bin/echo private \x19\n");
    tty.expect("\r\nprivate\r\n");
    tty.expect("[private] yank> ");
    tty.send("private-draft\x15history resume\n");
    tty.expect("\x1b[?2004hyank> ");
    tty.send("/bin/echo resumed \x19\n");
    tty.expect("\r\nresumed\r\n");
    tty.expect("yank> ");
    tty.finish();
}

#[test]
fn rbenv_bootstrap_installs_wrapper_and_completes_commands_and_values() {
    let mut tty = Terminal::start("rbenv> ", &[], |home| {
        fs::write(
            home.join("generated-rbenv-startup"),
            include_str!("../fixtures/rbenv-generated-startup.sh"),
        )
        .unwrap();
        fs::write(
            home.join("mock-completions"),
            include_str!("../fixtures/rbenv-completion.sh"),
        )
        .unwrap();
        fs::write(
            home.join(".zledshrc"),
            r#"export PATH="$HOME:/usr/bin:/bin"
if command -v rbenv >/dev/null 2>&1; then
  eval "$(rbenv init - bash)"
fi
"#,
        )
        .unwrap();
        executable(
            &home.join("rbenv"),
            r#"#!/bin/sh
case "$1" in
  init) exec /bin/cat ./generated-rbenv-startup;;
  rehash) exit 0;;
  commands) printf '%s\n' rehash shell version;;
  completions) [ "$#:$2" = "2:shell" ] || exit 1; printf '%s\n' system custom;;
  sh-shell) [ "$2" = system ] || exit 1; printf 'export RBENV_VERSION=system\n';;
  *) printf '%s\n' "$1";;
esac
"#,
        );
    });
    assert!(!tty.expect("rbenv> ").contains("zledsh:"));
    tty.send("rbenv ver\t\n");
    tty.expect("\r\nversion\r\n");
    tty.expect("rbenv> ");
    tty.send("rbenv shell sys\t\n");
    tty.expect("\x1b[?2004hrbenv> ");
    tty.send("printf '%s:%s:%s\\n' \"$RBENV_VERSION\" \"$fixture_loaded\" \"$(rbenv version)\"\n");
    tty.expect("\r\nsystem:yes:version\r\n");
    tty.expect("rbenv> ");
    tty.finish();
}

#[test]
fn reverse_search_cycles_matches_and_preserves_cancelled_draft() {
    let mut tty = Terminal::start("history> ", &[], |_| {});
    tty.expect("history> ");
    for word in ["first-café", "second-café", "unrelated"] {
        tty.send(&format!("/bin/echo {word}\n"));
        tty.expect(&format!("\r\n{word}\r\n"));
        tty.expect("history> ");
    }
    tty.send("/bin/echo draft\x12café");
    tty.expect("(reverse-i-search)`café': /bin/echo second-café");
    tty.send("\x07\n");
    tty.expect("\r\ndraft\r\n");
    tty.expect("history> ");
    tty.send("\x12café\x12");
    tty.expect("(reverse-i-search)`café': /bin/echo first-café");
    tty.send("\n");
    tty.expect("\r\nfirst-café\r\n");
    tty.expect("history> ");
    tty.send("history pause\n");
    tty.expect("[private] history> ");
    tty.send("\x12/bin/echo private\n");
    assert!(!tty.expect("\r\nprivate\r\n").contains("reverse-i-search"));
    tty.expect("[private] history> ");
    tty.finish();
}

#[test]
fn reverse_search_clears_wrapped_matches_when_updating_and_cancelling() {
    let mut tty = Terminal::start("header\nsearch> ", &[], |_| {});
    tty.expect("header\r\nsearch> ");
    let word = format!("wrapped-{}", "x".repeat(90));
    for value in ["wrapped-short", &word] {
        tty.send(&format!("/bin/echo {value}\n"));
        tty.expect(&format!("\r\n{value}\r\n"));
        tty.expect("search> ");
    }
    tty.send("/bin/echo draft\x12wrapped");
    tty.expect(&format!("(reverse-i-search)`wrapped': /bin/echo {word}"));
    tty.send("\x12");
    let update = tty.expect("(reverse-i-search)`wrapped': /bin/echo wrapped-short");
    assert!(update.contains("\x1b[1A\r\x1b[J"), "{update:?}");
    tty.send("\x7f");
    tty.expect(&format!("(reverse-i-search)`wrappe': /bin/echo {word}"));
    tty.send("\x07");
    let restored = tty.expect("search> /bin/echo draft");
    assert!(restored.contains("\x1b[1A\r\x1b[J"), "{restored:?}");
    assert!(!restored.contains("header"), "{restored:?}");
    tty.send("\n");
    tty.expect("\r\ndraft\r\n");
    tty.expect("search> ");
    tty.finish();
}

#[test]
fn meta_word_cuts_and_yank_pop_are_local_to_public_edits() {
    let mut tty = Terminal::start("cuts> ", &[], |_| {});
    tty.expect("cuts> ");
    tty.send("/bin/echo kept old\x1b\x7f\n");
    tty.expect("\r\nkept\r\n");
    tty.expect("cuts> ");
    tty.send("/bin/echo kept new\x1bb\x1bd\n");
    tty.expect("\r\nkept\r\n");
    tty.expect("cuts> ");
    tty.send("/bin/echo \x19\x1by\x1by\x1by\n");
    tty.expect("\r\nold\r\n");
    tty.expect("cuts> ");
    tty.send("history pause\n");
    tty.expect("[private] cuts> ");
    tty.send("/bin/echo private secret\x1b\x7f\x19\x1by\n");
    tty.expect("\r\nprivate\r\n");
    tty.expect("[private] cuts> ");
    tty.send("history resume\n");
    tty.expect("\x1b[?2004hcuts> ");
    tty.send("/bin/echo empty \x19\x1by\n");
    tty.expect("\r\nempty\r\n");
    tty.expect("cuts> ");
    tty.finish();
}

#[test]
fn undo_restores_multiline_edits_and_resets_on_submit() {
    let mut tty = Terminal::start("undo> ", &[], |_| {});
    tty.expect("undo> ");
    tty.send("/bin/echo é\x1b[200~ bad\n/bin/echo wrong\x1b[201~\x1fX\x1f\n");
    tty.expect("\r\né\r\n");
    tty.expect("undo> ");
    tty.send("\x1f/bin/echo next\n");
    tty.expect("\r\nnext\r\n");
    tty.expect("undo> ");
    tty.finish();
}

#[test]
fn external_editor_returns_a_draft_and_keeps_original_on_interrupt() {
    let mut tty = Terminal::start("external-edit> ", &[("EDITOR", "./edit-draft")], |home| {
        executable(
            &home.join("edit-draft"),
            r#"#!/bin/sh
case "$(/bin/cat "$1")" in
  *cancel*) printf 'editor ready\n'; exec /bin/sleep 30;;
esac
printf 'printf saved > edited\n' > "$1"
"#,
        );
    });
    tty.expect("external-edit> ");
    tty.send("printf original\x18\x05");
    tty.expect("external-edit> printf saved > edited");
    assert!(!tty.home().join("edited").exists());
    tty.send("\n");
    tty.expect("\x1b[?2004hexternal-edit> ");
    assert_eq!(fs::read(tty.home().join("edited")).unwrap(), b"saved");
    tty.send("/bin/echo cancel\x18\x05");
    tty.expect("editor ready\r\n");
    tty.send("\x03");
    tty.expect("external-edit> /bin/echo cancel");
    tty.send("\n");
    tty.expect("\r\ncancel\r\n");
    tty.expect("external-edit> ");
    tty.send("history pause\n");
    tty.expect("[private] external-edit> ");
    tty.send("/bin/echo private\x18\x05\n");
    tty.expect("\r\nprivate\r\n");
    tty.expect("[private] external-edit> ");
    tty.finish();
}

#[test]
fn read_prompts_for_an_escaped_terminal_newline() {
    let mut tty = Terminal::start("read> ", &[("PS2", "continue> ")], |_| {});
    tty.expect("read> ");
    tty.send("read value; printf '<%s>\\n' \"$value\"\n");
    tty.send("first\\\n");
    tty.expect("continue> ");
    tty.send("second\n");
    tty.expect("\r\n<firstsecond>\r\n");
    tty.expect("read> ");
    tty.finish();
}

#[test]
fn exit_trap_runs_when_leaving_an_interactive_shell() {
    let mut tty = Terminal::start("trap> ", &[], |_| {});
    tty.expect("trap> ");
    tty.send("trap 'printf \"%s\\n\" \"$value\" > on-exit' EXIT\n");
    tty.expect("trap> ");
    tty.send("value=interactive\n");
    tty.expect("trap> ");
    let home = tty.finish();
    assert_eq!(
        fs::read(home.path().join("on-exit")).unwrap(),
        b"interactive\n"
    );
}

#[test]
fn prompt_function_prints_branch_above_command_line() {
    let mut tty = Terminal::start("unused> ", &[("NO_COLOR", "1")], |home| {
        executable(&home.join("git"), "#!/bin/sh\nprintf 'topic\\n'\n");
        fs::write(
            home.join(".zledshrc"),
            r#"
export PATH="$HOME:$PATH"
set -o promptsubst
git_branch() {
    local branch
    branch=$(git branch --show-current 2>/dev/null) || return 0
    [[ -n $branch ]] && print -n "‹${branch}› "
}
export PROMPT='%F{10}%n@%m %F{12}%~ %F{11}$(git_branch)%f
$ '
"#,
        )
        .unwrap();
    });
    let output = tty.expect("‹topic› \r\n$ ");
    assert!(!output.contains("zledsh:"), "{output:?}");
    tty.finish();
}

#[test]
fn ignoreeof_prevents_control_d_from_leaving_the_shell() {
    for term in ["xterm", "dumb"] {
        let mut tty = Terminal::start("eof> ", &[("TERM", term)], |_| {});
        tty.expect("eof> ");
        tty.send("set -o ignoreeof\n");
        tty.expect("eof> ");
        tty.send("\x04");
        tty.expect("use exit to leave the shell");
        tty.expect("eof> ");
        tty.send("printf '%s\\n' alive; set +o ignoreeof\n");
        tty.expect("\r\nalive\r\n");
        tty.expect("eof> ");
        tty.send("\x04");
        tty.expect("tty restored\r\n");
    }
}

#[test]
fn plainprompt_leaves_question_globs_and_history_function_to_shell() {
    let mut tty = Terminal::start("plain> ", &[], |home| {
        executable(&home.join("x"), "#!/bin/sh\nprintf 'glob:%s\\n' \"$1\"\n");
    });
    tty.expect("plain> ");
    tty.send("set -o plainprompt; PATH=.:$PATH; history() { printf 'function:%s\\n' \"$1\"; }\n");
    tty.expect("plain> ");
    tty.send("? candidate\n");
    tty.expect("\r\nglob:candidate\r\n");
    tty.expect("plain> ");
    tty.send("history status\n");
    tty.expect("\r\nfunction:status\r\n");
    tty.expect("plain> ");
    tty.send("set +o plainprompt\n");
    tty.expect("plain> ");
    tty.send("history status\n");
    tty.expect("Shell history is recording.");
    tty.expect("plain> ");
    tty.finish();
}
