use super::*;

#[test]
fn private_commands_are_not_persisted_or_recalled() {
    let mut tty = Terminal::start("hist> ", &[("HISTFILE", "history.jsonl")], |_| {});
    tty.expect("hist> ");
    tty.send("printf 'public-output\\n'\n");
    tty.expect("\r\npublic-output\r\n");
    tty.expect("hist> ");
    tty.send("history pause\n");
    tty.expect("[private] hist> ");
    tty.send("printf 'private-output\\n'\n");
    tty.expect("\r\nprivate-output\r\n");
    tty.expect("[private] hist> ");
    tty.send("history resume\n");
    tty.expect("\x1b[?2004hhist> ");
    tty.send("\x1b[A\n");
    tty.expect("\r\npublic-output\r\n");
    tty.expect("hist> ");
    let home = tty.finish();
    let path = home.path().join("history.jsonl");
    let contents = fs::read_to_string(&path).unwrap();
    let commands: Vec<String> = contents
        .lines()
        .map(|line| {
            let row: serde_json::Value = serde_json::from_str(line).unwrap();
            row.as_array()
                .unwrap()
                .last()
                .unwrap()
                .as_str()
                .unwrap()
                .to_owned()
        })
        .collect();
    assert_eq!(
        commands,
        [
            "printf 'public-output\\n'",
            "printf 'public-output\\n'",
            "exit 0"
        ]
    );
    assert_eq!(
        fs::metadata(path).unwrap().permissions().mode() & 0o777,
        0o600
    );
}

#[test]
fn history_arrows_search_prefix_and_restore_original_draft() {
    let mut tty = Terminal::start("prefix> ", &[], |_| {});
    tty.expect("prefix> ");
    for word in ["match-first", "match-second", "unrelated"] {
        tty.send(&format!("/bin/echo {word}\n"));
        tty.expect(&format!("\r\n{word}\r\n"));
        tty.expect("prefix> ");
    }
    tty.send("/bin/echo match\x1b[A");
    tty.expect("prefix> /bin/echo match-second");
    tty.send("\x1b[A");
    tty.expect("prefix> /bin/echo match-first");
    tty.send("\x1b[B\x1b[B\n");
    tty.expect("\r\nmatch\r\n");
    tty.expect("prefix> ");
    tty.finish();
}

#[test]
fn delete_and_control_history_navigation_preserve_the_draft() {
    let mut tty = Terminal::start("keys> ", &[], |_| {});
    tty.expect("keys> ");
    for word in ["one", "two"] {
        tty.send(&format!("/bin/echo {word}\n"));
        tty.expect(&format!("\r\n{word}\r\n"));
        tty.expect("keys> ");
    }
    tty.send("/bin/echo éXy\x1b[D\x1b[D\x1b[D\x10");
    tty.expect("keys> /bin/echo two");
    tty.send("\x10");
    tty.expect("keys> /bin/echo one");
    tty.send("\x0e\x0e\x1b[3~\x1b[3~\n");
    tty.expect("\r\ny\r\n");
    tty.expect("keys> ");
    tty.send("history pause\n");
    tty.expect("[private] keys> ");
    tty.send("/bin/echo private\x10\x0e\n");
    tty.expect("\r\nprivate\r\n");
    tty.expect("[private] keys> ");
    tty.finish();
}

#[test]
fn forward_history_search_cycles_switches_direction_and_restores_draft() {
    let mut tty = Terminal::start("forward> ", &[], |_| {});
    tty.expect("forward> ");
    for word in ["first-match", "second-match"] {
        tty.send(&format!("/bin/echo {word}\n"));
        tty.expect(&format!("\r\n{word}\r\n"));
        tty.expect("forward> ");
    }
    tty.send("/bin/echo draft\x13match");
    tty.expect("(forward-i-search)`match': /bin/echo first-match");
    tty.send("\x13");
    tty.expect("(forward-i-search)`match': /bin/echo second-match");
    tty.send("\x12");
    tty.expect("(reverse-i-search)`match': /bin/echo first-match");
    tty.send("\x07\n");
    tty.expect("\r\ndraft\r\n");
    tty.expect("forward> ");
    tty.send("\x13match\x13\n");
    tty.expect("\r\nsecond-match\r\n");
    tty.expect("forward> ");
    tty.finish();
}

