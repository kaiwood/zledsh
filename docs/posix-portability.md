# POSIX.1-2024 shell portability inventory

This is an inventory of shell-facing requirements, not a claim that zledsh or the host implements either optional profile.

## User Portability

- [`sh` startup and history](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/sh.html): interactive `ENV`, numbered history, `HISTFILE`, and `HISTSIZE` already have coverage. Audit the precise startup and history rules separately; do not infer full coverage from the existing editor.
- The [README](../README.md#script-with-zledsh) documents current `fc` listing, editing, and replay; `monitor`, asynchronous `notify`, and `jobs`; `ignoreeof` and `vi`; and prompt-time mailbox notifications. This is not a full audit of their User Portability requirements.
- The compatibility option `nolog` is not implemented. Issue 8 marks it obsolescent and places it in User Portability, not XSI.

## XSI

- [`ulimit -t`](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/ulimit.html) (CPU time) is XSI. `-t` queries and sets soft and hard CPU-time limits in seconds.
- [`NLSPATH` and message catalogs](message-catalogs.md): verified for `sh`, Shell Command Language diagnostics, and each native utility with an applicable clause. This does not imply support for the full XSI profile.
