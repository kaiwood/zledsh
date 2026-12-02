//! Focused boundary checks for the Issue 8 shell audit.
use std::{fs, path::Path, process::Command};

#[path = "fixtures/shell_binary.rs"]
mod shell_binary;

fn shell(home: &Path) -> Command {
    let mut command = Command::new(shell_binary::path());
    command
        .current_dir(home)
        .env_clear()
        .env("HOME", home)
        .env("PATH", "/usr/bin:/bin")
        .env("LC_ALL", "C");
    command
}

fn check(home: &Path, source: &str, expected: &str) {
    let output = shell(home).args(["-c", source]).output().unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(output.stdout, expected.as_bytes());
    assert!(output.stderr.is_empty(), "{output:?}");
}

#[path = "posix_boundaries/execution.rs"]
mod execution;

#[path = "posix_boundaries/grammar_and_expansion.rs"]
mod grammar_and_expansion;

#[path = "posix_boundaries/jobs_and_signals.rs"]
mod jobs_and_signals;

#[path = "posix_boundaries/utilities.rs"]
mod utilities;

#[test]
fn printf_formats_decimal_natively() {
    let home = tempfile::tempdir().unwrap();
    check(home.path(), r"printf '%d\n' 42", "42\n");
}

#[test]
fn printf_reports_invalid_numbers_and_continues_formatting() {
    let home = tempfile::tempdir().unwrap();
    let output = shell(home.path())
        .args(["-c", r"printf '%d\n' 12junk 34"])
        .output()
        .unwrap();
    assert!(
        output.status.code().is_some_and(|code| code > 0),
        "{output:?}"
    );
    assert_eq!(output.stdout, b"12\n34\n");
    let diagnostic = String::from_utf8_lossy(&output.stderr);
    assert!(diagnostic.contains("12junk"), "{output:?}");
    assert!(diagnostic.starts_with("zledsh: printf:"), "{output:?}");
}

#[test]
fn invocation_probe() {
    match std::env::var("ZLEDSH_BOUNDARY_PROBE").as_deref() {
        Ok("arguments") => {
            let mut args = std::env::args();
            println!("probe-name:<{}>", args.next().unwrap());
            for arg in args.skip(3) {
                println!("probe-arg:<{arg}>");
            }
        }
        Ok("environment") => println!("probe-env:<{}>", std::env::var("not-a-name").unwrap()),
        Ok("signal") => {
            // SAFETY: restore the default action and signal this test process only.
            unsafe {
                libc::signal(libc::SIGTERM, libc::SIG_DFL);
                libc::raise(libc::SIGTERM);
            }
            panic!("SIGTERM did not terminate the probe");
        }
        Ok(mode) if mode.starts_with("limit-") => {
            let resource = match &mode[6..] {
                "c" => libc::RLIMIT_CORE,
                "n" => libc::RLIMIT_NOFILE,
                "s" => libc::RLIMIT_STACK,
                "d" => libc::RLIMIT_DATA,
                "v" => libc::RLIMIT_AS,
                _ => panic!("unknown limit probe {mode}"),
            };
            let mut limit = std::mem::MaybeUninit::<libc::rlimit>::uninit();
            assert_eq!(unsafe { libc::getrlimit(resource, limit.as_mut_ptr()) }, 0);
            println!("kernel-soft:{}", unsafe { limit.assume_init() }.rlim_cur);
        }
        _ => {}
    }
}
