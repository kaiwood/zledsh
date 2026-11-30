# zledsh

`zledsh` is a work-in-progress standalone Rust port of Kward’s shell for macOS and Linux. `zledsh` is the only executable. Run it without arguments for an interactive shell or use `zledsh -c` to run a command. No Ruby or Kward installation is required.

## Install

From a checkout on macOS or Linux, with Rust 1.85 or newer:

```sh
cargo install --locked --path .
zledsh -c 'printf "<%s>\n" "$0" "$@"' demo 'two words'
```

Make sure Cargo’s bin directory (usually `~/.cargo/bin`) is on `PATH`.

This slice supports `cd`, `pwd`, `exit`, quoted positional arguments and simple environment substitutions, sequential commands, foreground pipelines such as `ls | grep pattern`, and redirection on file descriptors 0–9. Use `cat < input` or `read -r line < input` to redirect a command without changing the shell’s own input. When `zledsh` itself reads from redirected stdin, it reads commands from that stream; `read [-r] name [name ...]` consumes a line from the same stream. It splits fields using `IFS` in the selected character locale, leaves the unsplit remainder in the last variable, and treats backslashes literally with `-r`. Use `read -d : name` to stop at a colon, or `read -r -d '' name` for NUL-delimited input. A one-byte delimiter does not have to be UTF-8. The shell runs external commands by path or by searching `PATH`. A command that cannot be found fails with status 127. An unrecoverable error reading the shell’s command stream exits with status 128, including in interactive mode. A previously installed `EXIT` trap still runs. An executable shell script without a shebang runs in a new `zledsh` image when the operating system reports `ENOEXEC`. Files that look like binary data are rejected with status 126. There is no `/bin/sh` fallback.

Run `zledsh` without arguments for an interactive prompt. It supports `PS1`, `PS2`, and a Zsh-style `PROMPT` (try `PROMPT='%~ [%?] %# '`). Interactive sessions load supported commands from `~/.kward/zledshrc` and `~/.zledshrc`, then the file named by the launch environment’s `ENV`, if set. `ENV`, `PS1`, and `PS2` allow parameter expansion, not command substitution. Ctrl+C interrupts a foreground command or pipeline; Ctrl+Z stops it, and `fg` brings the most recently suspended or backgrounded job to the foreground. By default a pipeline reports its last stage’s status. Each stage expands arguments, applies redirections, and runs in an isolated shell environment. Stages can read shell variables and functions, but only exported variables are passed to external commands. Use `command &` or `first && second &` to start a background job, `jobs` to list jobs, `bg %1` to resume a stopped job in the background, and `fg %1` to bring it to the foreground. Use `%`, `%%`, or `%+` for the current job and `%-` for the previous one; stopped jobs take precedence. `%prefix` and `'%?substring'` select a unique job by command text. A first `exit` with stopped jobs warns and leaves the shell running; an immediate retry exits. Without job control, background commands start with `/dev/null` as stdin unless explicitly redirected. With job control, they inherit stdin; a background job that reads from the controlling terminal can be stopped.

Without `PROMPT`, the primary prompt uses `PS1` (default `$ ` for all users, including root), and continuation input uses `PS2` (default `> `). Both prompts go to stderr. In `PS1`, parameter expansion runs first, then `!` becomes the next history number and `!!` becomes a literal `!`. The shell refreshes shared history before drawing a primary prompt.

In scripts, `LINENO` reports the command’s starting physical line, including blank lines and continuations in the count. In a function, numbering starts at 1 on the definition’s first line. Assigning or unsetting `LINENO` disables automatic updates in that shell environment; changing it in a subshell does not disable it in the parent.

To show the Git branch in your prompt, add this to `~/.zledshrc`:

```sh
set -o promptsubst
git_branch() { git branch --show-current 2>/dev/null; }
PROMPT='%n@%m %~ ‹$(git_branch)› %# '
```

If you already define `git_branch` and set `PROMPT`, just add `set -o promptsubst`. Keep the prompt assignment single-quoted so `$(git_branch)` runs when the prompt is drawn, not when it is assigned. This option enables parameter, arithmetic, and command expansion in `PROMPT` only. It is off by default: enable it only for a trusted prompt, since the commands run with your permissions.

For a multiline `PROMPT`, put a real newline inside the single-quoted assignment, or concatenate `$'\n'` with the quoted template. A plain `\n` inside single quotes stays literal. Prompt helpers can use `print -n` to omit the trailing newline. `print` supports `-n`, `-r` (no escape processing), `--`, and common escapes such as `\n` and `\t`; other zsh options such as `-P` are not supported.

With a multiline prompt, the line editor keeps the header in place while you edit the command. Press Ctrl+L to clear the screen and redraw the whole prompt.

Save `pid=$!` after starting a background job, then use `wait "$pid"` to collect its exit status. Resuming a stopped job with `bg` also updates `$!`; bringing a job to the foreground with `fg` does not. `wait "$first" "$second"` collects both statuses and returns the second. `wait` with no operands waits for all known jobs and discards their statuses. Waiting by PID or job ID consumes the same status; an unknown PID returns 127. The shell keeps completed statuses up to the platform’s `CHILD_MAX` (128 if unavailable) and does not discard live jobs to stay under that limit. Job IDs such as `%1` and `'%?worker'` are local to the shell that owns the job. `wait -n` collects one completed job, optionally restricted to the supplied job IDs or PIDs; it returns 127 when none are eligible. A stopped job is not finished: `wait` keeps waiting until it exits. Interactive shells default to `monitor` (`set -m`); controlling-terminal handoff still requires a terminal. `notify` (`set -b`) is off by default. With monitoring enabled, it allows notices while the shell waits for prompt input, a monitored foreground job runs, or `wait` blocks. With `set +m`, `notify` has no effect on notice timing. A completion notice does not consume the status. `jobs` shows the command, its state, and the `+`/`-` markers for the current and previous jobs; `jobs -l` adds the process-group ID for a monitored job or the associated PID for a non-monitored job. A foreground command that exits normally can change the terminal settings (for example, `stty tostop` stops background jobs that try to write to the terminal). Running asynchronous lists are not terminated or waited for just because the shell exits. Explicitly listing a completed job with `jobs %1` reports and consumes its status.

