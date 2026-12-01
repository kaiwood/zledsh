# Develop and test zledsh

Use Rust 1.85 or newer (edition 2024). From the repository root:

```sh
cargo build --locked
cargo test --locked
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
```

`cargo test --locked` runs the shell-language, command, and real-terminal regressions. It does not require Ruby, rbenv, or a sibling Kward checkout. On Linux, install util-linux for `/usr/bin/script`, which some Rust unit tests use, and make sure `gencat` is available for the catalog tests (Debian: `libc-bin`). The terminal integration tests also need a working PTY (such as `/dev/pts` in a Linux container) and the system `stty` and `ps` commands.

## Run focused terminal tests

To run just the terminal integration tests:

```sh
cargo test --locked --test terminal
```

To run the same PTY tests against an installed binary, pass its absolute path:

```sh
ZLEDSH_TEST_BINARY="$HOME/.cargo/bin/zledsh" cargo test --locked --test terminal
```

For a clean release build and the broader installed-binary suite (including locale and invocation tests), see [installed shell verification](installed-sh.md).

If Git is installed on the system PATH, you can also exercise a local `git switch` branch completion callback against a temporary repository:

```sh
cargo test --locked --test terminal git_switch_completes_a_real_local_branch -- --ignored
```

These tests drive the built `zledsh` binary in isolated temporary homes. They cover foreground signals and job control, restoration of terminal settings, startup and editing, completion, history privacy, and assistant turns with fake local providers.
