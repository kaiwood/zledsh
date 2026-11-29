use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Output, Stdio},
};

fn shell(home: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_zledsh"));
    command
        .env_clear()
        .env("HOME", home)
        .env("PATH", "/usr/bin:/bin")
        .env("LC_ALL", "C")
        .current_dir(home);
    command
}

fn assert_output(output: Output, status: i32, stdout: &str, stderr: &str) {
    assert_output_bytes(output, status, stdout.as_bytes(), stderr);
}

fn assert_output_bytes(output: Output, status: i32, stdout: &[u8], stderr: &str) {
    assert_eq!(output.status.code(), Some(status), "{output:?}");
    assert_eq!(output.stdout, stdout);
    assert_eq!(output.stderr, stderr.as_bytes());
}

#[path = "shell_language/builtins_and_execution.rs"]
mod builtins_and_execution;

#[path = "shell_language/control_flow.rs"]
mod control_flow;

#[path = "shell_language/jobs_and_traps.rs"]
mod jobs_and_traps;

#[path = "shell_language/variables_and_options.rs"]
mod variables_and_options;

#[path = "shell_language/words_and_aliases.rs"]
mod words_and_aliases;

#[test]
fn exec_replacement_probe() {
    if std::env::var_os("ZLEDSH_EXEC_PROBE").is_some() {
        println!("exec-pid={}", std::process::id());
        println!("exec-value={}", std::env::var("probe_value").unwrap());
    }
}

#[test]
fn trap_signal_probe() {
    if let Ok(mode) = std::env::var("ZLEDSH_TRAP_TEST") {
        if mode == "ignored" {
            unsafe { libc::raise(libc::SIGUSR1) };
            return;
        }
        if mode == "wait" {
            std::thread::sleep(std::time::Duration::from_millis(300));
        }
        assert_eq!(unsafe { libc::kill(libc::getppid(), libc::SIGUSR1) }, 0);
        if mode == "two" {
            assert_eq!(unsafe { libc::kill(libc::getppid(), libc::SIGUSR2) }, 0);
        }
        if mode == "wait" {
            std::thread::sleep(std::time::Duration::from_millis(500));
        } else {
            println!("foreground finished");
        }
    }
}
