# Special builtin contracts

This inventory uses the individual utility clauses in [POSIX.1-2024 §2.15](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#tag_19_15), [XBD 12.2](https://pubs.opengroup.org/onlinepubs/9799919799/basedefs/V1_chap12.html#tag_12_02), and the [§2.8.1 error rules](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#tag_19_08_01). Builtin output goes to stdout and diagnostics to stderr, subject to redirection. Output of evaluated commands or an `exec` target follows those commands’ own contracts.

## Utilities with an option delimiter

- **`.`** takes a native pathname and no options. A pathname containing `/` is opened directly; otherwise `.` searches `PATH` for a readable file, whether executable or not. It follows XBD 12.2 except for guidelines 1 and 2 (the utility name). It returns the last command's status, or zero for an empty file. Missing and unreadable files and syntax errors are diagnosed. A direct failure stops a noninteractive shell.
- **`exec`** takes no options. Without a utility it keeps its redirections and returns zero; with a utility it replaces the shell without changing its process ID. Failed execution returns 126 or 127 as applicable and exits a noninteractive shell. A failed replacement in the active interactive shell leaves it running and keeps successful redirections; a native subshell worker can terminate on the same error.
- **`export`** and **`readonly`** take `-p` to print reusable declarations; otherwise they take variable names or assignments and write no output. `-p` does not take operands. Invalid operands, attempts to change readonly values, and listing write errors return nonzero when execution continues.
- **`set`** supports `-` and `+` option forms, grouped short flags, and a named option after `-o` or `+o`. Bare `-o` lists options; bare `+o` prints commands to restore them. `set --` clears positional parameters if none follow, and bare `set` lists variables. Obsolescent `-h` records the option without speeding up lookup.
- **`trap`** takes `-p` and optional conditions to print reusable commands. Without `-p`, an unsigned numeric first operand starts a list of conditions to reset; `-` is also a reset action. An invalid condition is diagnosed and returns nonzero, but does not abort the shell.
- **`unset`** takes `-v` for variables or `-f` for functions. Unsetting an absent name succeeds; a readonly variable is an error. Without an option, zledsh unsets a variable only. Unsetting a variable removes its value and export attribute: assigning it again does not by itself re-export it unless `set -a` is active.

## Utilities without an option delimiter

- **`break`** and **`continue`** take an optional positive decimal count and produce no output. Counts greater than the nesting depth target the outermost enclosing loop. An invalid count is an error. Behavior outside a loop is unspecified.
- **`:`** accepts any operands, including `--`. It produces no output and returns zero after expansion and redirection succeed.
- **`eval`** joins its native-byte operands with single spaces and parses the result in the startup source encoding. It returns the executed command's status (zero for empty input); a nonzero command status is not itself an `eval` utility error.
- **`exit`** terminates the current shell environment with its operand or the last status. **`return`** stops the current function or dot script with its operand or the current status. Neither prints output. The audit does not require a specific result for unspecified operands or a `return` outside a function or dot script.
- **`shift`** takes an optional unsigned count (default 1) and produces no output. An invalid or excessive count is diagnosed; zledsh chooses to exit for a direct noninteractive error.
- **`times`** takes no operands and prints two pairs of CPU time values. A write error returns nonzero if execution continues.

## Unsetting shell variables

POSIX does not give [`unset`](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#unset) a list of exempt special variables. The individual features specify what happens when they next use an unset variable:

- **`IFS`:** Unsetting it restores default whitespace splitting for expansions and `read` without assigning a value to `IFS`. Use `IFS=` instead to disable splitting.
- **`HOME`, `PWD`, and `OLDPWD`:** Bare `~` with `HOME` unset, `cd` or `pwd` after changing `PWD`, and `cd -` after changing `OLDPWD` do not have portable results. Set `HOME` if you use bare `~`, and let the shell maintain `PWD` and `OLDPWD`.
- **`OPTIND`:** zledsh clears the `getopts` cursor on `unset OPTIND`, so the next call starts at the first argument. Use `OPTIND=1` to restart parsing in portable scripts.
- **`PATH` and prompts:** zledsh falls back to `/usr/bin:/bin` for lookup and uses default prompt or trace prefixes when `PS1`, `PS2`, or `PS4` is unset. Those fallbacks do not set or export the variables.
- **`LINENO` (UP):** POSIX permits the special meaning to be lost after unsetting or reassigning it. zledsh stops updating the line number after either operation in that shell environment.

`tests/special_builtins.rs` exercises success, output streams, option forms, documented error cases, and representative interactive versus noninteractive and `command`-wrapped behavior. It also tests that unset variables disappear from the shell and child environments, and separately tests the zledsh-specific `OPTIND` reset.
