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

## Run the checks

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --no-fail-fast -- --test-threads=1 --nocapture

ZLEDSH_TEST_BINARY="$scratch/install/bin/zledsh" \
  cargo test --locked --no-fail-fast \
    --test sh_invocation --test posix_boundaries --test portability_audit --test terminal \
    -- --test-threads=1 --nocapture
```

The override must be an absolute path. It selects the installed binary for direct launches, PTY-supervised launches, and explicit child-shell invocations in these four targets. Serial execution reduces timing interference in the PTY suite; `--nocapture` exposes fixture skips. Use `locale charmap` with each fixture's `LC_ALL` to verify the encoding before running the suite. The Debian container needs `locales` (generate `en_US.UTF-8`, `en_US.ISO8859-1`, and `ja_JP.SJIS`), `libc-bin`, and `util-linux`, as well as a working `/dev/pts`.

The installed suite samples these requirements:

- [`sh` OPTIONS, OPERANDS, STDIN, and INPUT FILES](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/sh.html): `sh_invocation` checks invocation, script input, and interactive boundaries. `portability_audit` checks native bytes under `C` and `POSIX`, and source/expansion behavior under UTF-8, ISO-8859-1, and Shift-JIS ([XBD §6.2](https://pubs.opengroup.org/onlinepubs/9799919799/basedefs/V1_chap06.html#tag_06_02)).
- [Shell Command Language §§2.6–2.10 and §2.15](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html): `posix_boundaries` and `portability_audit` cover expansion, grammar, redirection, lookup, native `eval` and dot operands, and substitution over 16 MiB. The ordinary `printf` cases cover decimal conversion, nonzero status and diagnostics, and byte-exact `%s` output. Probe numbered conversion separately, since it depends on the host [`printf`](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/printf.html):

  ```sh
  env -i HOME="$scratch" PATH=/usr/bin:/bin LC_ALL=C "$scratch/install/bin/zledsh" \
    -c 'printf "%2$s:%1$s\n" one two'
  ```

- [§2.11 Signals and Error Handling](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#tag_19_11) and [§2.13 Shell Execution Environment](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#tag_19_13): `terminal` uses real PTYs for foreground signals, terminal handoff and restoration, background work, and substitution with terminal input. It also runs interactive startup, locale, history, editing, and extension regressions; their presence does not put UP or XSI conformance in scope.
