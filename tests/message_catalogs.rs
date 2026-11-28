#![cfg(any(target_os = "macos", target_os = "linux"))]

use std::{fs, path::Path, process::Command};

fn catalog(path: &Path, messages: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let input = tempfile::NamedTempFile::new_in(path.parent().unwrap()).unwrap();
    fs::write(input.path(), format!("$set 1\n{messages}")).unwrap();
    let output = Command::new("gencat")
        .arg(path)
        .arg(input.path())
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
}

fn shell(home: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_zledsh"));
    command
        .env_clear()
        .env("HOME", home)
        .env("PATH", "/usr/bin:/bin")
        .current_dir(home);
    command
}

#[test]
fn shell_catalog_lookup_uses_live_locale_paths_and_native_worker_state() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path();
    catalog(
        &root.join("lang/en_US.UTF-8/zledsh.cat"),
        "1 lang: {detail}\n",
    );
    catalog(
        &root.join("lang/fr_FR.UTF-8/zledsh.cat"),
        "1 messages: {detail}\n2 introuvable-catalogue\n5 vide-catalogue\n",
    );
    catalog(&root.join("parts/de/DE/UTF-8/%zledsh"), "1 all: {detail}\n");
    catalog(&root.join("zledsh"), "1 cwd: {detail}\n");
    fs::write(root.join("invalid.cat"), "not a catalog\n").unwrap();
    let output = shell(root)
        .env("LANG", "en_US.UTF-8")
        .env("NLSPATH", "invalid.cat:lang/%L/%N.cat")
        .args([
            "-c",
            r#"
./absent
LC_MESSAGES=fr_FR.UTF-8
./absent | /bin/cat
( printf '%s' "${absent:?literal %s}" )
( printf '%s' "${absent:?}" )
NLSPATH='parts/%l/%t/%c/%%%N:lang/%L/%N.cat'
LC_ALL=de_DE.UTF-8@custom
./absent
LC_ALL=; LC_MESSAGES=; NLSPATH='missing::also-missing'
./absent
unset NLSPATH
./absent
"#,
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(127));
    assert!(output.stdout.is_empty());
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        concat!(
            "lang: ./absent: command not found\n",
            "messages: ./absent: introuvable-catalogue\n",
            "messages: absent: literal %s\n",
            "messages: absent: vide-catalogue\n",
            "all: ./absent: command not found\n",
            "cwd: ./absent: command not found\n",
            "zledsh: ./absent: command not found\n",
        )
    );
}

#[test]
fn shell_catalog_applies_to_startup_syntax_and_io_without_changing_status() {
    let home = tempfile::tempdir().unwrap();
    catalog(
        &home.path().join("zledsh.cat"),
        "1 shell: {detail}\n8 syntax [%s]: {detail}\n9 catalog file missing\n",
    );
    let startup = || {
        let mut command = shell(home.path());
        command.env("NLSPATH", "%N.cat");
        command
    };
    let missing = startup().arg("no-script").output().unwrap();
    assert_eq!(missing.status.code(), Some(127));
    assert!(missing.stdout.is_empty());
    assert_eq!(missing.stderr, b"shell: no-script: catalog file missing\n");
    let syntax = startup().args(["-c", "echo | | echo"]).output().unwrap();
    assert_eq!(syntax.status.code(), Some(2));
    assert!(syntax.stdout.is_empty());
    assert!(
        syntax.stderr.starts_with(b"shell: syntax [%s]: "),
        "{syntax:?}"
    );
}

#[test]
fn native_utility_catalogs_are_independent_and_preserve_diagnostic_streams() {
    let home = tempfile::tempdir().unwrap();
    for (name, source) in [
        ("alias", "alias missing"),
        ("bg", "bg"),
        ("cd", "cd missing"),
        ("command", "command -Z"),
        ("fc", "fc -l"),
        ("fg", "fg"),
        ("getopts", "getopts a opt -x; false"),
        ("hash", "hash missing-command"),
        ("jobs", "jobs %missing"),
        ("kill", "kill -s INVALID 0"),
        ("printf", "printf '%Q'"),
        ("pwd", "pwd -Z"),
        ("read", "read -Z name"),
        ("type", "type missing-command"),
        ("ulimit", "ulimit -Z"),
        ("umask", "umask not-a-mode"),
        ("unalias", "unalias missing"),
        (
            "wait",
            "/bin/sleep 1 & /bin/sleep 1 & wait %/bin/sleep; result=$?; wait; exit \"$result\"",
        ),
    ] {
        let file = home.path().join(format!("C/zledsh-{name}.cat"));
        catalog(&file, &format!("1 local-{name} %n: {{detail}}\n"));
        let output = shell(home.path())
            .env("NLSPATH", "%L/%N.cat")
            .args(["-c", source])
            .output()
            .unwrap();
        assert!(!output.status.success(), "{name}: {output:?}");
        if name != "getopts" {
            assert!(output.stdout.is_empty(), "{name}: {output:?}");
        }
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(
            stderr.starts_with(&format!("local-{name} %n: ")),
            "{name}: {stderr:?}"
        );
    }
    let output = shell(home.path())
        .args([
            "-c",
            r#"
NLSPATH='%L/%N.cat' cd missing 2>local
cd missing 2>default
printf '%s\n' unchanged
"#,
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"unchanged\n");
    assert!(output.stderr.is_empty());
    assert!(
        fs::read_to_string(home.path().join("local"))
            .unwrap()
            .starts_with("local-cd %n: ")
    );
    assert!(
        fs::read_to_string(home.path().join("default"))
            .unwrap()
            .starts_with("zledsh: cd: ")
    );
}

#[cfg(target_os = "linux")]
#[test]
fn catalog_overrides_are_ignored_with_mismatched_ids() {
    use std::os::unix::{fs::PermissionsExt, process::CommandExt};

    if unsafe { libc::geteuid() } != 0 {
        return; // Run as root in an isolated Linux test container.
    }
    let home = tempfile::tempdir().unwrap();
    fs::set_permissions(home.path(), fs::Permissions::from_mode(0o755)).unwrap();
    let file = home.path().join("zledsh.cat");
    catalog(&file, "1 custom: {detail}\n");
    fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
    for (uid, gid) in [(65534, 65534), (0, 65534), (65534, 0)] {
        let mut cmd = shell(home.path());
        cmd.env("NLSPATH", "%N.cat").args(["-c", "./missing"]);
        // The shell always launches with unprivileged effective IDs.
        unsafe {
            cmd.pre_exec(move || {
                if libc::setgroups(0, std::ptr::null()) == -1
                    || libc::setresgid(gid, 65534, 65534) == -1
                    || libc::setresuid(uid, 65534, 65534) == -1
                {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let output = cmd.output().unwrap();
        assert_eq!(output.status.code(), Some(127), "{output:?}");
        assert!(output.stdout.is_empty());
        let label = if uid == gid { "custom" } else { "zledsh" };
        assert_eq!(
            output.stderr,
            format!("{label}: ./missing: command not found\n").as_bytes()
        );
    }
}