#[test]
fn last_argument_recall_keeps_quoting_and_excludes_private_commands() {
    let mut tty = Terminal::start("arg> ", &[], |_| {});
    tty.expect("arg> ");
    tty.send("printf '%s' 'two words' > public\n");
    tty.expect("\x1b[?2004harg> ");
    tty.send("history pause\n");
    tty.expect("[private] arg> ");
    tty.send("/bin/echo classified\n");
    tty.expect("\r\nclassified\r\n");
    tty.expect("[private] arg> ");
    tty.send("/bin/echo absent\x1b.\n");
    tty.expect("\r\nabsent\r\n");
    tty.expect("[private] arg> ");
    tty.send("history resume\n");
    tty.expect("\x1b[?2004harg> ");
    tty.send("printf '<%s>\\n' \x1b.");
    tty.expect("arg> printf '<%s>\\n' 'two words'");
    tty.send("\n");
    tty.expect("\r\n<two words>\r\n");
    tty.expect("arg> ");
    tty.finish();
}

#[test]
fn history_status_does_not_record_controls_and_respects_the_limit() {
    let mut tty = Terminal::start(
        "limited> ",
        &[("HISTSIZE", "3"), ("HISTFILE", "history.jsonl")],
        |_| {},
    );
    tty.expect("limited> ");
    tty.send("history status\n");
    tty.expect("\r\nShell history is recording.\r\n");
    tty.expect("limited> ");
    for word in ["first", "second", "third"] {
        tty.send(&format!("/bin/echo {word}\n"));
        tty.expect(&format!("\r\n{word}\r\n"));
        tty.expect("limited> ");
    }
    tty.send("history pause\n");
    tty.expect("[private] limited> ");
    tty.send("history status\n");
    tty.expect("\r\nShell history is paused.\r\n");
    tty.expect("[private] limited> ");
    tty.send("history resume\n");
    tty.expect("\x1b[?2004hlimited> ");
    let home = tty.finish();
    let contents = fs::read_to_string(home.path().join("history.jsonl")).unwrap();
    let commands: Vec<_> = contents
        .lines()
        .map(|line| serde_json::from_str::<(usize, String)>(line).unwrap().1)
        .collect();
    assert_eq!(commands, ["/bin/echo second", "/bin/echo third", "exit 0"]);
}

#[test]
fn nolog_does_not_suppress_function_definitions_in_history() {
    let mut tty = Terminal::start("nolog> ", &[], |_| {});
    tty.expect("nolog> ");
    for source in [
        "set -o nolog",
        "enabled() { :; }",
        "set +o nolog",
        "disabled() { :; }",
        "fc -ln 2 4 > listed",
    ] {
        tty.send(&format!("{source}\n"));
        tty.expect("\x1b[?2004hnolog> ");
    }
    assert_eq!(
        fs::read_to_string(tty.home().join("listed")).unwrap(),
        "\tenabled() { :; }\n\tset +o nolog\n\tdisabled() { :; }\n"
    );
    tty.finish();
}

#[test]
fn fc_lists_numbered_history_and_respects_private_mode() {
    let mut tty = Terminal::start("fc> ", &[], |_| {});
    tty.expect("fc> ");
    for source in ["printf 'first\\n'", "printf 'second\\n'"] {
        tty.send(&format!("{source}\n"));
        tty.expect("\x1b[?2004hfc> ");
    }
    tty.send("fc -l 1 2\n");
    tty.expect("\r\n1\tprintf 'first\\n'\r\n2\tprintf 'second\\n'\r\n");
    tty.expect("\x1b[?2004hfc> ");
    tty.send("fc -ln -2 1\n");
    tty.expect("\r\n\tprintf 'second\\n'\r\n\tprintf 'first\\n'\r\n");
    tty.expect("\x1b[?2004hfc> ");
    tty.send("fc -l 'printf' 2 > listed\n");
    tty.expect("\x1b[?2004hfc> ");
    assert_eq!(
        fs::read_to_string(tty.home().join("listed")).unwrap(),
        "2\tprintf 'second\\n'\n"
    );
    tty.send("history pause\n");
    tty.expect("[private] fc> ");
    tty.send("fc -l\n");
    tty.expect("zledsh: fc: history is paused");
    tty.expect("[private] fc> ");
    tty.finish();
}

