use std::io::{Seek, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::{ffi::OsStrExt, fs::OpenOptionsExt};
use std::process::{Command, Output, Stdio};

use std::time::{Duration, Instant};

fn from_pipe(args: &[&str], input: &[u8]) -> Output {
    run_with_pipe(Command::new(env!("CARGO_BIN_EXE_zledsh")).args(args), input)
}

fn run_with_pipe(command: &mut Command, input: &[u8]) -> Output {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    child.wait_with_output().unwrap()
}

// The invocation-mode cases may exit without reading stdin. Fill this pipe
// before spawning so the parent never races the child to write the input.
fn run_with_prefilled_pipe(command: &mut Command, input: &[u8]) -> Output {
    assert!(
        input.len() <= 512,
        "input must fit in a POSIX pipe without a reader consuming it"
    );
    let mut fds = [-1; 2];
    assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0);
    // SAFETY: pipe returned two distinct, newly owned descriptors.
    let [read, mut write] = fds.map(|fd| unsafe { std::fs::File::from_raw_fd(fd) });
    for end in [&read, &write] {
        assert_eq!(
            unsafe { libc::fcntl(end.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) },
            0
        );
    }
    write.write_all(input).unwrap();
    drop(write);
    command.stdin(read).output().unwrap()
}

#[test]
fn invocation_modes_respect_operand_and_stdin_boundaries() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("script"),
        b"printf '<%s:%s>' \"$0\" \"$1\"\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("comments"), b"\n# comment\n  # another\n").unwrap();
    let shell = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_zledsh"));
        command
            .current_dir(dir.path())
            .env_clear()
            .env("HOME", dir.path());
        command
    };
    for args in [&["-c", ""][..], &["comments"]] {
        let output = run_with_prefilled_pipe(shell().args(args), b"printf unexpected\n");
        assert_eq!(output.status.code(), Some(0), "{args:?}: {output:?}");
        assert!(output.stdout.is_empty(), "{output:?}");
        assert!(output.stderr.is_empty(), "{output:?}");
    }
    let output = run_with_prefilled_pipe(shell().args(["-", "script", "argument"]), b"\n");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(output.stdout, b"<script:argument>");
    assert!(output.stderr.is_empty());
    let output = run_with_prefilled_pipe(
        shell().args(["-c", "printf '%s:%s' \"$0\" \"$#\""]),
        b"printf unexpected\n",
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(
        output.stdout,
        format!("{}:0", env!("CARGO_BIN_EXE_zledsh")).as_bytes()
    );
    assert!(output.stderr.is_empty());
}

#[test]
fn parser_and_read_take_turns_consuming_the_same_pipe() {
    let output = from_pipe(
        &[],
        b"read first\n'not a command\nread -r second\n  \\value  \nprintf '<%s>\\n' \"$first\" \"$second\"\nexit 17\nprintf wrong\n",
    );
    assert_eq!(output.status.code(), Some(17));
    assert_eq!(output.stdout, b"<'not a command>\n<\\value>\n");
    assert!(output.stderr.is_empty());
}

#[test]
fn multiline_compound_does_not_read_ahead_or_apply_aliases_early() {
    let home = tempfile::tempdir().unwrap();
    let source = br#"alias say='printf "old:%s\n"'
{
    :
    read -r value
    alias say='printf "new:%s\n"'
    say "$value"
}
not shell syntax )
say next
"#;
    let output = run_with_pipe(
        Command::new(env!("CARGO_BIN_EXE_zledsh"))
            .env_clear()
            .env("HOME", home.path())
            .current_dir(home.path()),
        source,
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(output.stdout, b"old:not shell syntax )\nnew:next\n");
    assert!(output.stderr.is_empty(), "{output:?}");
}

#[test]
fn incomplete_multiline_compound_keeps_its_eof_diagnostic_without_executing() {
    let home = tempfile::tempdir().unwrap();
    let output = run_with_pipe(
        Command::new(env!("CARGO_BIN_EXE_zledsh"))
            .env_clear()
            .env("HOME", home.path())
            .env("LC_ALL", "C")
            .current_dir(home.path()),
        b"{\n    : > touched\n    printf unexpected\n",
    );
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert_eq!(output.stderr, b"zledsh: expected } after group\n");
    assert!(!home.path().join("touched").exists());
}

