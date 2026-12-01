# Getting started

Install `zledsh` from a checkout on macOS or Linux. You’ll need Rust 1.85 or newer, but not Ruby or Kward.

## Install and try it

```sh
cargo install --locked --path .
zledsh -c 'printf "<%s>\n" "$0" "$@"' demo 'two words'
```

Make sure Cargo’s bin directory (usually `~/.cargo/bin`) is on `PATH`.

The example prints `<demo>` and `<two words>` on separate lines: the first operand after the command string becomes `$0`, and the others become positional arguments.

Run `zledsh` without arguments from a terminal to start an interactive session, then type `exit` to leave. See [interactive setup](interactive-shell.md) to customize the prompt or [scripting](scripting.md) to run a file.

## Upgrading from `kwsh`

`zledsh` does not read the old startup files or saved ChatGPT state automatically. Existing files are left untouched.

- Update launch commands and shebangs to use `zledsh`, and change any `KWSH_` environment variables to `ZLEDSH_`. Script filenames do not need to change.
- Copy `~/.kwshrc` to `~/.zledshrc` and, if you use the shared startup file, copy `~/.kward/kwshrc` to `~/.kward/zledshrc`. Review the files for old names. `HISTFILE` can still point at your existing history file.
- For [ChatGPT](assistant.md#sign-in-with-chatgpt), sign in again with `zledsh --chatgpt`, or, after closing both shells, move `~/.kwsh` to `~/.zledsh` if the destination does not exist. Keep the directory at mode `0700` and the session file at mode `0600`.
