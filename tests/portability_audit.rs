use std::{fs, process::Command};

#[path = "fixtures/shell_binary.rs"]
mod shell_binary;

fn shell(home: &std::path::Path) -> Command {
    let mut command = Command::new(shell_binary::path());
    command.env_clear().env("HOME", home).current_dir(home);
    command
}

#[test]
fn positional_arguments_preserve_bytes_across_shell_workers() {
    use std::os::unix::ffi::OsStrExt;

    let home = tempfile::tempdir().unwrap();
    let output = shell(home.path())
        .args([
            "-c",
            r#"/usr/bin/printf '<%s>' "$1"; ( /usr/bin/printf '<%s>' "$@" ) | /bin/cat"#,
            "name",
        ])
        .arg(std::ffi::OsStr::from_bytes(b"\xff *"))
        .args(["", "café"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"<\xff *><\xff *><><caf\xc3\xa9>");
    assert!(output.stderr.is_empty(), "{output:?}");
}

#[test]
fn read_and_substitution_preserve_non_utf8_values() {
    let home = tempfile::tempdir().unwrap();
    fs::write(home.path().join("bytes"), b"\xff:part two\nvalid\n").unwrap();
    fs::write(home.path().join("capture"), b"one \xfe\n\n").unwrap();
    let output = shell(home.path())
        .args(["-c", r#"IFS=: read -r first rest; read -r next; /usr/bin/printf '<%s>' "$first" "$rest" "$next"; result=$(/bin/cat capture); /usr/bin/printf '<%s>' "$result" $result"#])
        .stdin(fs::File::open(home.path().join("bytes")).unwrap())
        .output().unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        output.stdout,
        b"<\xff><part two><valid><one \xfe><one><\xfe>"
    );
    assert!(output.stderr.is_empty(), "{output:?}");
}

#[test]
fn pathname_expansion_passes_exact_filename_bytes_in_each_execution_scope() {
    use std::os::unix::ffi::OsStrExt;

    let home = tempfile::tempdir().unwrap();
    // Include a space and a metacharacter to catch re-splitting and re-globbing.
    let name = std::ffi::OsStr::from_bytes(b"f\xff *");
    if let Err(error) = fs::write(home.path().join(name), "") {
        #[cfg(target_os = "macos")]
        if error.raw_os_error() == Some(libc::EILSEQ) {
            eprintln!("filesystem rejected the non-UTF-8 fixture: {error}");
            return;
        }
        panic!("cannot create non-UTF-8 pathname: {error}");
    }
    fs::write(home.path().join("fa"), "").unwrap();
    fs::create_dir(home.path().join("nested")).unwrap();
    fs::write(home.path().join("nested").join(name), "").unwrap();
    for (source, expected) in [
        (r#"/usr/bin/printf '<%s>' f*"#, b"<fa><f\xff *>".as_slice()),
        (
            r#"/usr/bin/printf '<%s>' f* | /bin/cat"#,
            b"<fa><f\xff *>".as_slice(),
        ),
        (
            r#"( command /usr/bin/printf '<%s>' f* )"#,
            b"<fa><f\xff *>".as_slice(),
        ),
        (
            r#"exec /usr/bin/printf '<%s>' f*"#,
            b"<fa><f\xff *>".as_slice(),
        ),
        (
            r#"set -o globstar; /usr/bin/printf '<%s>' **/f*"#,
            b"<fa><f\xff *><nested/f\xff *>".as_slice(),
        ),
    ] {
        let output = shell(home.path()).args(["-c", source]).output().unwrap();
        assert!(output.status.success(), "{source}: {output:?}");
        assert_eq!(output.stdout, expected, "{source}");
        assert!(output.stderr.is_empty(), "{source}: {output:?}");
    }
}

fn installed_utf8_locale() -> Option<&'static str> {
    ["en_US.UTF-8", "C.UTF-8"].into_iter().find(|name| {
        let name = std::ffi::CString::new(*name).unwrap();
        let locale =
            unsafe { libc::newlocale(libc::LC_CTYPE_MASK, name.as_ptr(), std::ptr::null_mut()) };
        if locale.is_null() {
            return false;
        }
        unsafe { libc::freelocale(locale) };
        true
    })
}

#[test]
fn locale_selects_character_matching_with_lc_all_precedence() {
    let home = tempfile::tempdir().unwrap();
    fs::write(home.path().join("é.txt"), "").unwrap();
    let source = r#"
case é in [[:alpha:]]) printf 'alpha\n';; *) printf 'not-alpha\n';; esac
printf '%s\n' ?.txt
word=étail
printf '%s\n' "${word#?}"
"#;
    for (all, expected) in [
        ("C", "not-alpha\n?.txt\nétail\n"),
        ("", "alpha\né.txt\ntail\n"),
    ] {
        let locale = installed_utf8_locale();
        if all.is_empty() && locale.is_none() {
            eprintln!("no supported UTF-8 locale installed");
            continue;
        }
        let output = shell(home.path())
            .env("LC_ALL", all)
            .env("LC_CTYPE", locale.unwrap_or("C"))
            .args(["-c", source])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(output.stdout, expected.as_bytes(), "LC_ALL={all:?}");
        assert!(output.stderr.is_empty(), "{output:?}");
    }
}

