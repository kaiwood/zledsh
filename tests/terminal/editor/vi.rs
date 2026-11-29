use super::*;

#[test]
fn vi_option_switches_editing_modes_and_resets_to_insert_after_submit() {
    let mut tty = Terminal::start("vi-option> ", &[], |_| {});
    tty.expect("vi-option> ");
    tty.send("set -o vi; set -o > options\n");
    tty.expect("vi-option> ");
    assert!(
        fs::read_to_string(tty.home().join("options"))
            .unwrap()
            .lines()
            .any(|line| line == "vi on")
    );
    tty.send("printf '%s\\n' goodx\x1bx\n");
    tty.expect("\r\ngood\r\n");
    tty.expect("vi-option> ");
    tty.send("printf '%s\\n' fresh\n");
    tty.expect("\r\nfresh\r\n");
    tty.expect("vi-option> ");
    tty.send("set +o vi; set +o > restored\n");
    tty.expect("vi-option> ");
    assert!(
        fs::read_to_string(tty.home().join("restored"))
            .unwrap()
            .lines()
            .any(|line| line == "set +o vi")
    );
    tty.send("printf '%s\\n' bad\x15printf '%s\\n' ordinary\n");
    tty.expect("\r\nordinary\r\n");
    tty.expect("vi-option> ");
    tty.finish();
}