#[test]
fn read_in_command_mode_keeps_partial_input_but_returns_failure_at_eof() {
    let output = from_pipe(&["-c", "read word; exit"], b"partial");
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stderr.is_empty());

    let output = from_pipe(&["-c", "read word; printf '%s' \"$word\""], b"partial");
    assert!(output.status.success());
    assert_eq!(output.stdout, b"partial");
}

#[test]
fn quoted_script_words_can_span_physical_lines() {
    let output = from_pipe(&[], b"printf '%s' 'line one\nline two'\n");
    assert!(output.status.success());
    assert_eq!(output.stdout, b"line one\nline two");
}

// POSIX.1-2024 2.2.1: a trailing continuation disappears at EOF too.
#[test]
fn trailing_line_continuation_is_removed_at_end_of_input() {
    let dir = tempfile::tempdir().unwrap();
    for (source, expected) in [
        ("printf '%s' jo\\\nined\\\n\\\n", &b"joined"[..]),
        ("\\\n", &b""[..]),
    ] {
        std::fs::write(dir.path().join("script"), source).unwrap();
        for args in [&["-c", source][..], &["script"], &["-s"], &["-is"]] {
            let mut command = Command::new(env!("CARGO_BIN_EXE_zledsh"));
            command
                .args(args)
                .current_dir(dir.path())
                .env_clear()
                .env("HOME", dir.path())
                .env("PS1", "")
                .env("PS2", "");
            let input = if args == ["-s"] || args == ["-is"] {
                source.as_bytes()
            } else {
                b""
            };
            let output = run_with_pipe(&mut command, input);
            assert_eq!(output.status.code(), Some(0), "{args:?}: {output:?}");
            assert_eq!(output.stdout, expected, "{args:?}: {output:?}");
            assert!(output.stderr.is_empty(), "{args:?}: {output:?}");
        }
    }
}

// POSIX.1-2024 2.2.1: a continuation is removed before recognizing operators.
#[test]
fn continued_and_or_operators_work_in_each_input_mode() {
    let dir = tempfile::tempdir().unwrap();
    let source = concat!(
        "false &\\\n& printf wrong\n",
        "true &\\\n& printf '%s\\n' and\n",
        "true |\\\n| printf wrong\n",
        "false |\\\n\\\n| printf '%s\\n' or\n",
        "printf '%s\\n' pipe |\\\n/bin/cat\n",
        r#"printf '%s
' "$(printf '%s' "$\
(\
(2 + 3)\
)")"
"#,
        "exit 17\n",
    );
    std::fs::write(dir.path().join("script"), source).unwrap();
    for args in [&["-c", source][..], &["script"], &["-s"]] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_zledsh"));
        command
            .args(args)
            .current_dir(dir.path())
            .env_clear()
            .env("HOME", dir.path())
            .env("PATH", "/usr/bin:/bin");
        let output = run_with_pipe(
            &mut command,
            if args == ["-s"] {
                source.as_bytes()
            } else {
                b""
            },
        );
        assert_eq!(output.status.code(), Some(17), "{args:?}: {output:?}");
        assert_eq!(output.stdout, b"and\nor\npipe\n5\n", "{args:?}");
        assert!(output.stderr.is_empty(), "{args:?}: {output:?}");
    }
}

// POSIX sh: OPTIONS (-s), OPERANDS (argument), and STDIN.
#[test]
fn s_flag_reads_commands_from_stdin_and_treats_operands_as_arguments() {
    let output = from_pipe(
        &["-s", "--", "-first", "two words"],
        b"printf '<%s>\\n' \"$0\" \"$#\" \"$1\" \"$2\"\nread -r data\nstdin data\nprintf '%s\\n' \"$data\"\n",
    );
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        format!(
            "<{}>\n<2>\n<-first>\n<two words>\nstdin data\n",
            env!("CARGO_BIN_EXE_zledsh")
        )
    );
    assert!(output.stderr.is_empty());
}