// §2.5.3: a live locale change affects expansion, not source tokenization.
#[test]
fn changing_lc_ctype_changes_expansion_without_reinterpreting_utf8_source() {
    let Some(locale) = installed_utf8_locale() else {
        eprintln!("no supported UTF-8 LC_CTYPE fixture installed");
        return;
    };
    let home = tempfile::tempdir().unwrap();
    fs::write(
        home.path().join("source"),
        r#"word=é
printf '%s:%s\n' é "${#word}"
LC_CTYPE=C
printf '%s:%s\n' é "${#word}"
(printf '%s:%s\n' é "${#word}")
"#,
    )
    .unwrap();
    let out = shell(home.path())
        .env_remove("LC_ALL")
        .env("LC_CTYPE", locale)
        .arg("source")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{locale}: {out:?}");
    assert_eq!(out.stdout, "é:1\né:2\né:2\n".as_bytes());
    assert!(out.stderr.is_empty(), "{out:?}");
}

#[test]
fn pathname_order_follows_collation_category() {
    use std::io::Write;
    use std::process::Stdio;
    let home = tempfile::tempdir().unwrap();
    let names = "z.txt\na.txt\né.txt\n";
    for name in names.lines() {
        fs::write(home.path().join(name), "").unwrap();
    }
    for locale in [Some("C"), installed_utf8_locale()] {
        let Some(locale) = locale else {
            eprintln!("no supported non-C collation fixture");
            continue;
        };
        let mut sort = Command::new("/usr/bin/sort")
            .env_clear()
            .env("LC_COLLATE", locale)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        sort.stdin
            .take()
            .unwrap()
            .write_all(names.as_bytes())
            .unwrap();
        let expected = sort.wait_with_output().unwrap();
        assert!(expected.status.success());
        let output = shell(home.path())
            .env("LC_COLLATE", locale)
            .args(["-c", "printf '%s\\n' *.txt"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(output.stdout, expected.stdout, "{locale}");
        assert!(output.stderr.is_empty(), "{output:?}");
    }
}

#[test]
fn noninteractive_modes_do_not_load_startup_files() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    fs::create_dir(home.join(".kward")).unwrap();
    for file in [".kward/zledshrc", ".zledshrc", "env"] {
        fs::write(home.join(file), "printf unexpected; exit 81\n").unwrap();
    }
    fs::write(home.join("script"), "printf script\n").unwrap();
    for (args, stdout) in [
        (&["-c", "printf command"][..], b"command".as_slice()),
        (&["script"], b"script".as_slice()),
        (&["-s"], b"script".as_slice()),
    ] {
        let output = shell(home)
            .env("ENV", home.join("env"))
            .stdin(fs::File::open(home.join("script")).unwrap())
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(output.stdout, stdout);
        assert!(output.stderr.is_empty(), "{output:?}");
    }
}

#[test]
fn input_accepts_long_lines_but_reports_descriptor_limits() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let expected = "x".repeat(128 * 1024);
    // Keep the large operand inside the shell; external argv has its own limits.
    fs::write(home.join("long"), format!("print -rn -- '{expected}'\n")).unwrap();
    let output = shell(home).arg("long").output().unwrap();
    assert!(output.status.success(), "{:?}", output.stderr);
    assert_eq!(output.stdout, expected.as_bytes());
    assert!(output.stderr.is_empty());

    let output = shell(home)
        .args(["-c", "printf unexpected 10> file"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(output.stdout.is_empty());
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("only descriptors 0 through 9 are supported"),
        "{output:?}"
    );
    assert!(!home.join("file").exists());
}

#[test]
fn executable_data_and_missing_interpreters_do_not_fall_back_to_scripts() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    for (name, content) in [
        ("binary", b"\0not-an-executable".as_slice()),
        (
            "bad-interpreter",
            b"#!./missing-interpreter\nprintf unexpected > marker\n".as_slice(),
        ),
    ] {
        let path = home.join(name);
        fs::write(&path, content).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }
    fs::write(home.join("not-executable"), b"printf unexpected > marker\n").unwrap();
    for (name, status, diagnostic) in [
        ("binary", 126, "cannot execute"),
        ("bad-interpreter", 126, "cannot execute"),
        ("not-executable", 126, "cannot execute"),
        ("missing", 127, "command not found"),
    ] {
        let output = shell(home)
            .args(["-c", &format!("./{name}")])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(status), "{name}: {output:?}");
        assert!(output.stdout.is_empty());
        assert_eq!(
            output.stderr,
            format!("zledsh: ./{name}: {diagnostic}\n").as_bytes()
        );
    }
    assert!(!home.join("marker").exists());
}

