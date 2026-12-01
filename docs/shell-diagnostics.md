# Shell diagnostic tracing

## Trace a script

To see which expanded command failed, run `zledsh -x ./setup.zledsh`. To trace just one section of a script, wrap it in `set -x` and `set +x`.

Use `set -v` (`set -o verbose`) to echo shell input to stderr as it is read. Use `set -x` (`set -o xtrace`) to trace expanded commands on stderr before running them. The trace starts with `PS4` (default `+ `). Turn the options off with `set +v` and `set +x`.

Verbose input and traces can reveal secrets in terminal scrollback and explicit redirections, even while history is paused. zledsh does not add diagnostic output to history and drops agent output snapshots that overlap its own or its native workers’ diagnostic writes. This does not redact ordinary command output or traces from independently launched shells.

## Trace behavior and capture boundaries

[POSIX.1-2024 `set`](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#set) defines verbose input and execution tracing. In zledsh, the trace includes the command that disables tracing. `PS4` supports parameter and arithmetic expansion, but not command substitution.

The interactive PTY relay sees stdout and stderr together. Echoes produced while editing or reading input before a capture starts are drained outside the capture. Diagnostics during a capture can originate in the current shell, sourced files, eval, functions, substitutions, pipeline stages, and background workers. Background workers can write during a later command's capture. A flag checked only at the end of the command cannot detect those writes or tracing toggled on and off inside the command.

Use a session-local diagnostic generation shared with native shell workers. A snapshot is eligible only if no diagnostic write overlaps its capture boundaries. Do not suppress POSIX stderr output in private mode. This boundary does not attempt to classify ordinary output from arbitrary external programs or independently launched shells.