#[test]
fn vi_commands_move_edit_save_and_repeat() {
    let mut tty = Terminal::start("vi> ", &[], |_| {});
    tty.expect("\x1b[?2004hvi> ");
    tty.send("set -o vi\n");
    tty.expect("\x1b[?2004hvi> ");
    let mut failed = Vec::new();
    for (keys, result) in [
        ("abcdef\x1b27|3h2x.\n", "ab"),
        ("abcdef\x1b20|2X2P\n", "abcdedef"),
        ("abc\x1b2h2rZ\n", "ZZc"),
        ("abc\x1b2h2~\n", "ABc"),
        ("abc\x1b2hllh X\n", "ac"),
        ("abc.def\x1b6hwx\n", "abcdef"),
        ("abc.def ghi\x1b10hWrx\n", "abc.def\r\nxhi"),
        ("abc.def\x1b6herXErY\n", "abX.deY"),
        ("abc.def\x1bbrXBrY\n", "Ybc.Xef"),
        ("axbxcxd\x1b6h2fxrY; rZ\n", "axbYcxZ"),
        ("axbxcxd\x1b2FxrY,rZ\n", "axbYcZd"),
        ("axbxcxd\x1b6htxrY; rZ\n", "YxbZcxd"),
        ("axbxcxd\x1bTxrY\n", "axbxcxY"),
        ("abc\x1bhRXY\x1b\n", "aXY"),
        ("abcdef\x1b4hc$XY\x1b\n", "aXY"),
        ("abcdef\x1b4hd$pb3lCXY\x1b\n", "abcXY"),
        ("abcdef\x1b5h3yl$p\n", "abcdefabc"),
        ("abcdef\x1b4hYDp\n", "abcdef"),
        ("abcdef\x1b4hY$p\n", "abcdefbcdef"),
        ("abcdef\x1b5h2dluxU\n", "abcdef"),
        ("abcdef\x1b5h2dl\n", "cdef"),
        ("abc\x1b99999999999999999999999999999xx\n", "ab"),
        ("abc\x1bhcZ\x0cA!\n", "abc!"),
    ] {
        tty.send(&format!("printf '%s\\n' {keys}"));
        let screen = tty.expect("\x1b[?2004hvi> ");
        if !screen.contains(&format!("\r\n{result}\r\n")) {
            failed.push(format!("{keys:?}: expected {result:?}, got {screen:?}"));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
    for (keys, expected) in [
        ("printf '%s\\n' abcd\x1bhix\n", "abxcd"),
        ("printf '%s\\n' abcd\x1bhax\n", "abcxd"),
        (
            "printf '%s\\n' ignored\x1bSprintf '%s\\n' replaced\n",
            "replaced",
        ),
        ("  printf '%s\\n' result\x1b^rX0r#A\n", ""),
    ] {
        tty.send(keys);
        let output = tty.expect("\x1b[?2004hvi> ");
        if expected.is_empty() {
            assert!(!output.contains("\r\nresult\r\n"), "{output:?}");
            assert!(output.contains("# Xrintf"), "{output:?}");
        } else {
            assert!(
                output.contains(&format!("\r\n{expected}\r\n")),
                "{output:?}"
            );
        }
    }
    tty.send("  printf '%s\\n' result\x1bI#\n");
    let output = tty.expect("\x1b[?2004hvi> ");
    assert!(output.contains("#  printf"), "{output:?}");
    tty.send("printf '%s\\n' abcdef\x1b5h2x\n");
    tty.expect("\r\ncdef\r\n");
    tty.expect("\x1b[?2004hvi> ");
    tty.send("printf '%s\\n' abcdef\x1b5h3..\n");
    tty.expect("\r\n\r\n");
    tty.expect("\x1b[?2004hvi> ");
    tty.finish();
}

#[test]
fn vi_insert_uses_cooked_special_characters_and_literal_next() {
    let mut tty = Terminal::start("vi> ", &[], |_| {});
    tty.expect("\x1b[?2004hvi> ");
    tty.send("before=$(stty -g); trap 'stty \"$before\"' EXIT; set -o vi; stty erase '^]' intr '^F' kill '^G' eof '^T'\n");
    tty.expect("\x1b[?2004hvi> ");
    tty.send("printf '%s\\n' bad\x07printf '%s\\n' worse\x17goodx\x1d\n");
    tty.expect("\r\ngood\r\n");
    tty.expect("\x1b[?2004hvi> ");
    tty.send("echo never-record\x06");
    tty.expect("^C\r\n");
    tty.expect("\x1b[?2004hvi> ");
    tty.send("echo never-record-either\x1b\x06");
    tty.expect("^C\r\n");
    tty.expect("\x1b[?2004hvi> ");
    tty.send("printf '%s' 'x\x16\x06y' > literal; fc -ln > log\n");
    tty.expect("\x1b[?2004hvi> ");
    assert_eq!(fs::read(tty.home().join("literal")).unwrap(), b"x\x06y");
    let log = fs::read_to_string(tty.home().join("log")).unwrap();
    assert!(!log.contains("never-record"));
    assert_eq!(log.matches("good").count(), 1);
    tty.send("printf '%s\\n' retained\x14\n");
    tty.expect("\r\nretained\r\n");
    tty.expect("\x1b[?2004hvi> ");
    tty.send("\x14");
    tty.wait_success();
}

#[test]
fn vi_history_navigation_search_and_external_edit() {
    use std::os::unix::fs::PermissionsExt;

    let mut tty = Terminal::start(
        "vi> ",
        &[("HISTFILE", "history.jsonl"), ("PATH", ".:/usr/bin:/bin")],
        |home| {
            let log = home.join("history.jsonl");
            fs::write(&log, "[1,\"printf '%s\\\\n' needle-one\"]\n[2,\"printf '%s\\\\n' other-two\"]\n[3,\"printf '%s\\\\n' needle-three\"]\n").unwrap();
            fs::set_permissions(log, fs::Permissions::from_mode(0o600)).unwrap();
            executable(
                &home.join("vi"),
                "#!/bin/sh\ncp \"$1\" editor-input; printf '%s\\n' 'vi_changed=yes' 'echo edited' > \"$1\"\n",
            );
        },
    );
    tty.expect("\x1b[?2004hvi> ");
    tty.send("set -o vi\n");
    tty.expect("\x1b[?2004hvi> ");
    for (keys, output) in [
        ("printf '%s\\n' draft\x1b2-kj2+\n", "draft"),
        ("\x1bG\n", "needle-one"),
        ("\x1b2GxU\n", "other-two"),
        ("\x1b3G?other-tw[o]\n\n", "other-two"),
        ("\x1b/^printf*needle-three\nNn\n", "needle-three"),
        ("printf '%s\\n' intact\x1b?no-match\n\n", "intact"),
        ("printf '%s\\n'\x1b_\n", "intact"),
    ] {
        tty.send(keys);
        tty.expect(&format!("\r\n{output}\r\n"));
        tty.expect("\x1b[?2004hvi> ");
    }
    tty.send("\x1b2v");
    tty.expect("\x1b[?2004ledited\r\n");
    tty.expect("\x1b[?2004hvi> ");
    tty.send("echo \"$vi_changed\"; fc -ln -2 -1 > vi-history\n");
    tty.expect("\r\nyes\r\n");
    tty.expect("\x1b[?2004hvi> ");
    assert_eq!(
        fs::read_to_string(tty.home().join("vi-history")).unwrap(),
        "\tvi_changed=yes\n\techo edited\n"
    );
    assert_eq!(
        fs::read_to_string(tty.home().join("editor-input")).unwrap(),
        "printf '%s\\n' other-two"
    );
    tty.finish();
}

#[test]
fn vi_pathname_expansion_aliases_and_comment_submission() {
    let mut tty = Terminal::start("vi> ", &[], |home| {
        fs::write(home.join("file one"), "").unwrap();
        fs::write(home.join("file-two"), "").unwrap();
        fs::create_dir(home.join("filedir")).unwrap();
    });
    tty.expect("\x1b[?2004hvi> ");
    tty.send("alias _a=x; set -o vi\n");
    tty.expect("\x1b[?2004hvi> ");
    tty.send("printf '%s\\n' 'file o'\x1b\\\n");
    tty.expect("\r\nfile one\r\n");
    tty.expect("\x1b[?2004hvi> ");
    tty.send("printf '%s\\n' file*\x1b=*\n");
    let screen = tty.expect("\x1b[?2004hvi> ");
    assert!(
        screen.contains("\r\nfile one\r\nfile-two\r\nfiledir/\r\n"),
        "{screen:?}"
    );
    tty.send("printf '%s\\n' goodx\x1b@a\n");
    tty.expect("\r\ngood\r\n");
    tty.expect("\x1b[?2004hvi> ");
    tty.send("touch unexpected\x1b#");
    tty.expect("\x1b[?2004hvi> ");
    tty.send("fc -ln -1 > comment\n");
    tty.expect("\x1b[?2004hvi> ");
    assert!(!tty.home().join("unexpected").exists());
    assert_eq!(
        fs::read_to_string(tty.home().join("comment")).unwrap(),
        "\t#touch unexpected\n"
    );
    tty.send("\x1b[200~touch first\ntouch second\x1b[201~\x1b#");
    tty.expect("\x1b[?2004hvi> ");
    assert!(!tty.home().join("first").exists());
    assert!(!tty.home().join("second").exists());
    tty.finish();
}

#[test]
fn vi_option_on_dumb_term_keeps_canonical_input() {
    let mut tty = Terminal::start("vi-dumb> ", &[("TERM", "dumb")], |_| {});
    tty.expect("vi-dumb> ");
    tty.send("set -o vi\n");
    tty.expect("vi-dumb> ");
    tty.send("printf '%s\\n' canonical\n");
    tty.expect("\r\ncanonical\r\n");
    tty.expect("vi-dumb> ");
    tty.finish();
}

#[test]
fn vi_equals_expands_a_parameter_without_editing_the_draft() {
    let mut tty = Terminal::start("vi-expand> ", &[], |home| {
        fs::write(home.join("target-one"), "").unwrap();
        fs::create_dir(home.join("target-dir")).unwrap();
    });
    tty.expect("vi-expand> ");
    tty.send("prefix=target; set -f -o vi\n");
    tty.expect("\x1b[?2004hvi-expand> ");
    tty.send("printf 'word:%s\\n' \"$prefix\"\x1b=\n");
    let output = tty.expect("\r\nword:target\r\n").replace("\r\r\n", "\r\n");
    assert!(
        output.contains("\r\ntarget-dir/\r\ntarget-one\r\n"),
        "{output:?}"
    );
    tty.expect("vi-expand> ");
    tty.finish();
}