#[test]
fn scalar_assignments_and_exports_preserve_native_values() {
    use std::os::unix::ffi::OsStrExt;
    let home = tempfile::tempdir().unwrap();
    let output = shell(home.path())
        .env("INPUT", std::ffi::OsStr::from_bytes(b"a\xff b"))
        .args(["-c", r#"first=$INPUT; export SECOND="$first"; ( /usr/bin/printenv SECOND ); /usr/bin/printf '<%s>' "$first""#])
        .output().unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"a\xff b\n<a\xff b>");
    assert!(output.stderr.is_empty(), "{output:?}");
}

#[test]
fn redirects_use_native_path_bytes() {
    use std::os::unix::ffi::OsStrExt;
    let home = tempfile::tempdir().unwrap();
    let path = std::ffi::OsStr::from_bytes(b"file\xff");
    if let Err(error) = fs::write(home.path().join(path), "seed") {
        #[cfg(target_os = "macos")]
        if error.raw_os_error() == Some(libc::EILSEQ) {
            eprintln!("filesystem rejected non-UTF-8 filename: {error}");
            return;
        }
        panic!("{error}");
    }
    fs::write(home.path().join("names"), b"file\xff\n").unwrap();
    let output = shell(home.path())
        .args([
            "-c",
            r#"
read -r path < names
/bin/cat < "$path"
printf append >> "$path"
/bin/cat <> "$path"
printf replace > "$path"
set -C
printf force >| "$path"
/bin/cat < "$path"
"#,
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"seedseedappendforce");
    assert!(output.stderr.is_empty(), "{output:?}");
    assert_eq!(fs::read(home.path().join(path)).unwrap(), b"force");
}

#[test]
fn here_inputs_preserve_expanded_bytes() {
    use std::os::unix::ffi::OsStrExt;
    let home = tempfile::tempdir().unwrap();
    let result = shell(home.path())
        .env("VALUE", std::ffi::OsStr::from_bytes(b"a\xff b"))
        .args([
            "-c",
            "/bin/cat <<EOF\n<$VALUE>\nEOF\n/bin/cat <<< \"$VALUE\"\n",
        ])
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    assert_eq!(result.stdout, b"<a\xff b>\na\xff b\n");
    assert!(result.stderr.is_empty(), "{result:?}");
}

#[test]
fn directory_builtins_keep_native_path_bytes() {
    use std::os::unix::ffi::OsStrExt;
    let home = tempfile::tempdir().unwrap();
    let base = home.path().canonicalize().unwrap();
    let child = base.join(std::ffi::OsStr::from_bytes(b"dir\xff"));
    if let Err(error) = fs::create_dir(&child) {
        #[cfg(target_os = "macos")]
        if error.raw_os_error() == Some(libc::EILSEQ) {
            eprintln!("filesystem rejected non-UTF-8 directory: {error}");
            return;
        }
        panic!("{error}");
    }
    let output = shell(&base)
        .env("DEST", &child)
        .args([
            "-c",
            r#"
cd -L "$DEST" && pwd -L && pwd -P && /usr/bin/printenv PWD && cd - && /usr/bin/printenv OLDPWD
"#,
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let mut expected = Vec::new();
    for path in [&child, &child, &child, &base, &child] {
        expected.extend_from_slice(path.as_os_str().as_bytes());
        expected.push(b'\n');
    }
    assert_eq!(output.stdout, expected);
    assert!(output.stderr.is_empty(), "{output:?}");
}

#[test]
fn function_calls_and_set_forward_byte_positionals() {
    use std::os::unix::ffi::OsStrExt;
    let home = tempfile::tempdir().unwrap();
    let output = shell(home.path())
        .env("VALUE", std::ffi::OsStr::from_bytes(b"v\xff"))
        .args([
            "-c",
            r#"
f() { /usr/bin/printf '<%s>' "$@"; set -- "$2"; /usr/bin/printf '<%s>' "$1"; }
set -- "$VALUE" ''
f "$@"
/usr/bin/printf '<%s>' "$@"
"#,
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"<v\xff><><><v\xff><>");
    assert!(output.stderr.is_empty(), "{output:?}");
}

#[test]
fn for_loops_keep_explicit_and_implicit_byte_values() {
    use std::os::unix::ffi::OsStrExt;
    let home = tempfile::tempdir().unwrap();
    let output = shell(home.path())
        .env("VALUE", std::ffi::OsStr::from_bytes(b"v\xff *"))
        .args([
            "-c",
            r#"for value in "$VALUE" ''; do /usr/bin/printf '<%s>' "$value"; done
set -- "$VALUE" ''
for value; do /usr/bin/printf '<%s>' "$value"; done"#,
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"<v\xff *><><v\xff *><>");
    assert!(output.stderr.is_empty(), "{output:?}");
}

#[test]
fn path_printf_preserves_percent_s_bytes_in_redirections_and_pipelines() {
    use std::os::unix::ffi::OsStrExt;
    let home = tempfile::tempdir().unwrap();
    let output = shell(home.path())
        .env("PATH", "/usr/bin:/bin")
        .env("LC_ALL", "C")
        .env("VALUE", std::ffi::OsStr::from_bytes(b"v\xff"))
        .args([
            "-e",
            "-o",
            "pipefail",
            "-c",
            r#"printf '<%s>' text "$VALUE" '' > result
printf '%s' "$VALUE" | /bin/cat"#,
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(output.stdout, b"v\xff");
    assert!(output.stderr.is_empty(), "{output:?}");
    assert_eq!(
        fs::read(home.path().join("result")).unwrap(),
        b"<text><v\xff><>"
    );
}

#[test]
fn arithmetic_rejects_non_text_values_only_when_read() {
    use std::os::unix::ffi::OsStrExt;
    let home = tempfile::tempdir().unwrap();
    let output = shell(home.path())
        .env("VALUE", std::ffi::OsStr::from_bytes(b"\xff"))
        .args([
            "-c",
            r#"printf '%s\n' "$((0 && VALUE))"; printf '%s\n' "$((VALUE + 1))"; printf unexpected"#,
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert_eq!(output.stdout, b"0\n");
    assert_eq!(
        output.stderr,
        b"zledsh: arithmetic expansion: arithmetic variable is not an integer\n"
    );
}

#[test]
fn enoexec_interprets_text_in_zledsh_for_paths_and_path_searches() {
    use std::os::unix::{ffi::OsStrExt, fs::PermissionsExt};

    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    fs::create_dir(home.join("bin")).unwrap();
    let path = home.join("bin/script");
    fs::write(
        &path,
        br#"read -r stdin
print -r -- "$0|$1|$VALUE|$stdin"
/usr/bin/printf '%s' "$2" >&3
exit 17
"#,
    )
    .unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(home.join("input"), b"standard input\n").unwrap();
    fs::write(home.join(".zledshrc"), "print unexpected startup\n").unwrap();
    for (source, expected_name, value) in [
        (
            r#"VALUE=explicit ./bin/script 'one arg' "$1" <input 3>record"#,
            "./bin/script",
            "explicit",
        ),
        (
            r#"VALUE=searched script 'one arg' "$1" <input 3>record"#,
            "bin/script",
            "searched",
        ),
        (
            r#"VALUE=pipeline script 'one arg' "$1" <input 3>record | /bin/cat; exit "$?""#,
            "bin/script",
            "pipeline",
        ),
        (
            r#"export VALUE=replaced; exec script 'one arg' "$1" <input 3>record; print wrong"#,
            "bin/script",
            "replaced",
        ),
    ] {
        let output = shell(home)
            .env("PATH", "bin")
            .args(["-o", "pipefail", "-c", source, "fixture"])
            .arg(std::ffi::OsStr::from_bytes(b"native\xff"))
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(17), "{source}: {output:?}");
        assert_eq!(
            output.stdout,
            format!("{expected_name}|one arg|{value}|standard input\n").as_bytes()
        );
        assert!(output.stderr.is_empty(), "{source}: {output:?}");
        assert_eq!(fs::read(home.join("record")).unwrap(), b"native\xff");
    }
}

#[test]
fn invocation_name_preserves_native_bytes_in_workers() {
    use std::os::unix::ffi::OsStrExt;

    let dir = tempfile::tempdir().unwrap();
    let output = shell(dir.path())
        .args(["-c", r#"printf '<%s>|%s' "$0" "$(printf '%s' "${0}")""#])
        .arg(std::ffi::OsStr::from_bytes(b"name\xff"))
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(output.stdout, b"<name\xff>|name\xff");
    assert!(output.stderr.is_empty(), "{output:?}");
}

#[cfg(target_os = "linux")]
#[test]
fn native_script_paths_work_with_named_input_and_enoexec() {
    use std::os::unix::{ffi::OsStrExt, fs::PermissionsExt};

    let dir = tempfile::tempdir().unwrap();
    let name = std::ffi::OsStr::from_bytes(b"./script\xff");
    let path = dir.path().join(name);
    fs::write(&path, br#"printf '%s|%s' "$0" "${0}""#).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    for output in [
        shell(dir.path()).arg(name).output().unwrap(),
        shell(dir.path())
            .args(["-c", r#""$1""#, "fixture"])
            .arg(name)
            .output()
            .unwrap(),
    ] {
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        assert_eq!(output.stdout, b"./script\xff|./script\xff");
        assert!(output.stderr.is_empty(), "{output:?}");
    }
}

// XBD 6.2: C and POSIX treat each high byte as a character, even when
// adjacent bytes happen to form a valid UTF-8 character.
#[test]
fn posix_source_preserves_all_high_bytes_across_input_modes() {
    use std::os::unix::ffi::OsStrExt;

    let high_bytes: Vec<u8> = (0x80..=0xff).collect();
    let source = [
        b"word='".as_slice(),
        &high_bytes,
        b"'\nutf8='\xc3\xa9'\nprintf '%s:%s\\n' \"${#word}\" \"${#utf8}\"\n(printf '%s' \"$word\" > artifact)\n",
    ]
    .concat();

    for locale in ["C", "POSIX"] {
        for mode in ["command", "file", "stdin"] {
            let home = tempfile::tempdir().unwrap();
            let path = home.path().join("script");
            fs::write(&path, &source).unwrap();
            let mut cmd = shell(home.path());
            cmd.env("LC_ALL", locale)
                .env("LC_CTYPE", "en_US.UTF-8")
                .env("PATH", "/usr/bin:/bin")
                .arg("-e");
            match mode {
                "command" => cmd.arg("-c").arg(std::ffi::OsStr::from_bytes(&source)),
                "file" => cmd.arg("script"),
                _ => cmd.arg("-s").stdin(fs::File::open(&path).unwrap()),
            };
            let out = cmd.output().unwrap();
            assert_eq!(out.status.code(), Some(0), "{mode}, {locale}: {out:?}");
            assert_eq!(out.stdout, b"128:2\n", "{mode}, {locale}");
            assert!(out.stderr.is_empty(), "{mode}, {locale}: {out:?}");
            assert_eq!(fs::read(home.path().join("artifact")).unwrap(), high_bytes);
        }
    }
}

#[test]
fn posix_source_stays_byte_oriented_after_switching_expansion_to_utf8() {
    let Some(utf8) = installed_utf8_locale() else {
        eprintln!("no supported UTF-8 LC_CTYPE fixture installed");
        return;
    };
    let home = tempfile::tempdir().unwrap();
    let source = b"word='\xc3\xa9'\nprintf '%s\\n' \"${#word}\"\nLC_CTYPE=$1\nprintf '%s:%s\\n' \"$(printf '%s' '\xe9')\" \"${#word}\"\n";
    fs::write(home.path().join("script"), source).unwrap();
    let out = shell(home.path())
        .env("LC_CTYPE", "POSIX")
        .env("PATH", "/usr/bin:/bin")
        .args(["-e", "script", utf8])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{utf8}: {out:?}");
    assert_eq!(out.stdout, b"2\n\xe9:1\n");
    assert!(out.stderr.is_empty(), "{out:?}");
}

fn installed_latin1_locale() -> Option<&'static str> {
    ["en_US.ISO8859-1", "en_US.iso88591"]
        .into_iter()
        .find(|name| {
            let name = std::ffi::CString::new(*name).unwrap();
            let handle = unsafe {
                libc::newlocale(libc::LC_CTYPE_MASK, name.as_ptr(), std::ptr::null_mut())
            };
            if handle.is_null() {
                return false;
            }
            unsafe { libc::freelocale(handle) };
            true
        })
}

#[test]
fn eval_joins_native_source_and_retains_status_and_state() {
    use std::os::unix::ffi::OsStrExt;

    let latin1 = installed_latin1_locale();
    if latin1.is_none() {
        eprintln!("no ISO-8859-1 LC_CTYPE fixture installed");
    }
    for locale in [Some("C"), latin1].into_iter().flatten() {
        let home = tempfile::tempdir().unwrap();
        let out = shell(home.path())
            .env("LC_ALL", locale)
            .env("PATH", "/usr/bin:/bin")
            .args([
                "-c",
                r#"eval 'value="left' "$1" 'right"; printf "<%s>" "$value"; (exit 19)'
result=$?
printf '[%s]' "$value"
exit "$result""#,
                "fixture",
            ])
            .arg(std::ffi::OsStr::from_bytes(b"\xe9"))
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(19), "{locale}: {out:?}");
        assert_eq!(
            out.stdout, b"<left \xe9 right>[left \xe9 right]",
            "{locale}"
        );
        assert!(out.stderr.is_empty(), "{locale}: {out:?}");
    }
}

#[test]
fn eval_rejects_invalid_source_in_a_utf8_locale() {
    use std::os::unix::ffi::OsStrExt;

    let Some(locale) = installed_utf8_locale() else {
        eprintln!("no supported UTF-8 LC_CTYPE fixture installed");
        return;
    };
    let home = tempfile::tempdir().unwrap();
    let out = shell(home.path())
        .env("LC_ALL", locale)
        .args(["-c", r#"eval "$1"; printf unexpected"#, "fixture"])
        .arg(std::ffi::OsStr::from_bytes(b": > marker; printf '\xe9'"))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert!(out.stdout.is_empty(), "{out:?}");
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(
        error.contains("eval:") && error.contains("UTF-8"),
        "{out:?}"
    );
    assert!(!home.path().join("marker").exists());
}

#[test]
fn dot_opens_native_paths_explicitly_and_on_path() {
    use std::os::unix::ffi::OsStrExt;

    let home = tempfile::tempdir().unwrap();
    let tools = home.path().join("tools");
    fs::create_dir(&tools).unwrap();
    let name = std::ffi::OsStr::from_bytes(b"-setup\xe9");
    if let Err(error) = fs::write(
        tools.join(name),
        b"state='caf\xe9'\nprintf '<%s>' \"$state\"\nreturn 17\n",
    ) {
        #[cfg(target_os = "macos")]
        if error.raw_os_error() == Some(libc::EILSEQ) {
            eprintln!("filesystem rejected the non-UTF-8 dot fixture: {error}");
            return;
        }
        panic!("cannot create native dot fixture: {error}");
    }
    for (mode, source) in [
        ("explicit", r#". "./tools/$1""#),
        ("PATH lookup", r#". -- "$1""#),
    ] {
        let source = format!("{source}\nresult=$?\nprintf '[%s]' \"$state\"\nexit \"$result\"");
        let out = shell(home.path())
            .env("LC_ALL", "C")
            .env("PATH", "missing:tools:/usr/bin:/bin")
            .args(["-c", &source, "fixture"])
            .arg(name)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(17), "{mode}: {out:?}");
        assert_eq!(out.stdout, b"<caf\xe9>[caf\xe9]", "{mode}");
        assert!(out.stderr.is_empty(), "{mode}: {out:?}");
    }
}

#[test]
fn legacy_source_bytes_follow_startup_lc_ctype_across_input_modes_and_workers() {
    use std::io::Write;
    use std::os::unix::ffi::OsStrExt;
    use std::process::Stdio;

    let Some(locale) = installed_latin1_locale() else {
        eprintln!("no ISO-8859-1 LC_CTYPE fixture installed");
        return;
    };
    let home = tempfile::tempdir().unwrap();
    let source = b"word=caf\xe9\nprintf '%s:%s\\n' \"$word\" \"${#word}\"\nexport LC_CTYPE=C\nprintf '%s:%s\\n' caf\xe9 \"$(printf '%s' caf\xe9)\"\n. ./sourced\n/bin/cat <<$'\\351'\nbody:\xe9\n\xe9\n";
    fs::write(home.path().join("script"), source).unwrap();
    fs::write(home.path().join("sourced"), b"printf '%s\\n' $'caf\xe9'\n").unwrap();
    for mode in ["command", "file", "stdin"] {
        let mut cmd = shell(home.path());
        cmd.env("LC_CTYPE", locale)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        match mode {
            "command" => {
                cmd.arg("-c").arg(std::ffi::OsStr::from_bytes(source));
            }
            "file" => {
                cmd.arg("script");
            }
            _ => {
                cmd.arg("-s").stdin(Stdio::piped());
            }
        }
        let mut child = cmd.spawn().unwrap();
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(source).unwrap();
        }
        let out = child.wait_with_output().unwrap();
        assert_eq!(out.status.code(), Some(0), "{mode} {locale}: {out:?}");
        assert_eq!(
            out.stdout, b"caf\xe9:4\ncaf\xe9:caf\xe9\ncaf\xe9\nbody:\xe9\n",
            "{mode}: {out:?}"
        );
        assert!(out.stderr.is_empty(), "{mode}: {out:?}");
    }

    let fresh = shell(home.path())
        .env("LC_CTYPE", "C")
        .args(["-c", "export LC_ALL=$2; exec \"$1\" ./sourced", "outer"])
        .arg(shell_binary::path())
        .arg(locale)
        .output()
        .unwrap();
    assert_eq!(fresh.status.code(), Some(0), "{fresh:?}");
    assert_eq!(fresh.stdout, b"caf\xe9\n");
    assert!(fresh.stderr.is_empty(), "{fresh:?}");
}

#[test]
fn lc_messages_localizes_parameter_diagnostics_without_translating_user_text() {
    let home = tempfile::tempdir().unwrap();
    let out = shell(home.path())
        .env("LANG", "fr_FR.UTF-8")
        .args([
            "-ic",
            concat!(
                "set -u\n",
                "printf '%s' \"$missing\"\n",
                "LC_MESSAGES=C\n",
                "printf '%s' \"${missing:?}\"\n",
                "LC_ALL=fr_CA.UTF-8\n",
                "readonly fixed=before; fixed=after\n",
                "printf '%s' \"${missing:?parameter is unset}\"\n",
                "printf '%s' \"$fixed\"\n",
            ),
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert_eq!(out.stdout, b"before");
    assert_eq!(
        out.stderr,
        concat!(
            "zledsh: erreur : missing: paramètre non défini\n",
            "zledsh: missing: parameter is unset or null\n",
            "zledsh: erreur : fixed: variable en lecture seule\n",
            "zledsh: erreur : missing: parameter is unset\n",
        )
        .as_bytes()
    );
}

#[test]
fn multibyte_source_trail_bytes_never_become_shell_syntax() {
    let Some(locale) = shift_jis_locale() else {
        return;
    };
    let home = tempfile::tempdir().unwrap();
    // The second byte of ソ is an ASCII backslash. Do not let it escape
    // the quote or newline, including inside a dollar-single-quoted word.
    fs::write(home.path().join("script"), b"word=\x83\x5c\nprintf '%s:%s\\n' \"$word\" \"${#word}\"\nLC_CTYPE=C\nprintf '%s:%s\\n' $'\x83\x5c' \"$(printf '%s' '\x83\x5c')\"\n/bin/cat <<$'\\203\\134'\nbody:\x83\x5c\n\x83\x5c\n").unwrap();
    let out = shell(home.path())
        .env("LC_CTYPE", locale)
        .arg("script")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{locale}: {out:?}");
    assert_eq!(
        out.stdout,
        b"\x83\x5c:1\n\x83\x5c:\x83\x5c\nbody:\x83\x5c\n"
    );
    assert!(out.stderr.is_empty(), "{out:?}");
}

fn shift_jis_locale() -> Option<&'static str> {
    let locale = ["ja_JP.SJIS", "ja_JP.sjis", "ja_JP.Shift_JIS"]
        .into_iter()
        .find(|name| {
            let name = std::ffi::CString::new(*name).unwrap();
            let handle = unsafe {
                libc::newlocale(libc::LC_CTYPE_MASK, name.as_ptr(), std::ptr::null_mut())
            };
            if handle.is_null() {
                return false;
            }
            unsafe { libc::freelocale(handle) };
            true
        });
    if locale.is_none() {
        eprintln!("no Shift-JIS LC_CTYPE fixture installed");
    }
    locale
}

#[test]
fn lc_messages_localizes_syntax_redirection_and_execution_diagnostics() {
    let home = tempfile::tempdir().unwrap();
    let out = shell(home.path())
        .env("LC_MESSAGES", "fr_FR.UTF-8")
        .args([
            "-ic",
            ")\n: < ./absent\n./absent\nLC_ALL=C\n./absent\nprintf reached\n",
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert_eq!(out.stdout, b"reached");
    assert_eq!(
        out.stderr,
        concat!(
            "zledsh: erreur : commande manquante dans le pipeline ou séparateur inattendu\n",
            "zledsh: erreur : ./absent: fichier ou répertoire introuvable\n",
            "zledsh: erreur : ./absent: commande introuvable\n",
            "zledsh: ./absent: command not found\n",
        )
        .as_bytes()
    );
}

#[test]
fn lexical_blank_class_stays_fixed_after_lc_ctype_changes() {
    let Some(locale) = installed_utf8_locale() else {
        return;
    };
    // Darwin and glibc can classify U+3000 differently. Use the host's
    // actual blank class as the oracle, not Unicode White_Space.
    unsafe extern "C" {
        fn iswblank(ch: u32) -> libc::c_int;
    }
    let name = std::ffi::CString::new(locale).unwrap();
    let handle =
        unsafe { libc::newlocale(libc::LC_CTYPE_MASK, name.as_ptr(), std::ptr::null_mut()) };
    assert!(!handle.is_null());
    let blank = unsafe {
        let old = libc::uselocale(handle);
        assert!(!old.is_null());
        let blank = iswblank(0x3000) != 0;
        libc::uselocale(old);
        libc::freelocale(handle);
        blank
    };
    let home = tempfile::tempdir().unwrap();
    let source = concat!(
        "printf '%s:%s\\n' a\u{3000}b\n",
        "LC_CTYPE=C\n",
        "( printf '%s:%s\\n' a\u{3000}b )\n",
        "printf '<%s>\\n' 'a\u{3000}b' a\\\u{3000}b\n",
    );
    let out = shell(home.path())
        .env("LC_CTYPE", locale)
        .args(["-c", source])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{locale}: {out:?}");
    let expected = if blank {
        "a:b\na:b\n"
    } else {
        "a\u{3000}b:\na\u{3000}b:\n"
    };
    assert_eq!(
        out.stdout,
        format!("{expected}<a\u{3000}b>\n<a\u{3000}b>\n").as_bytes()
    );
    assert!(out.stderr.is_empty(), "{out:?}");
}

#[test]
fn shift_jis_trail_backslash_is_not_an_ifs_separator_or_read_escape() {
    let Some(locale) = shift_jis_locale() else {
        return;
    };
    let home = tempfile::tempdir().unwrap();
    fs::write(home.path().join("data"), b"\x83\x5cX\\Y\n\x83\x5c\nlast\n").unwrap();
    let out = shell(home.path())
        .env("LC_ALL", locale)
        .args([
            "-c",
            r#"
IFS='\'
value=$'\203\134X\134Y'
set -- $value
printf '%s:<%s>:<%s>\n' "$#" "$1" "$2"
{
    read -r first rest
    printf 'raw:<%s>:<%s>\n' "$first" "$rest"
    read first
    printf 'cooked:<%s>\n' "$first"
    read last
    printf 'last:<%s>\n' "$last"
} < data
"#,
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{locale}: {out:?}");
    assert!(out.stderr.is_empty(), "{locale}: {out:?}");
    assert_eq!(
        out.stdout,
        b"2:<\x83\x5cX>:<Y>\nraw:<\x83\x5cX>:<Y>\ncooked:<\x83\x5c>\nlast:<last>\n"
    );
}

#[test]
fn trap_native_action_runs_and_replays_from_worker_listing() {
    use std::os::unix::ffi::OsStrExt;

    let home = tempfile::tempdir().unwrap();
    let source = b"trap 'printf \"<%s>\" \"caf\xe9\"' EXIT\nlisting=$(trap -p EXIT)\ntrap - EXIT\neval \"$listing\"\nexit 17\n";
    let out = shell(home.path())
        .env("LC_ALL", "C")
        .arg("-c")
        .arg(std::ffi::OsStr::from_bytes(source))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(17), "{out:?}");
    assert_eq!(out.stdout, b"<caf\xe9>");
    assert!(out.stderr.is_empty(), "{out:?}");
}

#[test]
fn getopts_preserves_attached_and_separate_native_arguments() {
    use std::os::unix::ffi::OsStrExt;

    let home = tempfile::tempdir().unwrap();
    let out = shell(home.path())
        .env("LC_ALL", "C")
        .args([
            "-c",
            r#"
scan() {
    OPTIND=1
    while getopts ax: opt "$@"; do
        printf '%s:%s:<%s>\n' "$OPTIND" "$opt" "${OPTARG-unset}"
    done
    printf 'end:%s\n' "$OPTIND"
}
OPTIND=1
while getopts ax: opt; do
    printf '%s:%s:<%s>\n' "$OPTIND" "$opt" "${OPTARG-unset}"
done
printf 'end:%s\n' "$OPTIND"
scan "$@"
"#,
            "fixture",
        ])
        .args([b"-ax\xe9".as_slice(), b"-x", b"\xff", b"\x80"].map(std::ffi::OsStr::from_bytes))
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        out.stdout,
        b"1:a:<unset>\n2:x:<\xe9>\n4:x:<\xff>\nend:4\n".repeat(2)
    );
    assert!(out.stderr.is_empty(), "{out:?}");
}

#[test]
fn alias_native_replacement_expands_and_replays() {
    use std::os::unix::ffi::OsStrExt;

    let home = tempfile::tempdir().unwrap();
    let source = b"alias greeting='printf \"<%s>\" \"caf\xe9\"'\ngreeting\nlisting=$(alias greeting)\nunalias greeting\neval \"alias $listing\"\ngreeting\n";
    let out = shell(home.path())
        .env("LC_ALL", "C")
        .arg("-c")
        .arg(std::ffi::OsStr::from_bytes(source))
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, b"<caf\xe9><caf\xe9>");
    assert!(out.stderr.is_empty(), "{out:?}");
}

#[test]
fn command_and_hash_round_trip_native_executable_names_and_paths() {
    use std::os::unix::{ffi::OsStrExt, fs::PermissionsExt};

    let home = tempfile::tempdir().unwrap();
    let native_dir = home.path().join(std::ffi::OsStr::from_bytes(b"tools\xe9"));
    if let Err(error) = fs::create_dir(&native_dir) {
        #[cfg(target_os = "macos")]
        if error.raw_os_error() == Some(libc::EILSEQ) {
            eprintln!("filesystem rejected the native lookup fixture: {error}");
            return;
        }
        panic!("cannot create native lookup fixture: {error}");
    }
    let name = std::ffi::OsStr::from_bytes(b"tool\xff");
    let executable = native_dir.join(name);
    let fallback = home.path().join(name);
    let staged = home.path().join("staged");
    for (file, output) in [(&staged, "native"), (&fallback, "fallback")] {
        fs::write(file, format!("printf '{output}\\n'\n")).unwrap();
        fs::set_permissions(file, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let path = std::env::join_paths([
        &native_dir,
        home.path(),
        std::path::Path::new("/usr/bin"),
        std::path::Path::new("/bin"),
    ])
    .unwrap();
    let out = shell(home.path())
        .env("LC_ALL", "C")
        .env("PATH", path)
        .args([
            "-c",
            r#"
command -v -- "$1" || exit 91
hash -- "$1" || exit 92
hash || exit 93
/bin/mv "$2" "$3" || exit 94
command -v -- "$1" || exit 96
( "$1" ) || exit 97
hash -r || exit 98
command -v -- "$1" || exit 99
"#,
            "fixture",
        ])
        .arg(name)
        .arg(&staged)
        .arg(&executable)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let mut expected = [fallback.as_os_str().as_bytes(), b"\n"].concat().repeat(3);
    expected.extend_from_slice(&[b"fallback\n", executable.as_os_str().as_bytes(), b"\n"].concat());
    assert_eq!(out.stdout, expected);
    assert!(out.stderr.is_empty(), "{out:?}");
}

#[test]
fn wait_selects_native_job_names_by_prefix_and_substring() {
    use std::os::unix::ffi::OsStrExt;

    let home = tempfile::tempdir().unwrap();
    // Distinct source bytes that render identically as lossy UTF-8 must not
    // make the selectors ambiguous. Exercise both pipeline and AND-OR labels.
    let source = [
        b"( : caf\xe9; exit 17 ) &\n( : caf\xff; exit 19 ) &\n".as_slice(),
        b"wait '%( : caf\xe9'; printf 'prefix:%s\\n' \"$?\"\n",
        b"wait '%?caf\xff'; printf 'substring:%s\\n' \"$?\"\n",
        b": log\xe9 && (exit 23) &\n: log\xff && (exit 29) &\n",
        b"wait '%?log\xff'; printf 'async:%s\\n' \"$?\"\n",
        b"wait '%: log\xe9'; printf 'async-prefix:%s\\n' \"$?\"\n",
    ]
    .concat();
    let out = shell(home.path())
        .env("LC_ALL", "C")
        .arg("-c")
        .arg(std::ffi::OsStr::from_bytes(&source))
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        out.stdout,
        b"prefix:17\nsubstring:19\nasync:29\nasync-prefix:23\n"
    );
    assert!(out.stderr.is_empty(), "{out:?}");
}

// XCU 2.14.3: equal locale weights fall back to POSIX byte ordering.
#[test]
fn pathname_collation_breaks_real_locale_ties_by_byte_order() {
    use std::ffi::CString;
    use std::fs::OpenOptions;

    let Some(locale) = installed_utf8_locale() else {
        eprintln!("no supported UTF-8 collation fixture installed");
        return;
    };
    // Darwin ignores soft hyphen; glibc gives these two unassigned code points
    // equal weights. Establish the tie independently before testing the shell.
    let (first, second) = if cfg!(target_os = "macos") {
        ("ax", "a\u{ad}x")
    } else {
        ("a\u{378}x", "a\u{379}x")
    };
    let first_key = CString::new(first).unwrap();
    let second_key = CString::new(second).unwrap();
    let locale_name = CString::new(locale).unwrap();
    let locale_handle = unsafe {
        libc::newlocale(
            libc::LC_ALL_MASK,
            locale_name.as_ptr(),
            std::ptr::null_mut(),
        )
    };
    assert!(!locale_handle.is_null());
    let equal = unsafe {
        let previous = libc::uselocale(locale_handle);
        assert!(!previous.is_null());
        let order = libc::strcoll(first_key.as_ptr(), second_key.as_ptr());
        libc::uselocale(previous);
        libc::freelocale(locale_handle);
        order
    };
    assert_eq!(equal, 0, "{locale}: fixture names should collate equally");

    let home = tempfile::tempdir().unwrap();
    for name in [first, second] {
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(home.path().join(name))
            .unwrap();
    }
    let output = shell(home.path())
        .env("LC_ALL", locale)
        .args(["-c", "printf '<%s>\\n' a*x"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    assert_eq!(output.stdout, format!("<{first}>\n<{second}>\n").as_bytes());
}