// POSIX.1-2024 sh: STDIN (enable blocking reads on a FIFO).
#[test]
fn stdin_mode_clears_nonblocking_on_an_empty_fifo() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("input");
    let name = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
    let reader = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(&path)
        .unwrap();
    let mut writer = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
    let child = Command::new(env!("CARGO_BIN_EXE_zledsh"))
        .arg("-s")
        .current_dir(dir.path())
        .env_clear()
        .env("HOME", dir.path())
        .stdin(reader.try_clone().unwrap())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    let blocking = loop {
        if unsafe { libc::fcntl(reader.as_raw_fd(), libc::F_GETFL) } & libc::O_NONBLOCK == 0 {
            break true;
        }
        if Instant::now() >= deadline {
            break false;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    if blocking {
        writer.write_all(b"printf 'ready\\n'\n").unwrap();
    }
    drop(writer);
    let output = child.wait_with_output().unwrap();
    assert!(blocking, "stdin remained nonblocking: {output:?}");
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stdout, b"ready\n");
    assert!(output.stderr.is_empty());
}

// POSIX.1-2024 sh: STDIN requires the change to persist on the shared
// open file description, regardless of where the shell reads its commands.
#[test]
fn terminal_stdin_stays_blocking_after_each_invocation_mode() {
    let dir = tempfile::tempdir().unwrap();
    let source = "printf 'ready\\n'; exit\n";
    std::fs::write(dir.path().join("script"), source).unwrap();
    for args in [&["-s"][..], &["-c", source], &["./script"]] {
        let (mut master, mut slave) = (-1, -1);
        // SAFETY: openpty initializes two owned descriptors on success.
        assert_eq!(
            unsafe {
                libc::openpty(
                    &mut master,
                    &mut slave,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            },
            0
        );
        let mut master = unsafe { std::fs::File::from_raw_fd(master) };
        let slave = unsafe { std::fs::File::from_raw_fd(slave) };
        for fd in [master.as_raw_fd(), slave.as_raw_fd()] {
            assert_eq!(
                unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) },
                0
            );
        }
        let fd = slave.as_raw_fd();
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
        assert!(flags >= 0);
        assert_eq!(
            unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) },
            0
        );
        if args == ["-s"] {
            master.write_all(source.as_bytes()).unwrap();
        }
        let output = Command::new(env!("CARGO_BIN_EXE_zledsh"))
            .args(args)
            .current_dir(dir.path())
            .env_clear()
            .env("HOME", dir.path())
            .stdin(slave.try_clone().unwrap())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(0), "{args:?}: {output:?}");
        assert_eq!(output.stdout, b"ready\n", "{args:?}");
        assert!(output.stderr.is_empty(), "{args:?}: {output:?}");
        assert_eq!(
            unsafe { libc::fcntl(fd, libc::F_GETFL) },
            flags & !libc::O_NONBLOCK,
            "{args:?}"
        );
    }
}

// POSIX.1-2024 sh: OPERANDS (command_file, argument) and STDIN.
// https://pubs.opengroup.org/onlinepubs/9799919799/utilities/sh.html
#[test]
fn named_script_preserves_arguments_and_separates_commands_from_stdin() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("test script.zledsh"),
        r#"printf '<%s>\n' "$0" "$#" "$1" "$2"
read -r first
printf '<%s>\n' "$first"
/bin/cat
exit 17
printf wrong
"#,
    )
    .unwrap();
    std::fs::write(dir.path().join(".zledshrc"), "exit 99\n").unwrap();
    let output = run_with_pipe(
        Command::new(env!("CARGO_BIN_EXE_zledsh"))
            .current_dir(dir.path())
            .env("HOME", dir.path())
            .env_remove("KWARD_CONFIG_PATH")
            .env_remove("ENV")
            .args(["test script.zledsh", "two words", "-x"]),
        b"first input line\nexternal command input\n",
    );
    assert_eq!(output.status.code(), Some(17));
    assert_eq!(
        output.stdout,
        b"<test script.zledsh>\n<2>\n<two words>\n<-x>\n<first input line>\nexternal command input\n"
    );
    assert!(output.stderr.is_empty());
}

