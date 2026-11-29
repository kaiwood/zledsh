//! POSIX.1-2024 sh: invocation, input files, startup, and output streams.

#[path = "fixtures/shell_binary.rs"]
mod shell_binary;

use std::fs::{self, File, OpenOptions};
use std::io::{self, Seek, SeekFrom, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt, symlink};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};

fn shell(home: &Path) -> Command {
    let mut command = Command::new(shell_binary::path());
    command
        .current_dir(home)
        .env_clear()
        .env("LC_ALL", "C")
        .env("HOME", home)
        .env("TERM", "dumb");
    command
}

fn pty() -> (File, File) {
    let (mut master, mut slave) = (-1, -1);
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
    let (master, slave) = unsafe { (File::from_raw_fd(master), File::from_raw_fd(slave)) };
    for fd in [&master, &slave] {
        assert_ne!(
            unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) },
            -1
        );
    }
    (master, slave)
}

#[test]
fn interactivity_depends_on_input_source_and_both_terminal_descriptors_unless_forced() {
    let home = tempfile::tempdir().unwrap();
    let source = "printf 'mode:%s:%s\\n' \"$-\" \"${loaded-no}\"; exit\n";
    fs::write(home.path().join(".zledshrc"), "loaded=rc\n").unwrap();
    fs::write(home.path().join("script"), source).unwrap();
    for (args, tty_in, tty_err, interactive) in [
        (&[][..], false, false, false),
        (&["-s"][..], true, false, false),
        (&["-s"][..], false, true, false),
        (&["-is"][..], false, false, true),
        (&["-is"][..], true, false, true),
        (&["-is"][..], false, true, true),
        (&["-c", source][..], true, true, false),
        (&["-ic", source][..], true, true, true),
        (&["-i", "+i", "-c", source][..], true, true, false),
        (&["+i", "-ic", source][..], true, true, true),
        (&["-is", "+i"][..], true, true, true),
        (&["-is", "+i"][..], false, false, false),
        (&["./script"][..], true, true, false),
        (&["-i", "./script"][..], true, true, true),
    ] {
        let (mut master, slave) = pty();
        let mut command = shell(home.path());
        command.args(args).stdout(Stdio::piped());
        command.stdin(if tty_in {
            slave.try_clone().unwrap().into()
        } else {
            Stdio::piped()
        });
        command.stderr(if tty_err {
            slave.into()
        } else {
            Stdio::piped()
        });
        if tty_in && tty_err && !args.contains(&source) && !args.contains(&"./script") {
            // SAFETY: give automatically interactive shells a real controlling PTY.
            unsafe {
                command.pre_exec(|| {
                    if libc::setsid() == -1 || libc::ioctl(0, libc::TIOCSCTTY as _, 0) == -1 {
                        return Err(io::Error::last_os_error());
                    }
                    Ok(())
                });
            }
        }
        let mut child = command.spawn().unwrap();
        drop(command);
        if tty_in && !args.contains(&source) && !args.contains(&"./script") {
            master.write_all(source.as_bytes()).unwrap();
        }
        if let Some(mut input) = child.stdin.take() {
            input.write_all(source.as_bytes()).unwrap();
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while child.try_wait().unwrap().is_none() {
            if std::time::Instant::now() >= deadline {
                drop(master);
                let _ = child.kill();
                panic!("timed out: {args:?}, tty stdin={tty_in}, tty stderr={tty_err}");
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let out = child.wait_with_output().unwrap();
        let context = format!("{args:?}, tty stdin={tty_in}, tty stderr={tty_err}: {out:?}");
        assert_eq!(out.status.code(), Some(0), "{context}");
        let stdout = std::str::from_utf8(&out.stdout).unwrap();
        let fields = stdout.strip_prefix("mode:").unwrap().trim_end();
        let (flags, startup) = fields.split_once(':').unwrap();
        assert_eq!(flags.contains('i'), interactive, "{context}");
        assert_eq!(startup, if interactive { "rc" } else { "no" }, "{context}");
    }
}

#[test]
fn prompts_trace_and_diagnostics_are_separate_from_command_output() {
    let home = tempfile::tempdir().unwrap();
    let mut child = shell(home.path())
        .env("LABEL", "fixture")
        .env("PS1", "P1:$LABEL>")
        .env("PS2", "P2:$LABEL>")
        .env("PS4", "P4:$LABEL>")
        .args(["-is"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"if true; then\nprintf 'result\\n'\nfi\nset -x\n: marker\n)\nexit 0\n")
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert_eq!(out.stdout, b"result\n");
    let stderr = std::str::from_utf8(&out.stderr).unwrap();
    assert!(
        stderr.starts_with("P1:fixture>P2:fixture>P2:fixture>P1:fixture>"),
        "{stderr:?}"
    );
    for expected in ["P4:fixture>: marker\n", "zledsh:"] {
        assert!(
            stderr.contains(expected),
            "missing {expected:?}: {stderr:?}"
        );
    }
}

#[test]
fn command_file_lookup_prefers_cwd_and_requires_read_not_execute_permission() {
    let home = tempfile::tempdir().unwrap();
    let tools = home.path().join("tools");
    fs::create_dir(&tools).unwrap();
    let alternate = tools.join("script");
    fs::write(&alternate, "printf wrong\n").unwrap();
    fs::set_permissions(&alternate, fs::Permissions::from_mode(0o755)).unwrap();
    let local = home.path().join("script");
    fs::write(&local, "/usr/bin/printf '%s' \"$0\"\n").unwrap();
    fs::set_permissions(&local, fs::Permissions::from_mode(0o600)).unwrap();
    for path in ["script", "./script"] {
        let out = shell(home.path())
            .env("PATH", &tools)
            .arg(path)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(0), "{out:?}");
        assert_eq!(out.stdout, path.as_bytes());
        assert!(out.stderr.is_empty(), "{out:?}");
    }
    fs::set_permissions(&local, fs::Permissions::from_mode(0o000)).unwrap();
    // Privileged runners may bypass mode bits; test EACCES with a real denial.
    if let Err(error) = File::open(&local) {
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        for path in ["script", "./script"] {
            let out = shell(home.path())
                .env("PATH", &tools)
                .arg(path)
                .output()
                .unwrap();
            assert!(matches!(out.status.code(), Some(1..=125)), "{out:?}");
            assert!(out.stdout.is_empty(), "{out:?}");
            assert!(
                String::from_utf8_lossy(&out.stderr).contains("Permission denied"),
                "{out:?}"
            );
        }
    }
    fs::remove_file(&local).unwrap();
    let out = shell(home.path())
        .env("PATH", tools)
        .arg("script")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(127), "{out:?}");
    assert!(out.stdout.is_empty(), "{out:?}");
    assert!(!out.stderr.is_empty(), "{out:?}");
}

#[test]
fn reads_long_lines_from_regular_files_fifos_and_stream_sockets() {
    let home = tempfile::tempdir().unwrap();
    let value = "a".repeat(256 * 1024);
    let source = format!("value={value}\\\nend\nprintf '%s' \"${{#value}}\"\nexit\n");
    fs::write(home.path().join("regular"), &source).unwrap();
    symlink("regular", home.path().join("link")).unwrap();
    let fifo = home.path().join("fifo");
    let fifo_path = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(fifo_path.as_ptr(), 0o600) }, 0);
    let pipe = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_CLOEXEC)
        .open(&fifo)
        .unwrap();
    let (socket, writer) = UnixStream::pair().unwrap();
    let socket = std::os::fd::OwnedFd::from(socket);
    for (arg, writer, stdin) in [
        ("regular", None, Stdio::null()),
        ("link", None, Stdio::null()),
        ("fifo", Some(pipe), Stdio::null()),
        (
            "-s",
            Some(File::from(std::os::fd::OwnedFd::from(writer))),
            Stdio::from(socket),
        ),
    ] {
        let child = shell(home.path())
            .arg(arg)
            .stdin(stdin)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        std::thread::scope(|scope| {
            let feeder = writer.map(|mut writer| {
                scope.spawn(|| {
                    writer.write_all(source.as_bytes()).unwrap();
                    // Keep the FIFO open until the whole command has been consumed;
                    // callers do not need EOF because the source ends with exit.
                    writer
                })
            });
            let out = child.wait_with_output().unwrap();
            if let Some(feeder) = feeder {
                feeder.join().unwrap();
            }
            assert_eq!(out.status.code(), Some(0), "{arg}: {out:?}");
            assert_eq!(
                out.stdout,
                (value.len() + 3).to_string().as_bytes(),
                "{arg}"
            );
            assert!(out.stderr.is_empty(), "{arg}: {out:?}");
        });
    }
    let out = shell(home.path()).arg("/dev/null").output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert!(out.stdout.is_empty() && out.stderr.is_empty(), "{out:?}");
}