#[test]
fn fc_selects_editors_and_replays_without_recording_the_invocation() {
    let mut tty = Terminal::start("edit-fc> ", &[("HISTFILE", "history.jsonl")], |home| {
        for (name, result) in [
            ("ed", "default"),
            ("chosen", "configured"),
            ("override", "explicit"),
        ] {
            executable(
                &home.join(name),
                &format!("printf '%s\\n' 'printf %s {result}' > \"$1\"\n"),
            );
        }
        executable(
            &home.join("fail-editor"),
            "printf 'printf wrong' > \"$1\"; exit 7\n",
        );
        fs::write(home.join(".zledshrc"), "PATH=$HOME:$PATH\n").unwrap();
    });
    tty.expect("edit-fc> ");
    for (source, expected) in [
        ("printf seed", "seed"),
        ("unset FCEDIT; fc -1 > replay; /bin/cat replay", "default"),
        ("FCEDIT=; fc -1 > replay; /bin/cat replay", "default"),
        (
            "editor_name=chosen; FCEDIT='$editor_name'; fc -1 > replay; /bin/cat replay",
            "configured",
        ),
        ("fc -eoverride -1 > replay; /bin/cat replay", "explicit"),
        (
            "fc -e fail-editor -1; printf 'status:%s' \"$?\"",
            "status:7",
        ),
    ] {
        tty.send(&format!("{source}\n"));
        tty.expect(&format!("\r\n{expected}"));
        tty.expect("edit-fc> ");
    }
    let log = fs::read_to_string(tty.home().join("history.jsonl")).unwrap();
    let entries: Vec<(usize, String)> = log
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(
        entries
            .into_iter()
            .map(|(_, command)| command)
            .collect::<Vec<_>>(),
        [
            "printf seed",
            "printf %s default",
            "printf %s default",
            "printf %s configured",
            "printf %s explicit"
        ]
    );
    tty.finish();
}

#[test]
fn history_is_shared_without_reusing_numbers_and_keeps_its_initialized_path() {
    use std::os::unix::fs::PermissionsExt;
    let shared = tempfile::tempdir().unwrap();
    let path = shared.path().join("shared.jsonl");
    let setting = [("HISTFILE", path.to_str().unwrap())];
    let mut first = Terminal::start("first-history> ", &setting, |_| {});
    let mut second = Terminal::start("second-history> ", &setting, |_| {});
    first.expect("first-history> ");
    second.expect("second-history> ");
    first.send("HISTFILE=other; printf first\n");
    second.send("printf second\n");
    first.expect("first-history> ");
    second.expect("second-history> ");
    let text = fs::read_to_string(&path).unwrap();
    let entries: Vec<(usize, String)> = text
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(entries.len(), 2, "{entries:?}");
    assert_eq!([entries[0].0, entries[1].0], [1, 2]);
    assert!(entries.iter().any(|(_, source)| source == "printf second"));
    assert!(
        entries
            .iter()
            .any(|(_, source)| source == "HISTFILE=other; printf first")
    );
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert!(!first.home().join("other").exists());
    first.finish();
    second.finish();
}

