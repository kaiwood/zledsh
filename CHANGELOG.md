# Changelog

## Unreleased

### Shell

- Added substring expansion for scalar values, positional arguments, and indexed arrays.
- Added `$(<file)` to capture file contents without invoking `cat`.
- Added native `test`, `[`, and `echo`, and restored native `printf` with numbered conversions such as `%2$s`. These commands no longer need to launch an external utility. `echo` interprets backslash escapes and prints a leading `-n` literally; use `printf '%s'` for output without a trailing newline.
- Added `let` with floating-point arithmetic, increment/decrement, and exponentiation; `typeset` and `declare` with numeric attributes, inline indexed-array declarations, and function listings; `builtin` to bypass shell functions; and `whence` to inspect command lookup, function source, and symlink chains. See the [scripting guide](docs/scripting.md) for supported forms and differences from zsh.
- `printf` supports dynamic width and precision, `%q` for shell quoting, arithmetic operands, `%n` byte-count assignment, and `-v` for scalar or indexed-array output.
- `let` supports based literals and zsh-style precedence. `typeset` and `declare` support non-decimal integer display, associative and tied parameters, and function tracing and autoloading.

### Interactive

- Added `history` as a builtin for listing recent commands, equivalent to `fc -l`. Use `-m` to filter entries by pattern. Added session timing and source filters, `fc` file operations, and a history-list stack. The `history pause`, `history resume`, and `history status` prompt shortcuts still work.
- Press Tab after a filename pattern to insert all matching paths into the draft. `**/*.md` searches recursively on Tab without enabling the execution-time `globstar` option.
- Fixed a macOS shutdown hang after `exit` or Ctrl+D when the terminal stops reading the shell’s final output.

## 0.5.0

### Shell

- `printf` now resolves through `PATH` instead of using a limited builtin. Install a POSIX.1-2024 `printf` for Issue 8 formatting and diagnostics.
- `LC_ALL=C` and `LC_ALL=POSIX` now read shell source byte by byte, including non-UTF-8 bytes. These locales use canonical terminal input; select an installed UTF-8 locale to use the line editor.
- `eval` parses native source bytes in the startup encoding. `.` and `source` can open non-UTF-8 pathnames on filesystems that support them.
- Removed the fixed 16 MiB command-substitution cap and fixed nesting counts for command substitutions, compound commands, and parameter expansions. Actual stack and other operating-system resource limits still apply.
- Native bytes now survive more builtin operations, including `getopts` arguments, alias and trap replay, command lookup, and job selectors.
- Fixed arithmetic expansion parsing around adjacent parentheses and backslash quoting, and corrected the exit status of blank scripts after startup.

### Interactive

- History persistence and `fc` listing, prefix selection, and substitution/replay now preserve native bytes. Opening a non-UTF-8 editor path still requires filesystem support.
- In vi mode, `=` displays shell word expansions without changing the draft. It can evaluate command substitutions in the selected word.

### Install

```sh
cargo install --locked --git https://github.com/kaiwood/zledsh.git --tag v0.5.0
```