#[test]
fn pathname_expansion_and_append_work_past_the_32_bit_offset_boundary() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("large.data");
    let mut file = OpenOptions::new()
        .create_new(true)
        .read(true)
        .write(true)
        .open(&path)
        .unwrap();
    let offset = (1 << 32) + 17;
    file.set_len(offset).unwrap();
    let out = shell(home.path())
        .args([
            "-c",
            "set -- *.data; printf '%s\\n' \"$@\"; printf end >> \"$1\"",
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert_eq!(out.stdout, b"large.data\n");
    assert!(out.stderr.is_empty(), "{out:?}");
    assert_eq!(file.metadata().unwrap().len(), offset + 3);
    file.seek(SeekFrom::Start(offset)).unwrap();
    let mut suffix = Vec::new();
    io::Read::read_to_end(&mut file, &mut suffix).unwrap();
    assert_eq!(suffix, b"end");
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn write_identity_startup_fixtures(home: &Path) {
    fs::create_dir(home.join(".kward")).unwrap();
    for (path, label) in [
        (".kward/zledshrc", "config"),
        (".zledshrc", "personal"),
        ("env", "env"),
    ] {
        let path = home.join(path);
        fs::write(&path, format!("printf '{label}\\n'\n")).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o644)).unwrap();
    }
}