#[test]
fn unsafe_history_file_falls_back_to_memory_without_reading_or_overwriting_it() {
    use std::os::unix::fs::PermissionsExt;
    let mut tty = Terminal::start("unsafe-history> ", &[("HISTFILE", "unsafe")], |home| {
        fs::write(home.join("unsafe"), "[21,\"private-seed\"]\n").unwrap();
        fs::set_permissions(home.join("unsafe"), fs::Permissions::from_mode(0o644)).unwrap();
    });
    tty.expect("unsafe-history> ");
    tty.send("printf public\n");
    tty.expect("unsafe-history> ");
    tty.send("fc -l > listing\n");
    tty.expect("unsafe-history> ");
    assert_eq!(
        fs::read_to_string(tty.home().join("listing")).unwrap(),
        "1\tprintf public\n"
    );
    assert_eq!(
        fs::read_to_string(tty.home().join("unsafe")).unwrap(),
        "[21,\"private-seed\"]\n"
    );
    tty.finish();
}

#[test]
fn ps1_history_number_tracks_shared_file_at_the_next_primary_prompt() {
    let shared = tempfile::tempdir().unwrap();
    let path = shared.path().join("history.jsonl");
    let settings = [("HISTFILE", path.to_str().unwrap())];
    let mut reader = Terminal::start("unused> ", &settings, |home| {
        fs::write(
            home.join(".zledshrc"),
            "unset PROMPT; marker='!!'; PS1='hist:$marker:!:!!>'\n",
        )
        .unwrap();
    });
    let mut writer = Terminal::start("writer> ", &settings, |_| {});
    reader.expect("hist:!:1:!>");
    writer.expect("writer> ");
    writer.send(":\n");
    writer.expect("writer> ");
    reader.send("\n");
    reader.expect("hist:!:2:!>");
    reader.finish();
    writer.finish();
}

#[test]
fn fc_lists_and_edits_default_and_explicit_ranges_in_order() {
    use std::os::unix::fs::PermissionsExt;

    let commands: Vec<_> = (1..=18).map(|n| format!("printf '%s' entry-{n}")).collect();
    let mut tty = Terminal::start("fc-range> ", &[("HISTFILE", "history.jsonl")], |home| {
        let text = commands
            .iter()
            .enumerate()
            .map(|(index, source)| serde_json::to_string(&(index + 1, source)).unwrap() + "\n")
            .collect::<String>();
        let path = home.join("history.jsonl");
        fs::write(&path, text).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
        executable(
            &home.join("inspect"),
            "/bin/cp \"$1\" \"$RESULT\"; : > \"$1\"\n",
        );
    });
    tty.expect("fc-range> ");
    for source in [
        "fc -l > recent",
        "fc -lnr +1 3 > reversed",
        "fc -l 3 1 > descending",
        "fc -l 3 1 > range-check",
        "RESULT=default-edit fc -e ./inspect",
        "RESULT=reverse-edit fc -re./inspect 1 3",
        "RESULT=bounded-edit fc -e ./inspect -- -999 3",
    ] {
        tty.send(&format!("{source}\n"));
        tty.expect("fc-range> ");
    }
    let read = |name| fs::read_to_string(tty.home().join(name)).unwrap();
    let recent: String = commands
        .iter()
        .enumerate()
        .skip(2)
        .map(|(i, command)| format!("{}\t{command}\n", i + 1))
        .collect();
    assert_eq!(read("recent"), recent);
    assert_eq!(
        read("reversed"),
        commands[..3]
            .iter()
            .rev()
            .map(|s| format!("\t{s}\n"))
            .collect::<String>()
    );
    assert_eq!(
        read("descending"),
        (0..3)
            .rev()
            .map(|i| format!("{}\t{}\n", i + 1, commands[i]))
            .collect::<String>()
    );
    assert_eq!(read("default-edit"), "fc -l 3 1 > range-check\n");
    assert_eq!(
        read("reverse-edit"),
        commands[..3]
            .iter()
            .rev()
            .map(|s| format!("{s}\n"))
            .collect::<String>()
    );
    assert_eq!(read("bounded-edit"), commands[..3].join("\n") + "\n");
    tty.finish();
}