// sh OPERANDS: a pathname with a slash need not be executable; $0 is the operand.
#[test]
fn named_script_with_slash_preserves_operand_spelling() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("script"),
        r#"printf '<%s>\n' "$0" "$#" "$1""#,
    )
    .unwrap();
    let output = run_with_pipe(
        Command::new(env!("CARGO_BIN_EXE_zledsh"))
            .current_dir(dir.path())
            .env("HOME", dir.path())
            .args(["./script", ""]),
        b"",
    );
    assert!(output.status.success());
    assert_eq!(output.stdout, b"<./script>\n<1>\n<>\n");
    assert!(output.stderr.is_empty());
}

// sh OPTIONS refers to XBD 12.2 Utility Syntax Guidelines (guideline 10).
#[test]
fn end_of_options_allows_a_script_name_starting_with_a_dash() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("--help"), "printf '%s' \"$0\"").unwrap();
    let output = run_with_pipe(
        Command::new(env!("CARGO_BIN_EXE_zledsh"))
            .current_dir(dir.path())
            .args(["--", "--help"]),
        b"",
    );
    assert!(output.status.success());
    assert_eq!(output.stdout, b"--help");
    assert!(output.stderr.is_empty());
}

// sh STDIN and EXIT STATUS: a missing command file is an error, not stdin mode.
#[test]
fn missing_named_script_fails_without_reading_stdin_as_commands() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("stdin");
    std::fs::write(&input, "printf wrong\n").unwrap();
    let mut input = std::fs::File::open(input).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_zledsh"))
        .current_dir(dir.path())
        .env("HOME", dir.path())
        .arg("missing.zledsh")
        .stdin(input.try_clone().unwrap())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(127));
    assert_eq!(input.stream_position().unwrap(), 0);
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("missing.zledsh"));
}

// POSIX sh: OPTIONS (-i) and Shell Language 2.8.1 (interactive syntax errors).
// POSIX.1-2024 sh INPUT FILES: literal NUL is not shell source. A NUL
// cannot be passed in a -c operand via exec, so exercise file and stdin.
#[test]
fn posix_source_rejects_literal_nul_without_running_the_line() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("script");
    std::fs::write(&path, b": > artifact; printf 'bad\0value'\n").unwrap();
    for locale in ["C", "POSIX"] {
        for mode in ["script", "-s"] {
            let mut cmd = Command::new(env!("CARGO_BIN_EXE_zledsh"));
            cmd.current_dir(dir.path())
                .env_clear()
                .env("HOME", dir.path())
                .env("PATH", "/usr/bin:/bin")
                .env("LC_ALL", locale)
                .arg(mode);
            if mode == "-s" {
                cmd.stdin(std::fs::File::open(&path).unwrap());
            }
            let out = cmd.output().unwrap();
            assert_eq!(out.status.code(), Some(2), "{mode}, {locale}: {out:?}");
            assert!(out.stdout.is_empty(), "{out:?}");
            assert!(
                String::from_utf8_lossy(&out.stderr).contains("shell source contains a NUL byte"),
                "{out:?}"
            );
            assert!(!dir.path().join("artifact").exists());
        }
    }
}

// POSIX.1-2024 sh EXIT STATUS: a command-stream read failure is 128.
#[test]
fn utf8_compatibility_source_rejects_invalid_utf8() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("script");
    std::fs::write(&path, b"printf 'bad\xffvalue'\n").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_zledsh"))
        .current_dir(dir.path())
        .env_clear()
        .env("HOME", dir.path())
        .arg(&path)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(128), "{out:?}");
    assert!(out.stdout.is_empty(), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("UTF-8"),
        "{out:?}"
    );
}

#[test]
fn unrecoverable_command_stream_read_error_returns_128() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("unreadable-script")).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_zledsh"))
        .current_dir(dir.path())
        .env_clear()
        .env("HOME", dir.path())
        .arg("unreadable-script")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(128), "{output:?}");
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("unreadable-script"));
}