After alias expansion, unqualified command names resolve as special builtins, shell functions, intrinsic utilities, then the first executable match in `PATH`. An intrinsic is a builtin that does not search `PATH`. In addition to the [POSIX intrinsic names](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap01.html#tag_18_07), zledsh treats `compgen`, `complete`, `dirs`, `false`, `local`, `popd`, `print`, `pushd`, `pwd`, `source`, and `true` as intrinsic. It does not install directory-associated builtins or functions.

Use `command name` to bypass shell functions without skipping intrinsic utilities. A function named `command` can itself shadow the builtin; use `unset -f command` to restore access to it.

`printf` is not a builtin. Use `command -v printf` to see what will run, or use an explicit path such as `/usr/bin/printf` to skip lookup. For Issue 8 behavior, put a [POSIX.1-2024 `printf`](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/printf.html) on `PATH`, including support for numbered conversions such as `%2$s`. The selected utility controls formatting and diagnostics and receives native argument bytes. Like other external commands, it is subject to the host's argument size limits. With no function or executable match, `printf` returns 127.

Only special builtins that specify the Utility Syntax Guidelines interpret `--` as an option delimiter: `.`, `exec`, `export`, `readonly`, `set`, `trap`, and `unset`. For example, use `. -- -script` to source a file whose name begins with `-`. For `:` and `eval`, `--` is an ordinary operand. See [special builtin contracts](docs/special-builtins.md) and [shell utility option syntax](docs/utility-syntax.md) for the per-utility rules.

Define aliases with `alias ll='ls -l'`. A definition takes effect on the next complete command, not later on the same semicolon-separated line. Replacements can include shell syntax, such as `alias count='ls | wc -l'`. Quoting the name bypasses expansion. `unalias ll` removes it. `alias` and `unalias` accept multiple names; an unknown name does not prevent processing later names.

Startup files support `if`, `elif`, `else`, and `fi`, including nested branches. For example, add rbenv shims to `PATH` only when rbenv is installed:

```sh
if command -v rbenv >/dev/null 2>&1; then
  export PATH="${RBENV_ROOT:-$HOME/.rbenv}/shims:$PATH"
fi
```

For `rbenv shell` and Tab completion, use `eval "$(rbenv init - bash)"` instead of the `export PATH` line. The generated bootstrap and completion script from rbenv 1.3.2 run natively in `zledsh`. Try typing `rbenv shell sys` and pressing Tab.

### Upgrading from `kwsh`

`zledsh` does not read the old startup files or saved ChatGPT state automatically. Existing files are left untouched.

- Update launch commands and shebangs to use `zledsh`, and change any `KWSH_` environment variables to `ZLEDSH_`. Script filenames do not need to change.
- Copy `~/.kwshrc` to `~/.zledshrc` and, if you use the shared startup file, copy `~/.kward/kwshrc` to `~/.kward/zledshrc`. Review the files for old names. `HISTFILE` can still point at your existing history file.
- For ChatGPT, sign in again with `zledsh --chatgpt`, or, after closing both shells, move `~/.kwsh` to `~/.zledsh` if the destination does not exist. Keep the directory at mode `0700` and the session file at mode `0600`.

### Script with `zledsh`

Run a script with `zledsh ./setup.zledsh arg1 arg2`. The script path becomes `$0`; its arguments become `$1`, `$2`, and so on. The script need not be executable, and its commands can still read from stdin. If the script file is missing, `zledsh` reports the error and exits with status 127 without reading stdin. Use `zledsh -- script-name` if the name starts with `-`. To read the script itself from stdin and pass it arguments, use `zledsh -s arg1 arg2 < setup.zledsh`. `zledsh` enables blocking reads on FIFO or terminal stdin if needed, even when commands come from `-c` or a script file. Stdin stays in blocking mode after the shell exits.

A command-file operand is opened directly, relative to the working directory if necessary; `zledsh` does not search `PATH` for it. Without `-i`, the shell is interactive only when it reads commands from stdin and both stdin and stderr are terminals. `-i` forces interactive mode; `+i` cancels an earlier `-i` without suppressing automatic terminal detection. User startup files (including `ENV`) are skipped when either the real and effective user IDs or the real and effective group IDs differ. A script or `-c` command string containing only blanks or comments exits with status 0 unless a startup file explicitly exits the shell. Prompts, execution traces, and shell diagnostics go to stderr; ordinary command output goes to stdout unless redirected.

Shell input has no fixed line-length limit. File-name expansion does not read file contents or impose a file-size limit. Input and output redirections use the host's open-file offset limits: on supported macOS and Linux systems, `off_t` is signed 64-bit, and the filesystem and process resource limits may set lower bounds. The shell adds no lower offset limit of its own.

Use `set -- first "two words"` to replace the positional arguments without changing `$0`, or `set --` to clear them. `$-` shows the active single-letter shell flags, including `i` in an interactive shell.

Use `set -o pipefail` (or start with `zledsh -o pipefail`) to report the rightmost failing stage in a pipeline, or zero if all stages succeed. `!` negates that result. `set +o pipefail` restores the default.

`set -f` (also `set -o noglob` or `zledsh -f`) disables filename expansion without disabling field splitting or `case` patterns. Use `set +f` to enable filename expansion again.

`set -C` (also `set -o noclobber` or `zledsh -C`) makes `>` refuse to write to an existing regular file, including through a symbolic link. It also rejects dangling symbolic links and still allows output to devices and FIFOs. Use `>|` to overwrite deliberately; `>>` still appends. `set +C` restores the default.

Use `ulimit -a` to inspect resource limits or `ulimit -S -n 128` to set a soft limit on open files in the current shell and its children. Use `-H` for a hard limit; lowering it is generally irreversible for an unprivileged shell. `ulimit -t` reports the per-process CPU-time limit in seconds; use `ulimit -S -t 60` to set a soft CPU-time limit.

`set -a` (`set -o allexport`) exports variables as they are assigned. `set +a` stops automatically exporting new assignments without clearing existing export attributes.

Use `zledsh -n ./script` to check syntax without running commands, expanding words, or opening redirections. In noninteractive execution, `set -n` switches to syntax checking for the rest of the input; interactive shells ignore its effect.

`set -u` (`set -o nounset`) diagnoses unset parameters in ordinary parameter and arithmetic expansions. Empty values, `$@`, `$*`, and explicit defaults such as `${name:-default}` still work. Noninteractive execution stops on an unset-parameter expansion error; an interactive shell stays open.

`set -e` (also `set -o errexit` or `zledsh -e`) exits on an unhandled command failure. It does not exit merely because a condition, a negated pipeline, or a non-final command in an `&&`/`||` list fails. Pipeline failures use the current `pipefail` setting. Turn it off with `set +e`.

Use `set -v` (`set -o verbose`) to echo shell input to stderr as it is read. Use `set -x` (`set -o xtrace`) to trace expanded commands on stderr before running them. The trace starts with `PS4` (default `+ `). Turn the options off with `set +v` and `set +x`.

Verbose input and traces can reveal secrets in terminal scrollback and explicit redirections, even while history is paused. zledsh does not add diagnostic output to history and drops agent output snapshots that overlap its own or its native workers’ diagnostic writes. This does not redact ordinary command output or traces from independently launched shells.

At startup, `PWD` keeps a valid inherited absolute path (including symlink components), or uses the physical working directory when the inherited value is missing or invalid.

Use `command -v name` to see how a name resolves, or `command -V name` to include its category. Neither form runs the named command. `type name` provides a similar description and diagnoses missing names. `command -p` searches `/usr/bin:/bin` without changing the `PATH` passed to the utility.

Use `hash name` to remember an external utility’s location, `hash` to list remembered locations, and `hash -r` to clear them. Changing `PATH` or directories clears the list. If a remembered executable stops working, lookup retries `PATH`.

Use `times` to report accumulated user and system CPU time for the shell and its completed children.

When `exit` or `return` ends a trap action without an explicit status, it uses the status from before the trap began.

`break n` and `continue n` target the outermost enclosing loop if `n` exceeds the nesting depth.

The `:` builtin expands its arguments and applies redirections, then ignores the arguments (including non-UTF-8 values) and returns zero.

Use `unset -f name` to remove a function, or `unset -v name` to remove a variable. With neither option, `unset` acts only on variables.

Use `readonly name=value` to protect a shell variable from reassignment or `unset`. `export name` can still export the existing value. `readonly -p` lists protected variables as reusable commands, including non-UTF-8 values.

Use `export -p` to list exported shell variables as reusable `export` commands. The listing preserves non-UTF-8 values and distinguishes unset names from empty values.

Bare `set` writes scalar assignments that can be replayed in a fresh `zledsh`. It preserves non-UTF-8 values and sorts variable names using `LC_COLLATE`. Treat all three listings like their underlying variables: they can contain secrets.

Prefix a command with an assignment to override a variable for that command, for example `LC_ALL=C sort names.txt`. The value is temporary for ordinary commands and functions. A direct special builtin such as `:` or `export` keeps the assignment in the current shell.

Use `while getopts 'ab:' opt; do …; done` to parse script flags; `b:` requires a value and puts it in `$OPTARG`. After the loop, run `shift "$((OPTIND - 1))"` to leave only operands. Set `OPTIND=1` before parsing a new argument list.

Use `umask 077` to restrict new files to their owner. `umask -S` shows permitted bits as `u=…,g=…,o=…`; those symbolic forms also work as input. Changes apply to subsequent file creation in the shell and its children, but not to the parent shell if made in a subshell or pipeline stage.

`exec program args…` replaces `zledsh` with an external program without changing its process ID. A failed replacement exits a noninteractive shell. With no program, `exec` keeps its redirections in the current shell. If a later redirection fails and the shell stays open, earlier successful redirections still take effect. For example, `exec 3>log` opens a log descriptor, and `exec 3>&-` closes it.

Use `set -o ignoreeof` to keep an interactive terminal session open when you press Ctrl+D at an empty prompt. Leave with `exit`, or restore the default with `set +o ignoreeof`. A closed input pipe or disconnected terminal still ends the session.

Use `bg` to resume the most recently suspended job, or `bg %1 %2` to resume specific jobs. Each resumed job is announced on stdout as `[job-number] command`. An explicitly selected running job succeeds silently. Missing or ambiguous job IDs are diagnosed on stderr without skipping later operands. With job control disabled (`set +m`), `bg` fails without resuming anything. Use `jobs -p` to print background job process-group leaders, one per line, or `jobs -p %1` to select one job. With job control enabled, a background pipeline’s last stage is its group leader, so `jobs -p` and `$!` agree for that job. For a job started without job control, `jobs -p` reports its associated PID, not its private process group. Turning job control off does not hide existing jobs. Subshells and pipeline stages do not inherit the parent’s job list.

`fg` prints the selected job’s command line to stdout before handing it the terminal. The shell waits for the job and reports its status in `$?`. With job control disabled, `fg` fails without moving the job.

Use `kill "$pid"` to send `TERM`, `kill -s 0 "$pid"` to check whether you can signal a process without sending a signal, or `kill -s TERM %1` to signal a background job in this shell. A job started under job control is signaled as a group even after `set +m`; a non-job-control job is signaled by PID. You can also use `%+` or `%%` for the current job, `%-` for the previous job, `%prefix` for a command prefix, or a quoted `'%?substring'` for a command substring. Ambiguous matches are errors. Prefix and substring selectors match the recorded shell command, not a process ID. Literal nonblank whitespace in the command remains part of that text. Use `kill -l` to list uppercase signal names without the `SIG` prefix, or `kill -l "$?"` immediately after a process stops or terminates by signal to look up its name. `kill -l` also accepts native signal numbers. On Linux, real-time names are `RTMIN`, `RTMIN+N`, and `RTMAX`. For sending, prefer `kill -s NAME`; the POSIX XSI numeric shorthands (such as `-15` for `TERM`) are distinct from the native-number lookup.

Use `trap 'cleanup_command' EXIT` to run cleanup when the shell exits. The action sees the original exit status in `$?`. Use `trap 'printf "interrupted\n"' INT` to catch a signal, `trap '' INT` to ignore it, or `trap - INT` to reset it. Signal actions run after a foreground command completes; the `wait` builtin returns early if a trapped signal arrives. An invalid trap condition prints a warning and returns a nonzero status without aborting the shell. Caught actions reset in subshells, while ignored signals stay ignored. Trapped signals run at an idle editing prompt without a keypress or losing the draft. Delivery during plain script input or a blocked `read` can still be deferred until command processing resumes.

Interactive `zledsh` ignores `SIGQUIT` and `SIGTERM` by default. It also ignores `SIGTTIN`, `SIGTTOU`, and `SIGTSTP` in both `set -m` and `set +m` modes. A `SIGINT` sent to the shell cancels an active line edit and otherwise has no effect unless trapped. This differs from typing Ctrl+C during a foreground job, which targets the job. These shell-only defaults do not make foreground commands ignore the same signals; explicit `trap` settings can override the shell’s defaults.

`cd` and `pwd` preserve logical paths by default, including symbolic links. Use `cd -P` or `pwd -P` for physical paths. `cd -` returns to the previous directory and prints it. Logical `cd` uses a short relative path when the absolute path would exceed the system pathname limit and the current directory is its prefix; `PWD` still records the full logical path. Set `CDPATH` to a colon-separated list to search for relative directory names; use `cd ./name` to bypass that search.

With `cd -P -e`, status 1 means the directory changed but the shell could not determine its physical path for `PWD`. A failed directory change returns status 2 in this mode.

Use `pushd directory` to change directories while saving the current one, `popd` to return, and `dirs` to view the stack. Bare `pushd` swaps the top two entries; `+N` and `-N` select entries from the left or right, starting at zero.

A direct special builtin can terminate a noninteractive script on a usage or redirection error, even without `set -e`. Use `command` to handle the error as a status instead: `command export 'bad-name' || printf 'export failed\n'`. A nonzero result from successfully executed code, such as `eval false`, is not itself a builtin error. An invalid `shift` count leaves positional parameters unchanged; use `command shift` if a noninteractive script should handle the failure instead of exiting.

If a `for` loop tries to assign to a readonly variable, the loop stops. In a noninteractive script this also exits the shell, even without `set -e`. The first command in a `for` or `case` body can read the preceding command’s status with `$?`.

Use `zledsh -i` to force interactive input even on a pipe. It loads startup files, prints prompts, and keeps reading after a syntax error. With `-ic`, the shell reports a syntax error, skips the invalid input unit, and resumes at the next one in the command string. Raw editing and terminal job control still require a terminal.

Use `zledsh -o plainprompt` at launch or `set -o plainprompt` in a session to treat leading `?` and `history pause`, `history resume`, and `history status` lines as normal shell input. This only disables those prompt shortcuts. It does not change the current history recording state. Use `set +o plainprompt` to restore the shortcuts.

Use the same syntax in your startup files, `zledsh -c`, redirected stdin, or at the prompt. `&&` and `||` short-circuit, and `!` reverses a pipeline’s exit status. `for`, `while`, and `until` support `break` and `continue`. `case` selects the first matching pattern, with `*`, `?`, bracket expressions, and `|` alternatives. Quote metacharacters to match them literally; unlike filename patterns, `case` patterns can match slashes and leading dots. End a branch with `;&` to run the following branch without testing its pattern. Use `{ list; }` to group commands without isolating changes to variables or the working directory. Use `( list )` to isolate those changes and `exit` in a subshell. A complete compound command can end a list directly before a closing keyword, as in `if (true) then printf yes; fi`. A simple command still needs a separator there: `if true; then printf yes; fi`. An unquoted reserved word is syntax in a keyword position, but the same spelling can be an argument or an ordinary command word after a redirection or assignment prefix. Quote the name to run a utility with that spelling in command position, for example `'in'`. Functions declared as `name() { ...; }` support positional arguments, `local`, `shift`, and `return` in standalone calls and pipeline stages. Functions and compound commands in a pipeline run in isolated shell environments.

Use `[[ -f $file && $file == *.rs ]]` for conditions without field splitting or pathname expansion. `==` and `!=` match shell patterns unless the pattern is quoted; `=~` matches a POSIX extended regular expression (put expressions with shell operators in an unquoted variable, as in `[[ $value =~ $regex ]]`). The supported subset includes common file and string tests, arithmetic comparisons, and short-circuiting `&&`, `||`, and `!`. Regex captures (`BASH_REMATCH`) are not provided.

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

Use `<<'EOF'` to keep the body literal, or `<<-EOF` to strip leading tabs, not spaces. Unquoted bodies support the shell's parameter and `$(…)` expansions. At the prompt, Ctrl+C cancels an unfinished here-document without running its command.

Unquoted `~` and `cd` with no operand use the current `HOME`, not the login database, and accept native pathname bytes. Interactive startup uses the launch environment’s `HOME` to find rc files; the `%~` prompt abbreviation uses the current `HOME` as text. An explicit `~login` looks up that account’s initial directory. In assignments, both tilde forms work just after `=` or an unquoted `:`, as in `PATH=~/bin:~root/bin`. Unknown logins and quoted tildes stay literal. A backslash-newline continuation does not break a tilde prefix.

Use `${#value}` to get a value’s character count. `${#}` is the argument count and can itself take a modifier, as in `${#:-0}`. `${value:=default}` sets and substitutes the default if `value` is unset or empty; `${value:?message}` reports an error instead and exits a non-interactive shell. Without the colon, these operators test only for an unset parameter. Quote text inside an operator word when it should stay together, as in `${value:-"two words"}`.

`${value#pattern}` removes the shortest matching prefix and `${value%pattern}` removes the shortest matching suffix. Use `##` or `%%` for the longest match. With no match, the value is unchanged. Quote the pattern itself to make its metacharacters literal, as in `${value#"*"}`.

An unquoted backslash followed by a newline joins physical lines. Reserved words, alias names, assignments, and redirect descriptor prefixes can span those lines; a continuation does not quote the joined text. This also applies inside nested parameter, command, and arithmetic substitutions. Single quotes and quoted here-documents preserve literal backslash-newline pairs. At the end of a command string or script, a trailing backslash-newline is removed rather than reported as a syntax error. For example, `&&`, `||`, case terminators, and redirection operators such as `>>` can continue between their characters without adding a space. Function and `for` variable names and parameter expansions, such as `${name:-word}`, can also span a continuation. A `for` header can put `in` on the next line; `for name do …; done` iterates over the positional arguments. A redirect target on the next physical line may be indented.

Use `$'…'` for quoted text with escapes, such as `$'first\nsecond'`. The result stays one argument. Numeric escapes can produce non-UTF-8 bytes; a NUL escape ends the quoted value. Named control escapes `\e` and `\cX` use the active character locale and fail if it cannot encode the character. Here-document delimiters can span a continuation and use the source encoding.

Unquoted parameter expansions and `$(...)` results in command arguments are split using `IFS` (space, tab, and newline by default). A custom `IFS` is interpreted in the selected `LC_CTYPE` locale; splitting keeps every byte that is not part of a delimiter. Quote expansions like `"$value"` to keep whitespace and empty values in one argument. Assignments, redirection filenames, and here-document bodies are not field-split.

After field splitting, unquoted `*`, `?`, and bracket patterns such as `[a-z]` expand to matching filenames. For example, `printf '%s\n' *.txt` lists matching paths, one argument per filename even if it contains spaces. Quote or escape patterns to pass them literally. A pattern with no matches stays unchanged. Wildcards do not cross `/` or match a leading dot unless the pattern starts that part with a dot. Redirection filenames remain literal with respect to pathname expansion, including at the prompt. Shell patterns use `LC_CTYPE` for character matching and `LC_COLLATE` for collation and pathname ordering, with `LC_ALL` overriding both and `LANG` supplying defaults. Unavailable categories fall back to C; ties sort bytewise. On filesystems that accept non-UTF-8 names, glob matches reach external commands unchanged. Positional arguments, scalar assignments and exports, `read` records, and command substitution can also pass non-UTF-8 bytes to external commands. Redirection paths, expanded here-input, `cd` and `pwd` paths, function arguments, `set --`, `for` values, and `printf %s` also preserve bytes. Text-only builtin operands and editor, history, and agent text still require UTF-8.

Enable `set -o globstar` to match across directories with `**`, as in `printf '%s\n' **/*.rs`. Recursive walking skips hidden entries and does not descend into symlinks it encounters. Use `set +o globstar` to turn it off.

Brace expansion generates arguments before parameter and pathname expansion: `printf '%s\n' src/{lib,main}.rs` yields two paths, and `{01..05..2}` yields `01`, `03`, and `05`. Quote or escape braces to keep them literal. Braces produced by a variable are not expanded, and an opening brace immediately after an unquoted dollar sign is not a brace-expansion opener.

Use `"$@"` to forward each positional argument unchanged, including empty arguments. `"$*"` instead joins them into one argument using the first character of `IFS` in the selected character locale (a space if unset, no separator if empty). Unquoted `$@` and `$*` split each positional argument separately. `${?}` and `${!}` are the braced forms of the last status and background process ID. `$$` (or `${$}`) is the invoked shell’s PID, even inside a subshell or command substitution. `PPID` is initialized to that shell’s parent PID.

`$(...)` captures stdout in an isolated `zledsh` process. It inherits the surrounding input and open descriptors, so a read inside it can advance a file or pipe shared with the caller. Quote it to keep the result as one argument. Subshells copy shell variables, functions, aliases, and options, but do not inherit waitable jobs. `eval`, `.` and `source` execute native `zledsh` syntax in the current shell. For example, `. ./setup.zledsh` loads a script into an existing session. With no slash in the filename, `.` searches `PATH` for a readable file, with no implicit current-directory fallback. `return` ends only the innermost sourced file or function, leaving its caller running. This is a scripting subset, not a Bash interpreter: associative arrays are unsupported. Use `$((expression))` for signed integer arithmetic, including assignments and short-circuit operators. Arithmetic operands allow parameter and command substitutions; a backslash before `$` or a backquote keeps that character literal. Invalid arithmetic reports an expansion error. As a command, `((expression))` uses the same operators, writes no result, and succeeds only when the value is nonzero. Backquoted command substitution also runs natively; prefer `$(...)` when nesting substitutions.

The completion subset supports indexed array literals, `"${name[@]}"`, `"${name[index]}"`, and `unset 'name[0]'`. Register a trusted callback with `complete -F function command`. On simple drafts, it receives decoded literal words (including quotes and escapes) in `COMP_WORDS` with the cursor index in `COMP_CWORD` and returns candidates in `COMPREPLY`. `compgen -W wordlist -- prefix` matches a whitespace-separated list. A callback can run local commands, but runs in a separate, time-limited shell so its changes to shell variables and cwd do not carry back to the prompt.

At the `zledsh` prompt:

- Use **Ctrl+R** to search history backward by substring or **Ctrl+S** to search forward. Matches update in place, even when they wrap. Repeat the key to step through matches; use **Enter** to run the match, or **Ctrl+G** to return to your draft. Up and Down recall commands by prefix; **Ctrl+P/N** step through all entries.
- Use **Alt+B / Alt+F** to move by word, or Left/Right, Home/End, and **Ctrl+A / Ctrl+E** to move the cursor. **Delete** removes the character under the cursor. **Ctrl+L** clears the screen without discarding the draft.
- **Ctrl+W** cuts the previous word, **Ctrl+U** cuts to the start of the draft, and **Ctrl+K** cuts to the end of the current line. **Ctrl+Y** pastes the most recent cut. **Alt+D** cuts forward by a word and **Alt+Backspace** cuts backward. After yanking, **Alt+Y** replaces the pasted text with the next saved cut. Consecutive cuts are combined in order.
- **Tab** completes simple command names or paths, including `~/` paths and paths with spaces typed using quotes or backslashes. If several matches are possible, the first Tab fills in their shared prefix and shows a grid below the draft. Press **Tab** again to highlight the next match or **Shift+Tab** to go back. The grid closes when you resume editing or press Enter.
- **Tab** after a filename pattern in a simple command, such as `ls *.md`, replaces the pattern with all matching paths without running the command. Use `ls **/*.md` for a recursive search. This works even when `globstar` is off; pressing Enter without expanding first still follows the `globstar` setting. Unmatched patterns stay unchanged, and `set -f` disables this expansion.
- **Alt+.** inserts the last argument of the most recent simple command, with its original quoting. It does not run the draft and is disabled in private mode.
- **Ctrl+X Ctrl+E** opens the draft in `VISUAL`, `EDITOR`, or `vi` (an executable name or path, not a shell command). Saving returns the text to the prompt without running it. A failed or interrupted editor keeps the original draft. Private drafts never go to the external editor.
- Bracketed paste keeps line breaks visible and lets you edit the pasted text before pressing **Enter** to run it. **Ctrl+_** undoes edits to the current draft, including a paste; undo does not carry across prompts or recalled history entries.

Use `set -o vi` for modal command-line editing. Type in insert mode, press **Esc** for command mode, and press **Enter** in either mode to run the line. The next prompt starts in insert mode. `set +o vi` restores the standard editor. `TERM=dumb` and terminals using a non-UTF-8 input encoding keep the canonical input path.

- Move with `h`, `l`, `w`, `b`, `0`, or `$`; use `f` followed by a character to find it. Try `3x` to cut three characters, `p` to put them back, `u` to undo, or `.` to repeat an edit.
- Use `k` and `j` to browse history without losing your draft. `/pattern` searches backward and `?pattern` searches forward; `^` anchors the match at the start of the line. Use `n` or `N` to repeat the search. Use `v` to open the current line in `vi`, or `12v` to open history entry 12; saving and exiting runs the edited commands.
- Use `=` to display shell word expansions without changing the draft. It can run command substitutions in the selected word. Use `\` to complete the common pathname prefix or `*` to insert all pathname matches; these two keys do not run command substitutions. Use `#` to save the draft as a comment without executing it. A shell alias named `_a` can supply editing keystrokes for `@a`.

Insert mode uses the terminal's configured erase, kill, interrupt, and EOF characters. Use **Ctrl-V** to quote the next input byte. Private mode disables history navigation and external editing and does not retain vi save or repeat state between lines.

History stays in memory unless you set `HISTFILE` before history is first used (normally before the first prompt), for example with `export HISTFILE="$HOME/.zledsh_history"` in `~/.zledshrc`. The shell keeps the initial history path and size for the session; it does not create `~/.sh_history` by default. `HISTSIZE` defaults to 512. Sessions sharing a file serialize updates, keep stable command numbers without optional wrapping, and preserve the original command bytes. Submitted `?` requests and commands run by the agent are separate history entries, in order. Prepared drafts are only recorded if you submit them. Unsafe history files are left untouched. Use `history pause` before entering sensitive text and `history resume` afterward. Pausing clears saved cuts and disables search, saving cuts, and yanking. It does not erase earlier history or hide input from terminal scrollback.

`set -o nolog` (or `zledsh -o nolog`) enables an obsolescent compatibility option; `set +o nolog` or `zledsh +o nolog` turns it off. The shell reports the setting but does not change history recording: function definitions are still recorded. Use `history pause`, not `nolog`, to pause history.

Use `fc -l` to list the last 16 entries, `fc -lnr` to omit numbers and reverse the order, or `fc -l -3 -1` for a range. Use `fc` to edit and replay the previous entry, `fc -e vi 12` to choose an editor, or `fc -s old=new -1` to replay with a substitution. The default editor comes from parameter-expanded `FCEDIT`; when unset or empty it is `ed` on `PATH`. An edited range is passed to the editor as one file. Replay runs in the current shell with the assignments and redirections supplied to `fc`, and records each replayed command unit instead of recording the invocation. A failed editor does not replay or record the edited commands. `fc` is unavailable in pipeline or substitution workers, private mode, and agent commands; its output is excluded from agent snapshots.

For local mailbox notifications, set `MAIL` to a file or `MAILPATH` to a colon-separated list. A set `MAILPATH` overrides `MAIL`. Each entry can use `path%message` (write `\%` for a literal percent in the path); messages allow parameter expansion. The shell checks before primary prompts, every 600 seconds by default or at each primary prompt with `MAILCHECK=0`. It reports creation or modification after the first observation.

### Try ChatGPT subscription sign-in

On Linux, browser sign-in requires `xdg-open` and a desktop browser. The first time, start `zledsh --chatgpt`, then continue in your browser with a ChatGPT account eligible for plan usage. Back at the `zledsh` prompt, try `? Say hello in one sentence`. No API key, Codex CLI, or local provider executable is needed. This uses [OpenAI’s Sign in with ChatGPT flow](https://developers.openai.com/siwc/token-sharing-open-source/sign-in) and the [Responses API for ChatGPT plan usage](https://developers.openai.com/siwc/token-sharing-open-source/models-and-inference).

By default `zledsh` selects the first listed model in the account’s catalog and uses that model’s default reasoning effort. To override either, add `~/.zledsh/chatgpt.json` and restart `zledsh`:

```json
{
  "model": "your-model-slug",
  "reasoning_effort": "medium"
}
```

Use a model slug listed for your account. Omit either setting to keep its default. [Reasoning effort](https://developers.openai.com/api/docs/guides/reasoning) can be `none`, `minimal`, `low`, `medium`, `high`, or `xhigh`, depending on what your model supports. `ZLEDSH_CHATGPT_MODEL` and `ZLEDSH_CHATGPT_REASONING_EFFORT` override the corresponding file settings. For example, run `ZLEDSH_CHATGPT_REASONING_EFFORT=high zledsh`. `--chatgpt` takes precedence over a configured local provider. The JSON file does not depend on `.zledshrc` parsing.

Try `? which directory are we in?` or `? how many directories are here?`. ChatGPT gets the current working directory and a count from filesystem metadata; it doesn't have to guess from `ls`. The count excludes hidden directories and symlinks.

Ask `? create an empty file called foo.txt` to let the agent act in the live shell. `zledsh` prints the prompt and `touch foo.txt` **before** executing it, then sends the result back to ChatGPT. Agent commands run with your shell's permissions and without a separate confirmation; they are not sandboxed. Each call can run one supported `zledsh` command or pipeline, with stdin closed to keyboard input. Commands have no time limit; press Ctrl+C to interrupt the foreground command. Ask it to *prepare* a command instead to get an editable draft that runs only when you press Enter.

For questions about current state, the agent uses live session metadata or checks with a fresh read-only shell command rather than relying on previous output. A successful shell command ends the turn without a recap by default. The agent can request a follow-up if it needs another step or has information to add. If a reply is needed, it should add only what the terminal hasn’t already told you.

Each request also sends your question, up to 128 visible directory names, and the most recent command, exit status, and a bounded snapshot of its terminal output. Terminal output from agent commands can also be sent back to ChatGPT. Output is omitted if you type during the command, if it uses terminal controls such as an alternate screen, or if it exceeds 32 KB. Redirected output, shell history, and terminal input are not sent.

ChatGPT also gets the last four completed questions and replies in this shell, limited to 4 KiB each. This follow-up context stays in memory and does not include old tool transcripts.

Use `history pause` before handling sensitive data. It clears the follow-up context and last-command snapshot and blocks requests until `history resume`. The live directory is shared again after you resume. Ctrl+C discards a pending answer and returns to the prompt.

Later sessions can start with plain `zledsh`: if no local provider is configured, the first `?` prompt uses the saved ChatGPT account. `zledsh --chatgpt` also reuses the saved account and only opens a browser when sign-in is needed. `zledsh` refreshes access before expiry. Access and refresh tokens are in `~/.zledsh/chatgpt-session`, an owner-only (`0600`) file, separate from shell config and history. It is not encrypted; do not share it. The installation identifier is in `~/.zledsh/chatgpt-host`. `zledsh` creates `~/.zledsh` with mode `0700`. This preview supports one saved account. Quit other `zledsh` sessions, then run `zledsh --chatgpt-sign-out` to remove saved local sessions without changing model settings or moving legacy files. This does not revoke the grant; use your ChatGPT settings for revocation.

### Use a local provider

The experimental `?` prompt is available in interactive `zledsh` with the line editor enabled. Set `ZLEDSH_ASSISTANT_EXEC` to the absolute path of a trusted local provider executable. It receives a JSON object with `instruction` and `context` (`cwd`, `last_command`, `exit_status`, and `last_output`) on stdin and returns a JSON object with optional `answer`, `directory`, and `draft` strings. It does not receive shell history or terminal input. The optional directory changes the live shell’s cwd; a draft is placed in the editor and only runs if you submit it. Ctrl+C cancels the turn, and private mode blocks requests.

## Transform text in a pipeline

```sh
printf '%s\n' '1 2 3' | zledsh --filter 'reverse the list'
# 3 2 1
```

`--filter` reads all of stdin through EOF and sends it in one request. Input must be UTF-8 and at most 64 KiB; larger input is rejected, not truncated. Quote the instruction as one argument (up to 8192 bytes). On success, stdout contains only the result, with no newline added by `zledsh`. Errors go to stderr and return a nonzero status.

Filter mode uses the exported `ZLEDSH_ASSISTANT_EXEC` if set, or your saved ChatGPT session otherwise. Use `zledsh --chatgpt --filter 'instruction'` to force ChatGPT. If sign-in is needed, the pipeline fails without opening a browser; run `zledsh --chatgpt` separately to sign in. Filter mode does not load startup files, send shell history or command context, or execute anything returned by the provider. With ChatGPT, your instruction and input are sent to OpenAI; only pipe in data you intend to share.

A local provider must support filter requests: it receives `{"mode":"filter","instruction":"reverse the list","context":{"input":"1 2 3\n"}}` and returns an `answer` string, for example `{"answer":"3 2 1\n"}`. An empty answer is valid. `directory` and `draft` are ignored. The interactive `?` protocol is unchanged.

## Current limits

`zledsh` is not a drop-in replacement for POSIX `sh` or Bash. It does not claim POSIX conformance. Shell source cannot contain literal NUL bytes.

The first nonempty setting among `LC_ALL`, `LC_CTYPE`, and `LANG` at startup controls how commands are read. Use `LC_ALL=C zledsh script` (or `LC_ALL=POSIX`) to treat each source byte as a separate character. Use an installed UTF-8 locale, such as `LC_ALL=en_US.UTF-8`, for UTF-8 source and the line editor, or select the installed locale that matches your script's encoding. When the locale is unset or unavailable, zledsh retains its UTF-8 compatibility mode with ASCII lexical blanks. With `C`, `POSIX`, or another non-UTF-8 source locale, interactive input uses the terminal's canonical mode instead of the UTF-8 editor.

Source bytes are preserved in arguments, quoted text, and here-documents. Changing `LC_CTYPE` after startup affects character-based expansion, not tokenization in that shell or its subshells. A newly invoked shell selects its source locale from its own environment.

Shell diagnostics use `LC_ALL`, then `LC_MESSAGES`, then `LANG`. For example, `LC_MESSAGES=fr_FR.UTF-8 zledsh -c ./missing` reports a missing command in French. Built-in French messages cover parameter, syntax, command lookup and execution errors, and common file errors. The shell localizes the diagnostic heading even when the detail falls back to English. Other languages fall back to English. Script-supplied text, such as `${name:?message}`, is never translated. Use [`NLSPATH`](docs/message-catalogs.md) to override shell and native utility diagnostics with a `gencat` catalog. Regular expressions do not use this message locale. Alias replacements inside `$(...)` can introduce here-documents, but cannot supply the closing delimiter.

Shell startup files are loaded only for interactive invocations and are skipped when real and effective user or group IDs differ. Named scripts are opened from the supplied path, not searched for on `PATH`.

Shell input has no fixed line-length cap. Redirection descriptors are limited to 0–9. Command substitution captures output without a fixed byte cap, and command substitutions, compound commands, parameter expansions, function calls, and nested `eval` or dot scripts have no fixed nesting count. Very deep input can exhaust the shell's available stack; nested workers can also hit the host's process or file-descriptor limits. Passing a captured value to an external command is still subject to the host's argument-size limits. Arithmetic expansion checks available stack space as it evaluates an expression. Alias expansion detects cycles without a fixed chain length. The brace expansion and `[[ ... ]]` extensions retain separate limits.

## Development

Use Rust 1.85 or newer (edition 2024). From the repository root:

```sh
cargo build --locked
cargo test --locked
cargo fmt --check
```

`cargo test --locked` runs the shell-language, command, and real-terminal regressions. It does not require Ruby, rbenv, or a sibling Kward checkout. On Linux, install util-linux for `/usr/bin/script`, which some Rust unit tests use, and make sure `gencat` is available for the catalog tests (Debian: `libc-bin`). The terminal integration tests also need a working PTY (such as `/dev/pts` in a Linux container) and the system `stty` and `ps` commands.

To run just the terminal integration tests:

```sh
cargo test --locked --test terminal
```

To run the same PTY tests against an installed binary, pass its absolute path:

```sh
ZLEDSH_TEST_BINARY="$HOME/.cargo/bin/zledsh" cargo test --locked --test terminal
```

For a clean release build and the broader installed-binary suite (including locale and invocation tests), see [installed shell verification](docs/installed-sh.md).

If Git is installed on the system PATH, you can also exercise a local `git switch` branch completion callback against a temporary repository:

```sh
cargo test --locked --test terminal git_switch_completes_a_real_local_branch -- --ignored
```

These tests drive the built `zledsh` binary in isolated temporary homes. They cover foreground signals and job control, restoration of terminal settings, startup and editing, completion, history privacy, and assistant turns with fake local providers.

## License

[MIT](LICENSE).