#[test]
fn fc_replays_in_the_live_shell_with_assignments_and_all_redirections() {
    let mut tty = Terminal::start("fc-replay> ", &[("HISTFILE", "history.jsonl")], |home| {
        fs::write(home.join("input"), "editor-line\nreplay-line\n").unwrap();
        executable(
            &home.join("edit"),
            r#"
read -r line
printf '%s:%s\n' "$PREFIX" "$line"
cat > "$1" <<'COMMANDS'
read -r replayed
printf '%s:%s\n' "$PREFIX" "$replayed"
printf 'replay stderr\n' >&2
false
COMMANDS
"#,
        );
    });
    tty.expect("fc-replay> ");
    tty.send("printf '%s %s\\n' old old\n");
    tty.expect("\r\nold old\r\n");
    tty.expect("fc-replay> ");
    tty.send("fc -s old=new +1 > substituted; fc -s 999 > unmatched 2> selector-error; printf 'selector:%s\\n' \"$?\"\n");
    tty.expect("\r\nselector:1\r\n");
    tty.expect("fc-replay> ");
    tty.send("PREFIX=temporary fc -e ./edit 'printf' < input > output 2> errors; printf 'status:%s:%s:%s\\n' \"$?\" \"$replayed\" \"${PREFIX-unset}\"\n");
    tty.expect("\r\nstatus:1:replay-line:unset\r\n");
    tty.expect("fc-replay> ");
    let read = |name| fs::read_to_string(tty.home().join(name)).unwrap();
    assert_eq!(read("substituted"), "new old\n");
    assert_eq!(read("unmatched"), "");
    assert_eq!(
        read("selector-error"),
        "zledsh: fc: no matching history entry\n"
    );
    assert_eq!(
        read("output"),
        "temporary:editor-line\ntemporary:replay-line\n"
    );
    assert_eq!(read("errors"), "replay stderr\n");
    let log = read("history.jsonl");
    let entries: Vec<(usize, String)> = log
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(
        entries
            .into_iter()
            .map(|(_, command)| command)
            .collect::<Vec<_>>(),
        [
            "printf '%s %s\\n' old old",
            "printf '%s %s\\n' new old",
            "read -r replayed",
            "printf '%s:%s\\n' \"$PREFIX\" \"$replayed\"",
            "printf 'replay stderr\\n' >&2",
            "false",
        ]
    );
    tty.finish();
}

#[test]
fn fc_preserves_native_operands_and_reloads_native_history() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let mut editor = false;
    let mut tty = Terminal::start(
        "native-fc> ",
        &[("LC_ALL", "C"), ("HISTFILE", "native-history")],
        |home| {
            let path = home.join(OsStr::from_bytes(b"edit-\xfe"));
            match fs::write(
                &path,
                b"printf \"printf '%%s' '\\377' > edited\\n\" > \"$1\"\n",
            ) {
                Ok(()) => {
                    use std::os::unix::fs::PermissionsExt;
                    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
                    editor = true;
                }
                Err(error) if error.raw_os_error() == Some(libc::EILSEQ) => {
                    eprintln!("unverified: filesystem rejected the non-UTF-8 editor path: {error}");
                }
                Err(error) => panic!("editor fixture: {error}"),
            }
        },
    );
    tty.expect("native-fc> ");
    tty.send_bytes(b"printf '%s' '\xff\xff' > original\n");
    tty.expect("native-fc> ");
    tty.send_bytes(b"fc -ln \"printf '%s' '\xff\" > listing\n");
    tty.expect("native-fc> ");
    assert_eq!(fs::read(tty.home().join("original")).unwrap(), b"\xff\xff");
    assert_eq!(
        fs::read(tty.home().join("listing")).unwrap(),
        b"\tprintf '%s' '\xff\xff' > original\n"
    );
    tty.send_bytes(b"fc -s '\xff=\xfe' 1\n");
    tty.expect("native-fc> ");
    assert_eq!(fs::read(tty.home().join("original")).unwrap(), b"\xfe\xff");
    if editor {
        tty.send_bytes(b"fc -e ./edit-\xfe 1\n");
        tty.expect("native-fc> ");
        assert_eq!(fs::read(tty.home().join("edited")).unwrap(), b"\xff");
        fs::remove_file(tty.home().join("edited")).unwrap();
        tty.send_bytes(b"FCEDIT=./edit-\xfe fc 1\n");
        tty.expect("native-fc> ");
        assert_eq!(fs::read(tty.home().join("edited")).unwrap(), b"\xff");
    }
    tty.finish();
}