#[test]
fn forced_interactive_pipe_loads_startup_and_recovers_without_terminal_editing() {
    let dir = tempfile::tempdir().unwrap();
    let startup = dir.path().join("env.zledsh");
    std::fs::write(&startup, "startup=from-env\n").unwrap();
    std::fs::write(dir.path().join(".zledshrc"), "local_rc=from-rc\n").unwrap();
    let output = run_with_pipe(
        Command::new(env!("CARGO_BIN_EXE_zledsh"))
            .env("HOME", dir.path())
            .env("ENV", &startup)
            .env("PROMPT", "ready> ")
            .env("TERM", "xterm")
            .env_remove("KWARD_CONFIG_PATH")
            .env_remove("HISTFILE")
            .args(["-i", "-s", "arg"]),
        b"printf '%s:%s:%s\\n' \"$local_rc\" \"$startup\" \"$1\"\n)\nprintf 'after:%s\\n' \"$?\"\n",
    );
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stdout, b"from-rc:from-env:arg\nafter:2\n");
    assert!(output.stderr.starts_with(b"ready> ready> zledsh:"));
    assert!(!output.stderr.contains(&27), "unexpected terminal controls");
}

#[test]
fn forced_interactive_command_string_loads_startup_without_prompts() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(".zledshrc"), "startup=loaded\n").unwrap();
    let output = run_with_pipe(
        Command::new(env!("CARGO_BIN_EXE_zledsh"))
            .env("HOME", dir.path())
            .env_remove("ENV")
            .env_remove("KWARD_CONFIG_PATH")
            .args(["-ic", "printf '%s' \"$startup\""]),
        b"",
    );
    assert!(output.status.success());
    assert_eq!(output.stdout, b"loaded");
    assert!(output.stderr.is_empty());
}

