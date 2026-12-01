# Shell signals and job control

## Stop, resume, and list jobs

Ctrl+C interrupts a foreground command or pipeline; Ctrl+Z stops it, and `fg` brings the most recently suspended or backgrounded job to the foreground.

Use `command &` or `first && second &` to start a background job, `jobs` to list jobs, `bg %1` to resume a stopped job in the background, and `fg %1` to bring it to the foreground.

Use `%`, `%%`, or `%+` for the current job and `%-` for the previous one; stopped jobs take precedence. `%prefix` and `'%?substring'` select a unique job by command text. A first `exit` with stopped jobs warns and leaves the shell running; an immediate retry exits.

Use `bg` to resume the most recently suspended job, or `bg %1 %2` to resume specific jobs. Each resumed job is announced on stdout as `[job-number] command`. An explicitly selected running job succeeds silently. Missing or ambiguous job IDs are diagnosed on stderr without skipping later operands. With job control disabled (`set +m`), `bg` fails without resuming anything. Use `jobs -p` to print background job process-group leaders, one per line, or `jobs -p %1` to select one job. With job control enabled, a background pipeline’s last stage is its group leader, so `jobs -p` and `$!` agree for that job. For a job started without job control, `jobs -p` reports its associated PID, not its private process group. Turning job control off does not hide existing jobs. Subshells and pipeline stages do not inherit the parent’s job list.

`fg` prints the selected job’s command line to stdout before handing it the terminal. The shell waits for the job and reports its status in `$?`. With job control disabled, `fg` fails without moving the job.

`jobs` shows the command, its state, and the `+`/`-` markers for the current and previous jobs; `jobs -l` adds the process-group ID for a monitored job or the associated PID for a non-monitored job. Explicitly listing a completed job with `jobs %1` reports and consumes its status. Running asynchronous lists are not terminated or waited for just because the shell exits.

## Wait for background work

```sh
sleep 2 &
pid=$!
wait "$pid"
```

Save `pid=$!` after starting a background job, then use `wait "$pid"` to collect its exit status. Resuming a stopped job with `bg` also updates `$!`; bringing a job to the foreground with `fg` does not. `wait "$first" "$second"` collects both statuses and returns the second. `wait` with no operands waits for all known jobs and discards their statuses. Waiting by PID or job ID consumes the same status; an unknown PID returns 127. The shell keeps completed statuses up to the platform’s `CHILD_MAX` (128 if unavailable) and does not discard live jobs to stay under that limit. Job IDs such as `%1` and `'%?worker'` are local to the shell that owns the job. `wait -n` collects one completed job, optionally restricted to the supplied job IDs or PIDs; it returns 127 when none are eligible. A stopped job is not finished: `wait` keeps waiting until it exits.

## Control background input and notifications

Interactive shells default to `monitor` (`set -m`); controlling-terminal handoff still requires a terminal. `notify` (`set -b`) is off by default. With monitoring enabled, it allows notices while the shell waits for prompt input, a monitored foreground job runs, or `wait` blocks. With `set +m`, `notify` has no effect on notice timing. A completion notice does not consume the status.

Without monitoring, a background job starts with `/dev/null` as stdin unless its input is explicitly redirected. With monitoring, it inherits stdin; a background job that reads from the controlling terminal can be stopped. A foreground command that exits normally can change the terminal settings. For example, `stty tostop` stops background jobs that try to write to the terminal.

## Signal a job or process

Use `kill "$pid"` to send `TERM`, `kill -s 0 "$pid"` to check whether you can signal a process without sending a signal, or `kill -s TERM %1` to signal a background job in this shell. A job started under job control is signaled as a group even after `set +m`; a non-job-control job is signaled by PID. You can also use `%+` or `%%` for the current job, `%-` for the previous job, `%prefix` for a command prefix, or a quoted `'%?substring'` for a command substring. Ambiguous matches are errors. Prefix and substring selectors match the recorded shell command, not a process ID. Literal nonblank whitespace in the command remains part of that text. Use `kill -l` to list uppercase signal names without the `SIG` prefix, or `kill -l "$?"` immediately after a process stops or terminates by signal to look up its name. `kill -l` also accepts native signal numbers. On Linux, real-time names are `RTMIN`, `RTMIN+N`, and `RTMAX`. For sending, prefer `kill -s NAME`; the POSIX XSI numeric shorthands (such as `-15` for `TERM`) are distinct from the native-number lookup.

## Run cleanup with traps

Use `trap 'cleanup_command' EXIT` to run cleanup when the shell exits. The action sees the original exit status in `$?`. Use `trap 'printf "interrupted\n"' INT` to catch a signal, `trap '' INT` to ignore it, or `trap - INT` to reset it. An invalid trap condition prints a warning and returns a nonzero status without aborting the shell.

When `exit` or `return` ends a trap action without an explicit status, it uses the status from before the trap began.

[POSIX.1-2024 §2.12](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#tag_19_12) requires caught traps to wait until a foreground utility has completed. In contrast, a trapped signal interrupts the `wait` builtin with status greater than 128, and the trap runs immediately afterward. The order of multiple pending traps is unspecified. [`trap`](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#trap) requires `EXIT` on normal termination; running it on a default fatal signal is optional and zledsh does not do so. Native subshells reset caught actions and retain ignored signals. `$(trap)` does not keep caught actions active: the listing shows the inherited actions until the subshell changes a trap. A trap action preserves the previous status unless it exits the shell or returns from the interrupted function or sourced file.

## Signals at the prompt and during reads

Interactive `zledsh` ignores `SIGQUIT` and `SIGTERM` by default. It also ignores `SIGTTIN`, `SIGTTOU`, and `SIGTSTP` in both `set -m` and `set +m` modes. A `SIGINT` sent to the shell cancels an active line edit and otherwise has no effect unless trapped. This differs from typing Ctrl+C during a foreground job, which targets the job. These shell-only defaults do not make foreground commands ignore the same signals; explicit `trap` settings can override the shell’s defaults.

Trapped signals can run at an idle editing prompt without a keypress or losing the draft.

The editor checks the pending flags before blocking, on an interrupted poll, and at most every 100 ms while signal handlers or live jobs are active. The signal handler still only sets atomic flags. Trap actions run with the terminal in cooked mode; the editor then restores its mode and redraws the draft. An interrupted history search returns to the original draft. No wakeup descriptor is needed or inherited by a child.

Plain script input and the `read` builtin still use restartable reads, so caught actions can be deferred until command processing resumes. The foreground process collector retries interrupted waits intentionally; background `wait` instead checks for a pending trap between nonblocking collections and leaves the job available for a later wait.