// A member of two groups can exercise the GID-only case without root.
// The copy remains owner-accessible only, and the target group is already
// available to the account. The temporary directory removes the copy.
#[cfg(target_os = "macos")]
#[test]
fn startup_is_suppressed_for_a_native_group_mismatch_without_root() {
    let (uid, gid) = unsafe { (libc::getuid(), libc::getgid()) };
    let count = unsafe { libc::getgroups(0, std::ptr::null_mut()) };
    assert!(count >= 0, "{}", io::Error::last_os_error());
    let mut groups = vec![0; count as usize];
    let count = unsafe { libc::getgroups(count, groups.as_mut_ptr()) };
    assert!(count >= 0, "{}", io::Error::last_os_error());
    groups.truncate(count as usize);
    let group = groups.into_iter().find(|&group| group != 0 && group != gid);
    let Some(group) =
        group.filter(|_| unsafe { uid != 0 && uid == libc::geteuid() && gid == libc::getegid() })
    else {
        assert!(
            std::env::var_os("ZLEDSH_REQUIRE_GROUP_FIXTURE").is_none(),
            "the native group fixture needs a non-root account with a second group"
        );
        eprintln!(
            "unverified: the native group fixture needs a non-root account with a second group"
        );
        return;
    };

    let home = tempfile::tempdir().unwrap();
    write_identity_startup_fixtures(home.path());
    let candidate = home.path().join("zledsh");
    fs::copy(shell_binary::path(), &candidate).unwrap();
    fs::set_permissions(&candidate, fs::Permissions::from_mode(0o700)).unwrap();
    std::os::unix::fs::chown(&candidate, None, Some(group)).unwrap();
    for (mode, effective_group, startup) in
        [(0o700, gid, "config\npersonal\nenv\n"), (0o2700, group, "")]
    {
        fs::set_permissions(&candidate, fs::Permissions::from_mode(mode)).unwrap();
        let out = Command::new(&candidate)
            .current_dir(home.path())
            .env_clear()
            .env("HOME", home.path())
            .env("LC_ALL", "C")
            .env("PATH", "/usr/bin:/bin")
            .env("ENV", "$HOME/env")
            .args([
                "-ic",
                "/usr/bin/id -ru; /usr/bin/id -u; /usr/bin/id -rg; /usr/bin/id -g; printf '%s\\n' \"$-\"",
            ])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(0), "{out:?}");
        assert_eq!(
            out.stdout,
            format!("{startup}{uid}\n{uid}\n{gid}\n{effective_group}\nim\n").as_bytes()
        );
        assert!(out.stderr.is_empty(), "{out:?}");
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn startup_is_suppressed_for_independent_real_and_effective_id_mismatches() {
    if unsafe { libc::geteuid() } != 0 {
        assert!(
            std::env::var_os("ZLEDSH_REQUIRE_IDENTITY_FIXTURE").is_none(),
            "the identity fixture requires a privileged test launcher"
        );
        eprintln!("unverified: the identity fixture requires a privileged test launcher");
        return;
    }
    let home = tempfile::tempdir().unwrap();
    fs::set_permissions(home.path(), fs::Permissions::from_mode(0o755)).unwrap();
    write_identity_startup_fixtures(home.path());
    for (uid, gid) in [(65534, 65534), (0, 65534), (65534, 0)] {
        let mut command = shell(home.path());
        command.env("ENV", "$HOME/env").args([
            "-ic", "/usr/bin/id -ru; /usr/bin/id -u; /usr/bin/id -rg; /usr/bin/id -g; printf '%s\\n' \"$-\"",
        ]);
        // Never run the shell with effective root. Set only child credentials.
        unsafe {
            command.pre_exec(move || {
                if libc::setgroups(0, std::ptr::null()) == -1 {
                    return Err(io::Error::last_os_error());
                }
                #[cfg(target_os = "linux")]
                let dropped = libc::setresgid(gid, 65534, 65534) == 0
                    && libc::setresuid(uid, 65534, 65534) == 0;
                #[cfg(target_os = "macos")]
                let dropped = libc::setregid(gid, 65534) == 0 && libc::setreuid(uid, 65534) == 0;
                if !dropped {
                    return Err(io::Error::last_os_error());
                }
                if libc::getuid() != uid
                    || libc::geteuid() != 65534
                    || libc::getgid() != gid
                    || libc::getegid() != 65534
                {
                    return Err(io::Error::from_raw_os_error(libc::EPERM));
                }
                Ok(())
            });
        }
        let out = command.output().unwrap();
        let startup = if uid == gid {
            "config\npersonal\nenv\n"
        } else {
            ""
        };
        assert_eq!(out.status.code(), Some(0), "{out:?}");
        assert_eq!(
            out.stdout,
            format!("{startup}{uid}\n65534\n{gid}\n65534\nim\n").as_bytes()
        );
        assert!(out.stderr.is_empty(), "{out:?}");
    }
}

#[test]
fn expanded_env_runs_in_the_current_shell_and_bad_startup_does_not_end_it() {
    let home = tempfile::tempdir().unwrap();
    let env = home.path().join("env");
    fs::write(&env, "startup=present\n)\n").unwrap();
    let out = shell(home.path())
        .env("ENV", "${HOME}/env")
        .args(["-ic", "printf '%s' \"${startup-missing}\"; (exit 23)"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(23), "{out:?}");
    assert_eq!(out.stdout, b"present");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("/env:"),
        "{out:?}"
    );

    fs::set_permissions(&env, fs::Permissions::from_mode(0o000)).unwrap();
    if let Err(error) = File::open(&env) {
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        let out = shell(home.path())
            .env("ENV", &env)
            .args(["-ic", "printf ran"])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(0), "{out:?}");
        assert_eq!(out.stdout, b"ran");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("Permission denied"),
            "{out:?}"
        );
    }
}