This is a source release for macOS and Linux. Open a new terminal after upgrading. See the [current limits](https://github.com/kaiwood/zledsh/blob/v0.5.0/README.md#current-limits); zledsh does not claim POSIX conformance or drop-in compatibility with Bash.

## 0.4.0

### Shell

- Executable scripts without a shebang now run in a fresh `zledsh` when the OS reports `ENOEXEC`. Binary-looking files are rejected with status 126; there is no `/bin/sh` fallback.
- Field splitting, `read`, and the separator in `"$*"` honor the active character locale. Numeric escapes in `$'…'` preserve non-UTF-8 bytes, and `set`, `export -p`, and `readonly -p` produce listings that can restore those values.
- Shell source follows the startup character locale, including multibyte encodings such as Shift-JIS. Diagnostics support French and can be overridden with `gencat` catalogs via `NLSPATH`.
- Added `LINENO`, native `times`, and `kill` support for shell job IDs. Improved line continuations, special-builtin error handling, and command lookup.

### Interactive

- `set -o vi` enables modal editing with history search, repeatable edits, and pathname completion. `fc` can now edit and replay history, not just list it.
- History stays in memory unless `HISTFILE` is set before history is first used. Sessions sharing a history file keep stable command numbers; `PS1` can display the next number with `!`.
- Job control supports `%prefix` and `'%?substring'` selectors and warns before exiting with stopped jobs. Set `MAIL` or `MAILPATH` for local mailbox notifications.

### Install

```sh
cargo install --locked --git https://github.com/kaiwood/zledsh.git --tag v0.4.0
```

This is a source release for macOS and Linux. Open a new terminal after upgrading. See the [current limits](https://github.com/kaiwood/zledsh/blob/v0.4.0/README.md#current-limits); zledsh does not claim POSIX conformance or drop-in compatibility with Bash.

## 0.3.0

### Shell

- `set -v` echoes shell input; `set -x` traces expanded commands with a `PS4` prefix. Both write to stderr even when history is paused. Agent snapshots that overlap diagnostics from zledsh or its native workers are discarded.
- Non-UTF-8 data survives external arguments, scalar variables, `read`, command substitution, and native workers. Redirections, `cd` and `pwd`, function arguments, `set --`, `for` loops, and `printf %s` preserve those bytes too. The filesystem must support any non-UTF-8 names used.
- Shell patterns and pathname ordering honor locale settings. Parser input, some builtin operands and variable listings, and the editor still have UTF-8 limits; field splitting and regex handling are not generally locale-aware.
- Added `export -p` and a `print` builtin supporting `-n`, `-r`, and common escapes for prompt helpers.
- `return` stops the innermost sourced file or function. Invalid direct `shift` calls now exit noninteractive scripts; use `command shift` to handle the failure. Earlier successful `exec` redirections persist when a later one fails and the shell survives.
- Aliases inside command substitutions can introduce here-documents, but cannot supply the closing delimiter. Fixed line continuations and enabled blocking reads in stdin script mode.

### Interactive

- Trapped signals run at an idle editing prompt without discarding the draft. Plain script input and `read` may still defer traps.
- Fixed stale editor rows and pasted line breaks.

### Install

```sh
cargo install --locked --git https://github.com/kaiwood/zledsh.git --tag v0.3.0
```

This is a source release for macOS and Linux with Rust 1.85 or newer. Open a new terminal after upgrading. zledsh does not claim POSIX conformance or drop-in compatibility with Bash.

## 0.2.0

### Shell

- `set -a` exports newly assigned scalar variables; `set -u` reports unset parameter expansions; `zledsh -n` checks script syntax without executing it.
- `ulimit` reports and changes base POSIX resource limits in the current shell and its children. The XSI CPU-time option (`-t`) is not included.
- `fc -l` lists interactive history by number, relative position, or prefix. Editing and replay are not included.
- `set -o promptsubst` opts into command substitution in `PROMPT`, so a shell function can show information such as the current Git branch. Enable it only for a trusted prompt.
- Fixed multiline prompt redraws during editing and cleared wrapped history-search results when they are replaced or cancelled.

### Assistant

- `zledsh --filter 'instruction'` transforms piped UTF-8 input with a configured provider. It prints only the result and does not execute provider output.
- Interactive agent commands no longer have a 30-second execution cutoff. Press Ctrl+C to interrupt a foreground command.
- Successful agent commands end the turn without a recap by default. The agent can request a follow-up when another step or explanation is needed.
- Submitted `?` requests and commands run by the agent are separate history entries. Private mode records neither; prepared drafts enter history only if submitted.

### Install

Build from this source release with Rust 1.85 or newer on macOS or Linux:

```sh
cargo install --locked --git https://github.com/kaiwood/zledsh.git --tag v0.2.0
```

Open a new terminal after upgrading. `zledsh` remains an early release, not a drop-in replacement for POSIX `sh` or Bash. See the [README’s current limits](https://github.com/kaiwood/zledsh/blob/v0.2.0/README.md#current-limits).
