# Special builtin contracts

This inventory uses the individual utility clauses in [POSIX.1-2024 §2.15](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#tag_19_15), [XBD 12.2](https://pubs.opengroup.org/onlinepubs/9799919799/basedefs/V1_chap12.html#tag_12_02), and the [§2.8.1 error rules](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#tag_19_08_01). Builtin output goes to stdout and diagnostics to stderr, subject to redirection. Output of evaluated commands or an `exec` target follows those commands’ own contracts.

## Utilities with an option delimiter

- **`.`** takes a file and no options. It follows XBD 12.2 except for guidelines 1 and 2 (the utility name). It returns the last command's status, or zero for an empty file. Missing and unreadable files and syntax errors are diagnosed. A direct failure stops a noninteractive shell.
- **`exec`** takes no options. Without a utility it keeps its redirections and returns zero; with a utility it replaces the shell. Failed execution returns 126 or 127 as applicable and exits a noninteractive shell.
- **`export`** and **`readonly`** take `-p` to print reusable declarations; otherwise they take variable names or assignments and write no output. `-p` does not take operands. Invalid operands, attempts to change readonly values, and listing write errors return nonzero when execution continues.
- **`set`** supports `-` and `+` option forms, grouped short flags, and a named option after `-o` or `+o`. Bare `-o` lists options; bare `+o` prints commands to restore them. `set --` clears positional parameters if none follow, and bare `set` lists variables. Obsolescent `-h` records the option without speeding up lookup.
- **`trap`** takes `-p` and optional conditions to print reusable commands. Without `-p`, an unsigned numeric first operand starts a list of conditions to reset; `-` is also a reset action. An invalid condition is diagnosed and returns nonzero, but does not abort the shell.
- **`unset`** takes `-v` for variables or `-f` for functions. Unsetting an absent name succeeds; a readonly variable is an error. Without an option, zledsh unsets a variable only. Do not rely on behavior that the individual variable's specification leaves unspecified after unsetting it.

## Utilities without an option delimiter

- **`break`** and **`continue`** take an optional positive decimal count and produce no output. An invalid count is an error. Behavior outside a loop is unspecified.
- **`:`** accepts any operands, including `--`. It produces no output and returns zero after expansion and redirection succeed.
- **`eval`** joins its operands with spaces and executes the result. It returns the executed command's status (zero for empty input); a nonzero command status is not itself an `eval` utility error.
- **`exit`** terminates the current shell environment with its operand or the last status. **`return`** stops the current function or dot script with its operand or the current status. Neither prints output. The audit does not require a specific result for unspecified operands or a `return` outside a function or dot script.
- **`shift`** takes an optional unsigned count (default 1) and produces no output. An invalid or excessive count is diagnosed; zledsh chooses to exit for a direct noninteractive error.
- **`times`** takes no operands and prints two pairs of CPU time values. A write error returns nonzero if execution continues.

`tests/special_builtins.rs` exercises success, output streams, option forms, documented error cases, and representative interactive versus noninteractive and `command`-wrapped behavior. It does not assign required results to unspecified cases.