#[test]
fn empty_command_string_does_not_inherit_startup_failure_status() {
    let home = tempfile::tempdir().unwrap();
    fs::write(home.path().join(".zledshrc"), "false\n").unwrap();
    let out = shell(home.path()).args(["-ic", ""]).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert!(out.stdout.is_empty() && out.stderr.is_empty(), "{out:?}");
}

#[test]
fn clean_invocation_uses_working_directory_default_search_path_and_default_prompts() {
    let home = tempfile::tempdir().unwrap();
    let cwd = home.path().canonicalize().unwrap();
    let source = home.path().join("commands");
    fs::write(
        &source,
        b"if true; then\nprintf '%s\\n' \"$PWD\"\nenv > environment\nfi\nset -x\n: marker\nexit\n",
    )
    .unwrap();
    let out = shell(home.path())
        .args(["-is"])
        .stdin(File::open(source).unwrap())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert_eq!(out.stdout, format!("{}\n", cwd.display()).as_bytes());
    assert!(home.path().join("environment").is_file());
    let stderr = std::str::from_utf8(&out.stderr).unwrap();
    assert!(stderr.starts_with("$ > "), "{stderr:?}");
    assert!(stderr.contains("+ : marker\n"), "{stderr:?}");
}

#[test]
fn batch_shell_preserves_default_and_inherited_ignored_signal_actions() {
    use std::os::unix::process::{CommandExt, ExitStatusExt};

    let home = tempfile::tempdir().unwrap();
    for (name, signal) in [
        ("INT", libc::SIGINT),
        ("QUIT", libc::SIGQUIT),
        ("TERM", libc::SIGTERM),
        ("PIPE", libc::SIGPIPE),
        ("HUP", libc::SIGHUP),
    ] {
        for ignored in [false, true] {
            let mut command = shell(home.path());
            command.args([
                "-c",
                &format!("ulimit -c 0; kill -s {name} \"$$\"; printf survived"),
            ]);
            unsafe {
                command.pre_exec(move || {
                    let handler = if ignored {
                        libc::SIG_IGN
                    } else {
                        libc::SIG_DFL
                    };
                    if libc::signal(signal, handler) == libc::SIG_ERR {
                        return Err(io::Error::last_os_error());
                    }
                    Ok(())
                });
            }
            let out = command.output().unwrap();
            assert!(out.stderr.is_empty(), "{name} ignored={ignored}: {out:?}");
            if ignored {
                assert_eq!(out.status.code(), Some(0), "{name}: {out:?}");
                assert_eq!(out.stdout, b"survived");
            } else {
                assert_eq!(out.status.signal(), Some(signal), "{name}: {out:?}");
                assert!(out.stdout.is_empty(), "{name}: {out:?}");
            }
        }
    }
}