// POSIX.1-2024 §2.5.3 (HOME), §2.6.1 (tilde), and cd with no operand.
#[test]
fn startup_uses_launch_home_but_cd_tilde_and_prompt_use_live_home() {
    let temp = tempfile::tempdir().unwrap();
    let launch = temp.path().canonicalize().unwrap();
    let live = launch.join("live home");
    std::fs::create_dir(&live).unwrap();
    std::fs::create_dir(launch.join(".kward")).unwrap();
    std::fs::write(launch.join(".kward/zledshrc"), "HOME=$PWD/'live home'\n").unwrap();
    std::fs::write(launch.join(".zledshrc"), "printf 'launch rc\\n'\n").unwrap();
    std::fs::write(live.join(".zledshrc"), "printf 'wrong rc\\n'\n").unwrap();
    let output = run_with_pipe(
        Command::new(env!("CARGO_BIN_EXE_zledsh"))
            .env_clear()
            .current_dir(&launch)
            .env("HOME", &launch)
            .env("PROMPT", "%~> ")
            .args(["-i", "-s"]),
        b"printf '%s\\n' ~; cd\npwd; exit\n",
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(
        output.stdout,
        format!("launch rc\n{0}\n{0}\n", live.display()).as_bytes()
    );
    assert_eq!(
        output.stderr,
        format!("{}> ~> ", launch.display()).as_bytes()
    );
}

#[test]
fn read_assigns_fields_and_preserves_the_unsplit_remainder() {
    let home = tempfile::tempdir().unwrap();
    let input = home.path().join("data");
    std::fs::write(&input, b"  one : :two : three  \nleft\\:side:right\nbegin\\\nend last\n  raw\\:line  \npartial tail").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_zledsh"))
        .env_clear()
        .env("HOME", home.path())
        .current_dir(home.path())
        .stdin(std::fs::File::open(input).unwrap())
        .args([
            "-c",
            r#"
IFS=' :'
read -r a b c; printf '<%s>\n' "$a" "$b" "$c"
read a b; printf '<%s>\n' "$a" "$b"
unset IFS
read a b; printf '<%s>\n' "$a" "$b"
IFS=
read -r a b; printf '<%s>\n' "$a" "$b"
unset IFS
read a b c; printf '%s:<%s>:<%s>:<%s>\n' "$?" "$a" "$b" "$c"
"#,
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"<one>\n<>\n<two : three>\n<left:side>\n<right>\n<beginend>\n<last>\n<  raw\\:line  >\n<>\n1:<partial>:<tail>:<>\n");
    assert!(output.stderr.is_empty(), "{output:?}");
}

#[test]
fn read_keeps_prior_assignments_when_a_later_name_is_readonly() {
    let dir = tempfile::tempdir().unwrap();
    let source = r#"readonly fixed=old
read -r first fixed
printf '%s:<%s>:<%s>\n' "$?" "$first" "$fixed"
read -r next
printf '<%s>\n' "$next"
"#;
    let output = run_with_pipe(
        Command::new(env!("CARGO_BIN_EXE_zledsh"))
            .current_dir(dir.path())
            .env_clear()
            .env("HOME", dir.path())
            .args(["-c", source]),
        b"assigned blocked\nremaining\n",
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(output.stdout, b"2:<assigned>:<old>\n<remaining>\n");
    assert_eq!(output.stderr, b"zledsh: read: fixed: read-only variable\n");
}

#[test]
fn read_single_name_keeps_the_unsplit_inner_delimiters() {
    let dir = tempfile::tempdir().unwrap();
    let output = run_with_pipe(
        Command::new(env!("CARGO_BIN_EXE_zledsh"))
            .current_dir(dir.path())
            .env_clear()
            .env("HOME", dir.path())
            .args(["-c", r#"IFS=' :'; read field; printf '<%s>' "$field""#]),
        b" \t :left : :right:  \n",
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(output.stdout, b"<\t :left : :right:>");
    assert!(output.stderr.is_empty());
}

// POSIX.1-2024 read DESCRIPTION: empty IFS bypasses field processing.
#[test]
fn read_with_empty_ifs_keeps_backslashes_except_line_continuations() {
    let output = from_pipe(
        &[
            "-c",
            r#"IFS=; read first rest; printf '<%s><%s>' "$first" "$rest""#,
        ],
        b" left\\:side\\\n joined  \n",
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(output.stdout, b"< left\\:side joined  ><>");
    assert!(output.stderr.is_empty());
}

#[test]
fn read_splits_with_native_latin1_ifs_and_keeps_the_remainder() {
    let locale = if cfg!(target_os = "macos") {
        c"en_US.ISO8859-1"
    } else {
        c"en_US.iso88591"
    };
    let handle =
        unsafe { libc::newlocale(libc::LC_CTYPE_MASK, locale.as_ptr(), std::ptr::null_mut()) };
    if handle.is_null() {
        eprintln!("Latin-1 locale is unavailable");
        return;
    }
    unsafe { libc::freelocale(handle) };
    let dir = tempfile::tempdir().unwrap();
    let output = run_with_pipe(
        Command::new(env!("CARGO_BIN_EXE_zledsh"))
            .current_dir(dir.path())
            .env_clear()
            .env("HOME", dir.path())
            .env("LC_ALL", std::ffi::OsStr::from_bytes(locale.to_bytes()))
            .args([
                "-c",
                r#"IFS=$1; read first rest; printf '<%s><%s>' "$first" "$rest""#,
                "fixture",
            ])
            .arg(std::ffi::OsStr::from_bytes(b" \xe9")),
        b" left\\\xe9side \xe9middle\xe9last\xff  \n",
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(output.stdout, b"<left\xe9side><middle\xe9last\xff>");
    assert!(output.stderr.is_empty(), "{output:?}");
}

#[test]
fn read_d_accepts_a_native_byte_and_leaves_the_remaining_input() {
    let dir = tempfile::tempdir().unwrap();
    let output = run_with_pipe(
        Command::new(env!("CARGO_BIN_EXE_zledsh"))
            .current_dir(dir.path())
            .env_clear()
            .env("HOME", dir.path())
            .args([
                "-c",
                r#"read -r -d "$1" first; read -r second; printf '<%s><%s>' "$first" "$second""#,
                "fixture",
            ])
            .arg(std::ffi::OsStr::from_bytes(b"\xe9")),
        b"left\xff\xe9right\n",
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(output.stdout, b"<left\xff><right>");
    assert!(output.stderr.is_empty(), "{output:?}");
}

#[test]
fn read_d_handles_nul_and_single_byte_delimiters_without_reading_ahead() {
    let home = tempfile::tempdir().unwrap();
    let input = home.path().join("data");
    std::fs::write(&input, b"first\0second\0joined\\:record:remaining\npartial").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_zledsh"))
        .env_clear()
        .env("HOME", home.path())
        .current_dir(home.path())
        .stdin(std::fs::File::open(input).unwrap())
        .args([
            "-c",
            r#"
read -r -d '' first
read -rd '' second
read -d : third
read -r fourth
read -d : fifth
printf '%s:<%s>:<%s>:<%s>:<%s>:<%s>\n' "$?" "$first" "$second" "$third" "$fourth" "$fifth"
"#,
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        output.stdout,
        b"1:<first>:<second>:<joinedrecord>:<remaining>:<partial>\n"
    );
    assert!(output.stderr.is_empty(), "{output:?}");
}

#[test]
fn read_rejects_invalid_names_without_consuming_stdin() {
    let dir = tempfile::tempdir().unwrap();
    let output = run_with_pipe(
        Command::new(env!("CARGO_BIN_EXE_zledsh"))
            .current_dir(dir.path())
            .env_clear()
            .env("HOME", dir.path())
            .args([
                "-c",
                r#"first=untouched
read first bad-name
printf '%s:<%s>\n' "$?" "$first"
read -r first
printf '%s:<%s>\n' "$?" "$first""#,
            ]),
        b"still unread\n",
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(output.stdout, b"2:<untouched>\n0:<still unread>\n");
    assert!(output.stderr.starts_with(b"zledsh: read:"), "{output:?}");
}

#[test]
fn forced_interactive_shell_ignores_noexec() {
    let dir = tempfile::tempdir().unwrap();
    let output = run_with_pipe(
        Command::new(env!("CARGO_BIN_EXE_zledsh"))
            .env_clear()
            .env("HOME", dir.path())
            .env("PS1", "ready> ")
            .args(["-ins"]),
        b"printf 'before\\n'\nset -n\nprintf 'after\\n'\n",
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(output.stdout, b"before\nafter\n");
    assert_eq!(output.stderr, b"ready> ready> ready> ready> ");
}

#[test]
fn ignoreeof_does_not_reprompt_on_a_closed_interactive_pipe() {
    let dir = tempfile::tempdir().unwrap();
    let output = run_with_pipe(
        Command::new(env!("CARGO_BIN_EXE_zledsh"))
            .env_clear()
            .env("HOME", dir.path())
            .env("PS1", "ready> ")
            .args(["-i", "-o", "ignoreeof"]),
        b"printf 'alive\\n'\n",
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(output.stdout, b"alive\n");
    assert_eq!(output.stderr, b"ready> ready> ");
}

// §2.8.1 note 4: a fatal command input read still executes the EXIT trap.
#[test]
fn command_stream_read_failure_exits_both_modes_and_runs_exit_trap() {
    let dir = tempfile::tempdir().unwrap();
    for mode in ["-s", "-is"] {
        let out = run_with_pipe(
            Command::new(env!("CARGO_BIN_EXE_zledsh"))
                .current_dir(dir.path())
                .env_clear()
                .env("HOME", dir.path())
                .env("PS1", "")
                .arg(mode),
            b"trap 'printf \"trap:%s\\n\" \"$?\"' EXIT\nexec < .\nprintf wrong\n",
        );
        assert_eq!(out.status.code(), Some(128), "{mode}: {out:?}");
        assert_eq!(out.stdout, b"trap:128\n", "{mode}: {out:?}");
        assert!(out.stderr.starts_with(b"zledsh:"), "{mode}: {out:?}");
    }
}

// read EXIT STATUS distinguishes a failed read from an incomplete record.
#[test]
fn read_reports_input_error_as_distinct_from_eof() {
    let home = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_zledsh"))
        .current_dir(home.path())
        .env_clear()
        .env("HOME", home.path())
        .env("LC_ALL", "C")
        .args([
            "-c",
            "word=old; read word < .; result=$?; printf '%s' \"$word\"; exit \"$result\"",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.code().is_some_and(|code| code > 1),
        "{output:?}"
    );
    assert_eq!(output.stdout, b"old", "{output:?}");
    assert!(output.stderr.starts_with(b"zledsh: read:"), "{output:?}");
}