#[test]
fn fc_lists_multiline_and_duplicate_commands_with_stable_numbers() {
    let mut tty = Terminal::start("number-fc> ", &[("HISTFILE", "history.jsonl")], |_| {});
    tty.expect("number-fc> ");
    for line in ["if true; then", "  :", "fi", ":", ":"] {
        tty.send(&format!("{line}\n"));
        tty.expect(if matches!(line, "fi" | ":") {
            "number-fc> "
        } else {
            "> "
        });
    }
    tty.send("fc -l 1 3 > listing\n");
    tty.expect("number-fc> ");
    assert_eq!(
        fs::read(tty.home().join("listing")).unwrap(),
        b"1\tif true; then\n\t  :\n\tfi\n2\t:\n3\t:\n"
    );
    tty.send("fc -s -999; printf 'miss:%s\\n' \"$?\"\n");
    tty.expect("no matching history entry");
    tty.expect("\r\nmiss:1\r\n");
    tty.expect("number-fc> ");
    let history = fs::read_to_string(tty.home().join("history.jsonl")).unwrap();
    assert!(history.contains("fc -s -999;"));
    tty.finish();
}

#[test]
fn history_is_an_in_process_listing_builtin() {
    let mut tty = Terminal::start("history-builtin> ", &[], |_| {});
    tty.expect("history-builtin> ");
    tty.send("echo recorded\n");
    tty.expect("\x1b[?2004hhistory-builtin> ");
    tty.send("history -n 1 1 > listed\n");
    tty.expect("\x1b[?2004hhistory-builtin> ");
    assert_eq!(
        fs::read_to_string(tty.home().join("listed")).unwrap(),
        "\techo recorded\n"
    );
    tty.finish();
}

#[test]
fn history_pattern_filters_the_selected_range() {
    let mut tty = Terminal::start("history-match> ", &[], |_| {});
    tty.expect("history-match> ");
    for line in [
        "echo match-a",
        "echo exclude",
        "echo match-b",
        "history -nrm 'echo match-*' 1 3 > listed",
    ] {
        tty.send(&format!("{line}\n"));
        tty.expect("\x1b[?2004hhistory-match> ");
    }
    assert_eq!(
        fs::read_to_string(tty.home().join("listed")).unwrap(),
        "\techo match-b\n\techo match-a\n"
    );
    tty.finish();
}

#[test]
fn fc_times_internal_events_and_switches_history_lists() {
    let mut tty = Terminal::start("history-metadata> ", &[], |_| {});
    tty.expect("history-metadata> ");
    for line in [
        "echo original",
        "fc -W saved",
        "fc -p",
        "echo isolated",
        "history -nIt '%Y' 2 2 > timed",
        "fc -R saved",
        "history -nm 'echo original' > imported",
        "fc -P",
        "history -nm 'echo isolated' > missing",
    ] {
        tty.send(&format!("{line}\n"));
        tty.expect("\x1b[?2004hhistory-metadata> ");
    }
    let home = tty.home();
    let time = fs::read_to_string(home.join("timed")).unwrap();
    let (year, command) = time.trim_start_matches('\t').split_once('\t').unwrap();
    assert!(year.len() == 4 && year.bytes().all(|byte| byte.is_ascii_digit()));
    assert_eq!(command, "echo isolated\n");
    assert_eq!(
        fs::read_to_string(home.join("imported")).unwrap(),
        "\techo original\n"
    );
    assert!(fs::read(home.join("missing")).unwrap().is_empty());
    tty.finish();
}
