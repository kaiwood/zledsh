# Installed shell verification

This checks the **shell component**, not [POSIX.1-2024 conformance](https://pubs.opengroup.org/onlinepubs/9799919799/basedefs/V1_chap02.html). The candidate is the unpublished `zledsh` 0.4.0 build at `0dbfd4f069777e53a5de5e65d30765b5e1acfdfb`, not the `v0.4.0` tag. The project supports macOS and Linux; this run targets arm64 on macOS 26.5.1 and Debian 12.14 in a Linux container. Neither User Portability nor XSI is in scope as a profile; individual tests for those features are not profile evidence.

## Environment under test

Invoke the installed `bin/zledsh` by absolute path, with `-c`, a script path, or `-s` for stdin, as in the [`sh` utility specification](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/sh.html). For interactive tests, attach stdin and stderr to a real PTY. Use a fresh working directory and home without startup files or saved state. Clear the environment and set `HOME`, `PATH=/usr/bin:/bin`, and `LC_ALL=C` or `POSIX` for baseline byte-oriented cases. Set `TERM` as required by the terminal fixture. The UTF-8, ISO-8859-1, and Shift-JIS cases explicitly select an installed locale of the indicated encoding; some editor fixtures use the no-locale UTF-8 compatibility default. French diagnostic tests select French `LC_MESSAGES` separately.

There is no separate POSIX mode. Use portable shell syntax for the base assessment. Extensions including brace expansion, indexed arrays, `[[ ... ]]`, `(( ... ))`, `<<<`, `print`, `source`, and interactive startup-file handling are still available. Optional behaviors such as `globstar`, `promptsubst`, and agent turns are not activated by the baseline environment. Some regression fixtures use extensions as test probes (for example, native `print` writes a large variable without an external `exec`). See the [README](../README.md#current-limits) for the scripting and interactive differences.

The host supplies standard utilities not implemented by the shell. In particular, `printf` resolves on `PATH`; the fixtures also use host utilities such as `cat`, `env`, `grep`, `sort`, `sleep`, `ps`, and `stty`. macOS uses the system utilities; the Debian container uses system utilities including GNU coreutils 9.1. The test harness also uses `gencat`, Linux util-linux `script`, and Git for the optional branch-completion fixture. The Debian `printf` is known not to support Issue 8 numbered conversions, so this `PATH` is not a fully conforming utility environment even if the shell dispatches correctly.

## Build and install the candidate

From a repository containing the candidate revision, archive that revision into a fresh directory and install without replacing the user's shell:

```sh
scratch=$(mktemp -d)
mkdir "$scratch/source"
git archive 0dbfd4f069777e53a5de5e65d30765b5e1acfdfb | tar -xf - -C "$scratch/source"
cargo install --locked --path "$scratch/source" --root "$scratch/install"
```

Use the verification checkout containing the acceptance harness for the test commands; the binary under test is the installed one from the pinned candidate.