#[test]
fn forced_interactive_signal_policy_applies_before_startup_and_does_not_leak_into_workers() {
    let home = tempfile::tempdir().unwrap();
    fs::write(
        home.path().join(".zledshrc"),
        "kill -s TERM \"$$\"; printf 'startup\\n'\n",
    )
    .unwrap();
    let out = shell(home.path())
        .args([
            "-ic",
            r#"
for mode in -m +m; do
    set "$mode"
    kill -s INT "$$"; kill -s QUIT "$$"; kill -s TERM "$$"
    kill -s TTIN "$$"; kill -s TTOU "$$"; kill -s TSTP "$$"
    printf 'mode:%s\n' "$mode"
done
for sig in INT TERM; do
    "$0" -c 'kill -s "$1" "$$"; printf wrong' child "$sig"
    kill -l "$?"
done
trap '' TERM
"$0" -c 'kill -s TERM "$$"; printf "explicit-ignore\n"'
trap ':' TERM
kill -s TERM "$$"
trap - TERM
kill -s TERM "$$"
printf 'reset\n'
"#,
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert_eq!(
        out.stdout,
        b"startup\nmode:-m\nmode:+m\nINT\nTERM\nexplicit-ignore\nreset\n"
    );
    assert!(out.stderr.is_empty(), "{out:?}");
}

#[test]
fn relative_env_path_is_resolved_from_the_invocation_directory() {
    let home = tempfile::tempdir().unwrap();
    fs::write(home.path().join("relative"), "startup=relative\n").unwrap();
    let out = shell(home.path())
        .env("ENV", "./relative")
        .args(["-ic", "printf '%s' \"$startup\""])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert_eq!(out.stdout, b"relative");
    assert!(out.stderr.is_empty(), "{out:?}");
}

#[test]
fn mail_checks_never_print_to_stdout_and_precede_only_primary_prompts() {
    let home = tempfile::tempdir().unwrap();
    let commands = home.path().join("commands");
    fs::write(
        &commands,
        r#"
: > ignored
if true; then
    : > 'mail%box'
    : > plain
fi
/bin/rm 'mail%box'
: > 'mail%box'
unset MAILPATH
: > absent
/bin/rm ignored
: > ignored
exit
"#
        .trim_start(),
    )
    .unwrap();
    let out = shell(home.path())
        .env("PS1", "<P1>")
        .env("PS2", "<P2>")
        .env("MAILCHECK", "0")
        .env("MAIL", "ignored")
        .env("MAILPATH", r"mail\%box%Notice $LABEL:plain")
        .env("LABEL", "alpha")
        .arg("-is")
        .stdin(File::open(commands).unwrap())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert!(out.stdout.is_empty(), "{out:?}");
    assert_eq!(out.stderr, b"<P1><P1><P2><P2><P2>Notice alpha\nYou have mail in plain\n<P1><P1>Notice alpha\n<P1><P1><P1><P1>You have mail in ignored\n<P1>");
}

#[test]
fn lineno_counts_physical_script_lines_and_restarts_in_functions() {
    let home = tempfile::tempdir().unwrap();
    let source = concat!(
        "printf 'first:%s\\n' \"$LINENO\"\n",
        "# comment\n",
        "\n",
        "printf 'continued:%s\\n' \\\n",
        "    \"$LINENO\"\n",
        "f() {\n",
        "    printf 'function:%s\\n' \"$LINENO\"\n",
        "    printf 'stage:%s\\n' \"$LINENO\" | /bin/cat\n",
        "}\n",
        "f\n",
        "(printf 'subshell:%s\\n' \"$LINENO\")\n",
        "cat <<END >/dev/null\n",
        "body\n",
        "END\n",
        "printf 'last:%s\\n' \"$LINENO\"\n",
    );
    let script = home.path().join("script");
    fs::write(&script, source).unwrap();
    for args in [&["-c", source][..], &["./script"], &["-s"]] {
        let out = shell(home.path())
            .args(args)
            .stdin(File::open(&script).unwrap())
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(0), "{args:?}: {out:?}");
        assert!(out.stderr.is_empty(), "{args:?}: {out:?}");
        assert_eq!(
            out.stdout, b"first:1\ncontinued:4\nfunction:2\nstage:3\nsubshell:11\nlast:15\n",
            "{args:?}"
        );
    }
}

#[test]
fn lineno_explicit_changes_disable_numbering_in_that_environment() {
    let home = tempfile::tempdir().unwrap();
    let out = shell(home.path())
        .args([
            "-c",
            r#"
(unset LINENO; printf 'unset:%s\n' "${LINENO-absent}")
printf 'parent:%s\n' "$LINENO"
LINENO=manual
(printf 'worker:%s\n' "$LINENO")
unset LINENO
printf 'still:%s\n' "${LINENO-absent}"
"#,
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
    assert_eq!(
        out.stdout,
        b"unset:absent\nparent:3\nworker:manual\nstill:absent\n"
    );
}

#[test]
fn grouped_named_options_preserve_following_operands() {
    let home = tempfile::tempdir().unwrap();
    let script = r#"
printf '%s:%s:%s\n' "$-" "$0" "$1"
set +fo nounset -- -first
printf '%s:%s\n' "$-" "$1"
set -f -o nounset
set +fonounset -- -second
printf '%s:%s\n' "$-" "$1"
"#;
    for group in [&["-fonounset"][..], &["-fo", "nounset"][..]] {
        let out = shell(home.path())
            .args(group)
            .args(["-c", script, "label", "-original"])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(0), "{out:?}");
        assert!(out.stderr.is_empty(), "{out:?}");
        assert_eq!(out.stdout, b"fu:label:-original\n:-first\n:-second\n");
    }
}

// Issue 8 sh OPTIONS and set -o nolog (User Portability).
#[test]
fn nolog_toggles_at_invocation_and_through_set() {
    let home = tempfile::tempdir().unwrap();
    let script = r#"
set -o
set -o nolog
set -o
saved=$(set +o)
set +o nolog
set -o
eval "$saved"
set +o
printf 'flags:%s\n' "$-"
"#;
    for (options, initial) in [
        (&[][..], "nolog off"),
        (&["-o", "nolog"][..], "nolog on"),
        (&["-o", "nolog", "+o", "nolog"][..], "nolog off"),
    ] {
        let out = shell(home.path())
            .args(options)
            .args(["-ec", script])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(0), "{out:?}");
        assert!(out.stderr.is_empty(), "{out:?}");
        let text = String::from_utf8(out.stdout).unwrap();
        let lines: Vec<_> = text
            .lines()
            .filter(|line| line.contains("nolog") || line.starts_with("flags:"))
            .collect();
        assert_eq!(
            lines,
            [initial, "nolog on", "nolog off", "set -o nolog", "flags:e"]
        );
    }
}

#[test]
fn monitor_and_notify_named_and_short_options_share_state() {
    let home = tempfile::tempdir().unwrap();
    let script = r#"
printf '%s\n' "$-"
set -o monitor; set -o notify; printf '%s\n' "$-"
set +m; set +b; printf '%s\n' "$-"
set -mb; set +o monitor; set +o notify; printf '%s\n' "$-"
"#;
    for (args, expected) in [
        (vec!["-c", script], "\nbm\n\n\n"),
        (vec!["-ic", script], "im\nbim\ni\ni\n"),
        (vec!["-b", "+m", "-ic", script], "bi\nbim\ni\ni\n"),
    ] {
        let out = shell(home.path()).args(args).output().unwrap();
        assert_eq!(out.status.code(), Some(0), "{out:?}");
        assert!(out.stderr.is_empty(), "{out:?}");
        assert_eq!(out.stdout, expected.as_bytes());
    }
}

#[test]
fn plainprompt_can_be_enabled_before_interactive_input() {
    let home = tempfile::tempdir().unwrap();
    let mut child = shell(home.path())
        .env("PS1", "plain> ")
        .args(["-o", "plainprompt", "-is"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"history() { printf 'function:%s\\n' \"$1\"; }\nhistory status\nexit\n")
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert_eq!(out.stdout, b"function:status\n");
    assert_eq!(out.stderr, b"plain> plain> plain> ");
}

#[test]
fn isolated_sh_entry_runs_portable_code_in_each_input_mode() {
    let home = tempfile::tempdir().unwrap();
    let entry = home.path().join("sh");
    symlink(shell_binary::path(), &entry).unwrap();
    let script = home.path().join("script");
    let source = "set -f\nshow() { printf '%s:%s\\n' \"$0\" \"$1\"; }\nvalue=$(printf '%s' \"$1\")\nshow \"$value\"\n";
    fs::write(&script, source).unwrap();
    for (mode, expected_name) in [
        ("command", "name"),
        ("file", "./script"),
        ("stdin", entry.to_str().unwrap()),
    ] {
        let mut cmd = Command::new(&entry);
        cmd.env_clear()
            .env("HOME", home.path())
            .env("PATH", "/usr/bin:/bin")
            .env("LC_ALL", "POSIX")
            .current_dir(home.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        match mode {
            "command" => cmd.args(["-c", source, "name", "a * b"]),
            "file" => cmd.args(["./script", "a * b"]),
            "stdin" => cmd.args(["-s", "a * b"]),
            _ => unreachable!(),
        };
        let mut child = cmd.spawn().unwrap();
        if mode == "stdin" {
            child
                .stdin
                .take()
                .unwrap()
                .write_all(source.as_bytes())
                .unwrap();
        }
        let out = child.wait_with_output().unwrap();
        assert_eq!(out.status.code(), Some(0), "{mode}: {out:?}");
        assert_eq!(
            out.stdout,
            format!("{expected_name}:a * b\n").as_bytes(),
            "{mode}"
        );
        assert!(out.stderr.is_empty(), "{mode}: {out:?}");
    }
}

#[test]
fn blank_or_comment_only_scripts_do_not_inherit_startup_failure_status() {
    let home = tempfile::tempdir().unwrap();
    fs::write(home.path().join(".zledshrc"), "false\n").unwrap();
    for source in ["\t \n", " # comment only\n\n"] {
        fs::write(home.path().join("script"), source).unwrap();
        for args in [["-ic", source], ["-i", "./script"]] {
            let out = shell(home.path()).args(args).output().unwrap();
            assert_eq!(out.status.code(), Some(0), "{args:?}: {out:?}");
            assert!(
                out.stdout.is_empty() && out.stderr.is_empty(),
                "{args:?}: {out:?}"
            );
        }
        let out = shell(home.path())
            .args(["-is"])
            .env("PS1", "p> ")
            .stdin(File::open(home.path().join("script")).unwrap())
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(0), "{out:?}");
        assert!(out.stdout.is_empty(), "{out:?}");
        assert_eq!(out.stderr, b"p> ".repeat(source.lines().count() + 1));
    }
    let out = shell(home.path())
        .args(["-ic", "# comment\nprintf '%s' \"$?\"\n"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert_eq!(out.stdout, b"1");
    assert!(out.stderr.is_empty(), "{out:?}");
}

// sh OPTIONS: leading plus reverses the option letters derived from set.
#[test]
fn invocation_accepts_each_set_option_with_either_sign() {
    let home = tempfile::tempdir().unwrap();
    for flag in ['a', 'b', 'C', 'e', 'f', 'h', 'm', 'u', 'v', 'x'] {
        // Avoid relying on the order of option letters or on -c appearing in $-.
        let script = format!("case $- in *{flag}*) printf enabled;; *) printf disabled;; esac");
        let enable = format!("-{flag}");
        let disable = format!("+{flag}");
        for (flags, expected) in [
            (&[enable.as_str()][..], "enabled"),
            (&[&enable[..], &disable][..], "disabled"),
        ] {
            let output = shell(home.path())
                .args(flags)
                .args(["-c", &script])
                .output()
                .unwrap();
            assert_eq!(output.status.code(), Some(0), "{flags:?}: {output:?}");
            assert_eq!(output.stdout, expected.as_bytes(), "{flags:?}: {output:?}");
            if !matches!((flag, expected), ('v' | 'x', "enabled")) {
                assert!(output.stderr.is_empty(), "{flags:?}: {output:?}");
            }
        }
    }
    for (flags, expected) in [
        (&["-n"][..], &b""[..]),
        (&["-n", "+n"][..], &b"executed"[..]),
    ] {
        let output = shell(home.path())
            .args(flags)
            .args(["-c", "printf executed"])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(0), "{flags:?}: {output:?}");
        assert_eq!(output.stdout, expected, "{flags:?}: {output:?}");
        assert!(output.stderr.is_empty(), "{flags:?}: {output:?}");
    }
}

// XSH system() invokes the shell as `sh -c -- command`. A command string
// beginning with a hyphen must not be interpreted as another shell option.
#[test]
fn system_style_invocation_preserves_a_hyphen_leading_command_operand() {
    let home = tempfile::tempdir().unwrap();
    let utility = home.path().join("-dash");
    fs::write(&utility, "printf '%s:%s' \"$1\" \"$2\"; exit 37\n").unwrap();
    fs::set_permissions(&utility, fs::Permissions::from_mode(0o700)).unwrap();
    let out = shell(home.path())
        .arg0("sh")
        .env("PATH", ".:/usr/bin:/bin")
        .args(["-c", "--", "-dash \"$0\" 'one two'"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(37), "{out:?}");
    assert_eq!(out.stdout, b"sh:one two");
    assert!(out.stderr.is_empty(), "{out:?}");
}
