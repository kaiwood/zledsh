# POSIX.1-2024 shell portability inventory

This is an inventory of shell-facing requirements, not a claim that zledsh or the host implements either optional profile.

## User Portability

[Section 5 frozen inventory](profile-verification/up-inventory.md) · [Results and blockers](profile-verification/up-results.md)

- [`sh` startup and history](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/sh.html): interactive `ENV`, numbered history, `HISTFILE`, and `HISTSIZE` already have coverage. Audit the precise startup and history rules separately; do not infer full coverage from the existing editor.
- The [interactive guide](interactive-shell.md) documents `fc` listing, editing, and replay; `ignoreeof` and `vi`; and mailbox notifications. The [job control guide](shell-signals.md) covers `monitor`, asynchronous `notify`, and `jobs`. This is not a full audit of their User Portability requirements.
- [`set -o nolog`](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#set) is an obsolescent User Portability option, not a base or XSI requirement. zledsh accepts `-o nolog` and `+o nolog` both in `set` and [at invocation](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/sh.html#tag_20_110_04). It reports the setting but, as Issue 8 permits, leaves history recording unchanged. Tests cover live and startup toggles, restoring the setting from `set +o` output, and recording function definitions under both settings in a real PTY. This verifies only `nolog`; it does not establish User Portability conformance and is not a base-shell release gate.

## XSI

[Section 5 frozen inventory](profile-verification/xsi-inventory.md) · [Results and blockers](profile-verification/xsi-results.md)

- [`ulimit -t`](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/ulimit.html) (CPU time) is XSI. `-t` queries and sets soft and hard CPU-time limits in seconds.
- [`NLSPATH` and message catalogs](message-catalogs.md): verified for `sh`, Shell Command Language diagnostics, and each native utility with an applicable clause. This does not imply support for the full XSI profile.
