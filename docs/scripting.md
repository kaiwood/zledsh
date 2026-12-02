# Script with zledsh

Use the same shell syntax in a script, a `-c` command string, or a startup file. `zledsh` is not a drop-in replacement for POSIX `sh` or Bash and does not claim POSIX conformance. See [limits and extensions](shell-limits-and-extensions.md) for what differs.

## Run a script

```sh
zledsh ./setup.zledsh arg1 arg2
zledsh -s arg1 arg2 < setup.zledsh
zledsh -c 'printf "<%s>\n" "$0" "$@"' demo 'two words'
```

Run a script with `zledsh ./setup.zledsh arg1 arg2`. The script path becomes `$0`; its arguments become `$1`, `$2`, and so on. The script need not be executable, and its commands can still read from stdin. If the script file is missing, `zledsh` reports the error and exits with status 127 without reading stdin. Use `zledsh -- script-name` if the name starts with `-`.

To read the script itself from stdin and pass it arguments, use `zledsh -s arg1 arg2 < setup.zledsh`. `zledsh` enables blocking reads on FIFO or terminal stdin if needed, even when commands come from `-c` or a script file. Stdin stays in blocking mode after the shell exits.

A command-file operand is opened directly, relative to the working directory if necessary; `zledsh` does not search `PATH` for it. Without `-i`, the shell is interactive only when it reads commands from stdin and both stdin and stderr are terminals. `-i` forces interactive mode; `+i` cancels an earlier `-i` without suppressing automatic terminal detection. See [interactive startup](interactive-shell.md#configure-startup) for which files are loaded. A script or `-c` command string containing only blanks or comments exits with status 0 unless a startup file explicitly exits the shell. Prompts, execution traces, and shell diagnostics go to stderr; ordinary command output goes to stdout unless redirected.

With `-i`, including on a pipe, zledsh loads startup files, prints prompts, and keeps reading after a syntax error. With `-ic`, the shell reports a syntax error, skips the invalid input unit, and resumes at the next one in the command string. Raw editing and terminal job control still require a terminal.

## Pass arguments and expand words

Use `"$@"` to forward each positional argument unchanged, including empty arguments. `"$*"` instead joins them into one argument using the first character of `IFS` in the selected character locale (a space if unset, no separator if empty). Unquoted `$@` and `$*` split each positional argument separately. `${?}` and `${!}` are the braced forms of the last status and background process ID. `$$` (or `${$}`) is the invoked shell’s PID, even inside a subshell or command substitution. `PPID` is initialized to that shell’s parent PID.

Use `set -- first "two words"` to replace the positional arguments without changing `$0`, or `set --` to clear them. `$-` shows the active single-letter shell flags, including `i` in an interactive shell.

Unquoted `~` and `cd` with no operand use the current `HOME`, not the login database, and accept native pathname bytes. An explicit `~login` looks up that account’s initial directory. In assignments, both tilde forms work just after `=` or an unquoted `:`, as in `PATH=~/bin:~root/bin`. Unknown logins and quoted tildes stay literal. A backslash-newline continuation does not break a tilde prefix.

Use `${#value}` to get a value’s character count. `${#}` is the argument count and can itself take a modifier, as in `${#:-0}`. `${value:=default}` sets and substitutes the default if `value` is unset or empty; `${value:?message}` reports an error instead and exits a non-interactive shell. Without the colon, these operators test only for an unset parameter. Quote text inside an operator word when it should stay together, as in `${value:-"two words"}`.

`${value#pattern}` removes the shortest matching prefix and `${value%pattern}` removes the shortest matching suffix. Use `##` or `%%` for the longest match. With no match, the value is unchanged. Quote the pattern itself to make its metacharacters literal, as in `${value#"*"}`.

An unquoted backslash followed by a newline joins physical lines. Reserved words, alias names, assignments, and redirect descriptor prefixes can span those lines; a continuation does not quote the joined text. This also applies inside nested parameter, command, and arithmetic substitutions. Single quotes and quoted here-documents preserve literal backslash-newline pairs. At the end of a command string or script, a trailing backslash-newline is removed rather than reported as a syntax error. For example, `&&`, `||`, case terminators, and redirection operators such as `>>` can continue between their characters without adding a space. Function and `for` variable names and parameter expansions, such as `${name:-word}`, can also span a continuation. A `for` header can put `in` on the next line; `for name do …; done` iterates over the positional arguments. A redirect target on the next physical line may be indented.

Use `$'…'` for quoted text with escapes, such as `$'first\nsecond'`. The result stays one argument. Numeric escapes can produce non-UTF-8 bytes; a NUL escape ends the quoted value. Named control escapes `\e` and `\cX` use the active character locale and fail if it cannot encode the character. Here-document delimiters can span a continuation and use the source encoding.

Unquoted parameter expansions and `$(...)` results in command arguments are split using `IFS` (space, tab, and newline by default). A custom `IFS` is interpreted in the selected `LC_CTYPE` locale; splitting keeps every byte that is not part of a delimiter. Quote expansions like `"$value"` to keep whitespace and empty values in one argument. Assignments, redirection filenames, and here-document bodies are not field-split.

After field splitting, unquoted `*`, `?`, and bracket patterns such as `[a-z]` expand to matching filenames. For example, `printf '%s\n' *.txt` lists matching paths, one argument per filename even if it contains spaces. Quote or escape patterns to pass them literally. A pattern with no matches stays unchanged. Wildcards do not cross `/` or match a leading dot unless the pattern starts that part with a dot. Redirection filenames remain literal with respect to pathname expansion, including at the prompt. See [bytes and locales](shell-bytes.md) for native bytes and locale-dependent matching and ordering.

Enable `set -o globstar` to match across directories with `**`, as in `printf '%s\n' **/*.rs`. Recursive walking skips hidden entries and does not descend into symlinks it encounters. Use `set +o globstar` to turn it off.

Brace expansion generates arguments before parameter and pathname expansion: `printf '%s\n' src/{lib,main}.rs` yields two paths, and `{01..05..2}` yields `01`, `03`, and `05`. Quote or escape braces to keep them literal. Braces produced by a variable are not expanded, and an opening brace immediately after an unquoted dollar sign is not a brace-expansion opener.

`$(...)` captures stdout in an isolated `zledsh` process. It inherits the surrounding input and open descriptors, so a read inside it can advance a file or pipe shared with the caller. Quote it to keep the result as one argument. Subshells copy shell variables, functions, aliases, and options, but do not inherit waitable jobs.

Use `program=$(<input.txt)` to read a file into a variable without invoking `cat`. The filename can be expanded, as in `program=$(<"$path")`. Like other command substitutions, this removes trailing newlines, preserves embedded newlines, and rejects NUL bytes. If the file cannot be opened, the substitution reports an error and an assignment-only command returns a nonzero status. `$(<file)` is a zledsh extension ([POSIX leaves redirection-only substitutions unspecified](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#tag_19_06_03)); use `$(cat <"$path")` for portable scripts.

`eval`, `.` and `source` execute native `zledsh` syntax in the current shell. For example, `. ./setup.zledsh` loads a script into an existing session. See the [dot and return contracts](special-builtins.md) for lookup and return behavior. This is a scripting subset, not a Bash interpreter: associative arrays are unsupported.

Use `$((expression))` for signed integer arithmetic, including assignments and short-circuit operators. Arithmetic operands allow parameter and command substitutions; a backslash before `$` or a backquote keeps that character literal. Invalid arithmetic reports an expansion error. As a command, `((expression))` uses the same operators, writes no result, and succeeds only when the value is nonzero. Backquoted command substitution also runs natively; prefer `$(...)` when nesting substitutions.

### Slice strings and lists

Use `${value:offset:length}` to take part of a string, or `${value:offset}` to take the rest. The offset starts at zero, and both bounds are integer arithmetic expressions. A negative offset counts from the end: write `${value: -3}` with a space so the shell doesn't read it as the `:-` default operator. A negative length marks the end of the slice relative to the end of the string.

```sh
version=v0.5.0
printf '%s\n' "${version:1}"    # 0.5.0
printf '%s\n' "${version:1:3}"  # 0.5
printf '%s\n' "${version: -1}"  # 0
```

String slices also work on individual arguments (`${1:1:3}`) and indexed array elements (`${items[0]:1:3}`). Like `${#value}`, they count characters in the selected `LC_CTYPE` locale. Each malformed byte counts as one unit and is preserved.

Use `"${@:2}"` to forward arguments starting at `$2`, or `"${@:2:3}"` to forward at most three. Offset `0` includes `$0`, and offset `-1` starts at the last argument. Use `"${items[@]:offset:length}"` to slice an indexed array: the offset is an array index, negative offsets count from one past the highest index, and the length counts existing elements, skipping holes. List lengths cannot be negative. Quoted `@` slices keep each item as a separate argument, including empty items; quoted `*` slices (`"${*:2}"` or `"${items[*]:2}"`) join them using the first character of `IFS`.

Substring expansion is a zledsh extension, not POSIX shell syntax.

## Combine commands

`&&` and `||` short-circuit, and `!` reverses a pipeline’s exit status. `for`, `while`, and `until` support `break` and `continue`. `case` selects the first matching pattern, with `*`, `?`, bracket expressions, and `|` alternatives. Quote metacharacters to match them literally; unlike filename patterns, `case` patterns can match slashes and leading dots. End a branch with `;&` to run the following branch without testing its pattern. Use `{ list; }` to group commands without isolating changes to variables or the working directory. Use `( list )` to isolate those changes and `exit` in a subshell.

A complete compound command can end a list directly before a closing keyword, as in `if (true) then printf yes; fi`. A simple command still needs a separator there: `if true; then printf yes; fi`. An unquoted reserved word is syntax in a keyword position, but the same spelling can be an argument or an ordinary command word after a redirection or assignment prefix. Quote the name to run a utility with that spelling in command position, for example `'in'`.

Functions declared as `name() { ...; }` support positional arguments, `local`, `shift`, and `return` in standalone calls and pipeline stages.

Use `[[ -f $file && $file == *.rs ]]` for conditions without field splitting or pathname expansion. `==` and `!=` match shell patterns unless the pattern is quoted; `=~` matches a POSIX extended regular expression (put expressions with shell operators in an unquoted variable, as in `[[ $value =~ $regex ]]`). The supported subset includes common file and string tests, arithmetic comparisons, and short-circuiting `&&`, `||`, and `!`. Regex captures (`BASH_REMATCH`) are not provided.

A pipeline reports its last stage’s status by default. Each stage expands arguments, applies redirections, and runs in an isolated shell environment. It can read shell variables and functions, but external commands receive only exported variables.

Use `set -o pipefail` (or start with `zledsh -o pipefail`) to report the rightmost failing stage in a pipeline, or zero if all stages succeed. `!` negates that result. `set +o pipefail` restores the default.

Put `time` before a command or pipeline to measure how long it takes:

```sh
time -p sort input.txt | uniq >unique.txt
{ time -p sort input.txt | uniq >unique.txt; } 2>timing.log
```

Both `time` and `time -p` write `real` (elapsed), `user`, and `sys` (CPU) in seconds to standard error. Redirecting a pipeline stage does not redirect the report; redirect an enclosing group to save it. You can also time a builtin, function, or compound command. Timing does not change the command’s shell state or exit status; `pipefail`, `!`, and `set -e` still apply. A timed background job reports from the background when it finishes. If a command replaces the shell with `exec`, there is no shell left to print the report.

`time` is a zledsh pipeline keyword and requires a command. To use the host `time` utility instead, quote the name (`'time' -p tool`) or use `command time -p tool`. See the [POSIX `time` utility](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/time.html) for portable utility usage.

See [job control](shell-signals.md) to run work in the background or collect a background job’s status.

## Redirect input and output

Use `printf '%s\n' done >> run.log` to append without replacing the log. `<>file` opens or creates `file` for reading and writing without truncating it. `>|file` explicitly replaces the contents, even when `noclobber` is enabled.

Command arguments expand before redirects open files, so a `$(...)` in an argument sees the original contents of a file the command redirects to. Redirections are applied left to right: `tool >run.log 2>&1` sends both streams to the log, while `tool 2>&1 >run.log` leaves errors on the original stdout. Use `tool 3<input 0<&3` to copy fd 3 onto stdin, or `tool 3>&-` to close fd 3 for that command. These changes don't affect later commands. Redirect a whole group with `{ list; } >file` or `( list ) >file`. Redirects on a function definition are opened on each call, not at definition time. A function body can be any POSIX compound command, such as a brace group, subshell, `if`, or `case`.

Pass inline input to a command with a here-document:

```sh
name=world
cat <<EOF
Hello, $name.
EOF
```

For a single word or value, use a here-string: `cat <<< "$value"`. It supplies the expanded value followed by a newline, without field splitting or pathname expansion.

Use `cat < input` or `read -r line < input` to redirect a command without changing the shell’s own input. When `zledsh` itself reads from redirected stdin, it reads commands from that stream; `read [-r] name [name ...]` consumes a line from the same stream. It splits fields using `IFS` in the selected character locale, leaves the unsplit remainder in the last variable, and treats backslashes literally with `-r`. Use `read -d : name` to stop at a colon, or `read -r -d '' name` for NUL-delimited input. A one-byte delimiter does not have to be UTF-8.

`set -C` (also `set -o noclobber` or `zledsh -C`) makes `>` refuse to write to an existing regular file, including through a symbolic link. It also rejects dangling symbolic links and still allows output to devices and FIFOs. Use `>|` to overwrite deliberately; `>>` still appends. `set +C` restores the default.

Unlike ordinary redirections, `exec` with no program keeps its redirections in the current shell. If a later redirection fails and the shell stays open, earlier successful redirections still take effect. For example, `exec 3>log` opens a log descriptor, and `exec 3>&-` closes it.

## Find and run commands

After alias expansion, unqualified command names resolve as special builtins, shell functions, intrinsic utilities, then the first executable match in `PATH`. An intrinsic is a builtin that does not search `PATH`. In addition to the [POSIX intrinsic names](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap01.html#tag_18_07), zledsh treats `[`, `builtin`, `compgen`, `complete`, `declare`, `dirs`, `echo`, `false`, `history`, `let`, `local`, `popd`, `print`, `printf`, `pushd`, `pwd`, `source`, `test`, `true`, `typeset`, and `whence` as intrinsic. It does not install directory-associated builtins or functions.

Use `command name` to bypass shell functions without skipping intrinsic utilities. A function named `command` can itself shadow the builtin; use `unset -f command` to restore access to it.

Use `test -f file` or `[ "$left" = "$right" ]` for in-process, literal comparisons. `[` requires a separate closing `]`. Use shell `&&` and `||` to combine tests; the legacy `test -a`, `test -o`, and `test '(' ... ')'` forms are not supported.

Use `printf '%s\n' "$value"` for literal text and `printf '%2$s:%1$s\n' one two` to select operands by number. Native `printf` supports string, byte, escaped-string, integer, and floating-point conversions. Use `printf '%*.*s' 8 3 "$value"` for dynamic width and precision (up to 1,000,000), `%q` for a replayable shell literal, or `printf -v name` to store the result in a variable. An existing indexed array receives one text element per use of the format; `-v` rejects embedded NUL bytes. `%n` stores the byte count for the current format pass in the named integer variable without writing anything. Numeric conversions try POSIX literal parsing first, then accept arithmetic expressions such as `printf '%d\n' '2+3'`. `echo` uses the XSI operand convention: it interprets backslash escapes and prints a first `-n` literally. Use `printf '%s' "$value"` to omit the newline. Explicit paths such as `/usr/bin/printf` still invoke the external utility.

Use `builtin name` to bypass a same-named function and require a native command. `whence -w name` prints the lookup category, `whence -pa name` lists executable matches on `PATH`, and `whence -m 'prefix*'` matches command names. `whence -f name` and `whence -c name` can show a function’s original source; add `-x 2` to display leading tabs as two spaces. `whence -S name` shows intermediate symlink targets.

Use `command -v name` to see how a name resolves, or `command -V name` to include its category. Neither form runs the named command. `type name` provides a similar description and diagnoses missing names. `command -p` searches `/usr/bin:/bin` without changing the `PATH` passed to the utility.

Use `hash name` to remember an external utility’s location, `hash` to list remembered locations, and `hash -r` to clear them. Changing `PATH` or directories clears the list. If a remembered executable stops working, lookup retries `PATH`.

Define aliases with `alias ll='ls -l'`. A definition takes effect on the next complete command, not later on the same semicolon-separated line. Replacements can include shell syntax, such as `alias count='ls | wc -l'`. Quoting the name bypasses expansion. An alias expanded inside `$(...)` can introduce a here-document, but it cannot supply the closing delimiter of the substitution. `unalias ll` removes it. `alias` and `unalias` accept multiple names; an unknown name does not prevent processing later names.

A command that cannot be found returns status 127. An executable shell script without a shebang runs in a new `zledsh` image when the operating system reports `ENOEXEC`. Files that look like binary data are rejected with status 126. There is no `/bin/sh` fallback.

For precise option and error rules, see [utility option syntax](utility-syntax.md) and [special builtin contracts](special-builtins.md). For example, use `. -- -script` to source a file whose name starts with `-`.

## Set variables and parse flags

Prefix a command with an assignment to override a variable for that command, for example `LC_ALL=C sort names.txt`. The value is temporary for ordinary commands and functions. A direct special builtin such as `:` or `export` keeps the assignment in the current shell.

Use `while getopts 'ab:' opt; do …; done` to parse script flags; `b:` requires a value and puts it in `$OPTARG`. After the loop, run `shift "$((OPTIND - 1))"` to leave only operands. Set `OPTIND=1` before parsing a new argument list.

`set -a` (`set -o allexport`) exports variables as they are assigned. `set +a` stops automatically exporting new assignments without clearing existing export attributes.

`let 'count += 1' 'count * 2'` evaluates each operand in order and returns success if the last value is nonzero. `let` accepts floating-point values, prefix and postfix `++` and `--`, `**` exponentiation, and based literals such as `16#FF`. `let` uses zsh-style operator precedence; `$((…))` still uses POSIX integer syntax and precedence. `typeset name=value` (also `declare`) creates a local inside a function; use `-g` to keep the declaration outside the current function scope. `-x` marks a scalar for export, `-r` makes it read-only, `-a` declares an indexed array, and `-p` lists declarations. Use `typeset -a items=(one 'two words')` to initialize one indexed array, or `typeset -f name` to show a function’s source. Use `typeset -i count=2+3` for a decimal integer, `typeset -F2 price=1/3.0` for fixed-point display, or `typeset -E rate=0.25` for scientific notation. These attributes persist across assignments; display precision does not round the stored value. Use `typeset -i16 mask=255` to display an integer as `16#FF` without changing its arithmetic value.

Use `typeset -A labels=(yes enabled no disabled)` for a text-keyed map; read it with `${labels[yes]}` or replace it with `labels=(yes on no off)`. Inline declarations take alternating keys and values. Subscripts currently use literal names or numbers; the full zsh subscript grammar is not supported.

Use `typeset -T PATH path` to keep a scalar and an indexed array synchronized. The separator defaults to `:`; supply one character as a third operand to change it. Assigning to either side updates the other, and unsetting either removes both. Ties are global; use `-gT` inside a function.

Use `typeset -ft name` to trace a function and its callees, or `typeset -fT name` to trace just that function. `typeset -fu name` registers a function to load on first call from a readable file named `name` on `FPATH`; the file contains the function body. Only use trusted directories in `FPATH`.

Use `readonly name=value` to protect a value from reassignment or `unset`. You can still export the existing value with `export name`. Bare `set`, `export -p`, and `readonly -p` print reusable shell input. Treat those listings like the underlying variables: they can contain secrets. See [special builtin contracts](special-builtins.md) and [bytes and locales](shell-bytes.md) for details.

## Check syntax and handle errors

Use `zledsh -n ./script` to check syntax without running commands, expanding words, or opening redirections. In noninteractive execution, `set -n` switches to syntax checking for the rest of the input; interactive shells ignore its effect.

`set -u` (`set -o nounset`) diagnoses unset parameters in ordinary parameter and arithmetic expansions. Empty values, `$@`, `$*`, and explicit defaults such as `${name:-default}` still work. Noninteractive execution stops on an unset-parameter expansion error; an interactive shell stays open.

`set -e` (also `set -o errexit` or `zledsh -e`) exits on an unhandled command failure. It does not exit merely because a condition, a negated pipeline, or a non-final command in an `&&`/`||` list fails. Pipeline failures use the current `pipefail` setting. Turn it off with `set +e`.

A direct special builtin can terminate a noninteractive script on a usage or redirection error, even without `set -e`. Use `command` to handle the error as a status instead: `command export 'bad-name' || printf 'export failed\n'`. An invalid `shift` count leaves positional parameters unchanged; use `command shift` if a noninteractive script should handle the failure instead of exiting.

If a `for` loop tries to assign to a readonly variable, the loop stops. In a noninteractive script this also exits the shell, even without `set -e`. The first command in a `for` or `case` body can read the preceding command’s status with `$?`.

An unrecoverable error reading the shell’s command stream exits with status 128, including in interactive mode. A previously installed `EXIT` trap still runs.

In scripts, `LINENO` reports the command’s starting physical line, including blank lines and continuations in the count. In a function, numbering starts at 1 on the definition’s first line. Assigning or unsetting `LINENO` disables automatic updates in that shell environment; changing it in a subshell does not disable it in the parent.

To troubleshoot execution, see [diagnostic tracing](shell-diagnostics.md).

## Work with directories and resource limits

At startup, `PWD` keeps a valid inherited absolute path (including symlink components), or uses the physical working directory when the inherited value is missing or invalid.

`cd` and `pwd` preserve logical paths by default, including symbolic links. Use `cd -P` or `pwd -P` for physical paths. `cd -` returns to the previous directory and prints it. Logical `cd` uses a short relative path when the absolute path would exceed the system pathname limit and the current directory is its prefix; `PWD` still records the full logical path. Set `CDPATH` to a colon-separated list to search for relative directory names; use `cd ./name` to bypass that search.

With `cd -P -e`, status 1 means the directory changed but the shell could not determine its physical path for `PWD`. A failed directory change returns status 2 in this mode.

Use `pushd directory` to change directories while saving the current one, `popd` to return, and `dirs` to view the stack. Bare `pushd` swaps the top two entries; `+N` and `-N` select entries from the left or right, starting at zero.

Use `ulimit -a` to inspect resource limits or `ulimit -S -n 128` to set a soft limit on open files in the current shell and its children. Use `-H` for a hard limit; lowering it is generally irreversible for an unprivileged shell. `ulimit -t` reports the per-process CPU-time limit in seconds; use `ulimit -S -t 60` to set a soft CPU-time limit.

Use `times` to report accumulated user and system CPU time for the shell and its completed children.

Use `umask 077` to restrict new files to their owner. `umask -S` shows permitted bits as `u=…,g=…,o=…`; those symbolic forms also work as input. Changes apply to subsequent file creation in the shell and its children, but not to the parent shell if made in a subshell or pipeline stage.
