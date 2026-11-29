# Installed shell verification

This checks the **shell component**, not [POSIX.1-2024 conformance](https://pubs.opengroup.org/onlinepubs/9799919799/basedefs/V1_chap02.html). The candidate is the unpublished `zledsh` 0.4.0 build at `0dbfd4f069777e53a5de5e65d30765b5e1acfdfb`, not the `v0.4.0` tag. The project supports macOS and Linux; this run targets arm64 on macOS 26.5.1 and Debian 12.14 in a Linux container. Neither User Portability nor XSI is in scope as a profile; individual tests for those features are not profile evidence.

## Environment under test

Invoke the installed `bin/zledsh` by absolute path, with `-c`, a script path, or `-s` for stdin, as in the [`sh` utility specification](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/sh.html). For interactive tests, attach stdin and stderr to a real PTY. Use a fresh working directory and home without startup files or saved state. Clear the environment and set `HOME`, `PATH=/usr/bin:/bin`, and `LC_ALL=C` or `POSIX` for baseline byte-oriented cases. Set `TERM` as required by the terminal fixture. The UTF-8, ISO-8859-1, and Shift-JIS cases explicitly select an installed locale of the indicated encoding; some editor fixtures use the no-locale UTF-8 compatibility default. French diagnostic tests select French `LC_MESSAGES` separately.

There is no separate POSIX mode. Use portable shell syntax for the base assessment. Extensions including brace expansion, indexed arrays, `[[ ... ]]`, `(( ... ))`, `<<<`, `print`, `source`, and interactive startup-file handling are still available. The historical run left `globstar` and `promptsubst` off and did not submit agent requests. For a current assessment, use the [shell limits and extensions guide](shell-limits-and-extensions.md) to isolate prompt shortcuts. Some regression fixtures use extensions as test probes (for example, native `print` writes a large variable without an external `exec`). See the [README](../README.md#current-limits) for the scripting and interactive differences.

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

## Shell choices and known boundaries

- The default command search path and `command -p` use `/usr/bin:/bin`. Intrinsic utilities are listed in the [README](../README.md#script-with-zledsh). Executable text that returns `ENOEXEC` is interpreted by a new zledsh process, not `/bin/sh`.
- The startup character locale fixes source tokenization. Explicit `C`/`POSIX` handles single bytes, except literal NUL; an unset or unavailable locale uses UTF-8 compatibility parsing. Non-UTF-8 terminals use canonical input. Character-based expansion can follow a later locale change. See [shell bytes](shell-bytes.md) for value, pathname, and collation choices.
- The default prompts are `$ ` and `> `. Interactive startup files are the zledsh files described in the README, then `ENV` if set; the shell skips them when real and effective IDs differ. `nolog` is a reportable compatibility option with no effect on history, recorded in the separate [User Portability inventory](posix-portability.md#user-portability).
- Redirections accept descriptors 0–9. Capture volume and ordinary nesting are subject to available resources; recursive function calls, nested `eval`/source, and some extensions still have separate guards. The [open builtin byte-handling items](shell-bytes.md#open-builtin-byte-handling-work) are unresolved, not waived by this run.

## Recorded results

Candidate `0dbfd4f069777e53a5de5e65d30765b5e1acfdfb`; verification harness `b0c3663`. Both builds used Rust 1.95.0 (`59807616e`) and Cargo 1.95.0 (`f2d3ce0bd`). Formatting and strict Clippy passed on both hosts. All counts below are harness counts; cases that returned early are noted separately.

- **macOS 26.5.1 (25F80), arm64:** Apple Clang 15.0.0 with SDK 14.2. The locked serial suite reported 545 passed and two ignored. The installed binary reported 215 passed and one ignored across the four acceptance targets, including 89 real-PTY tests. Installed SHA-256: `b99cc23a2aa88c6453e7b60096b464ccd3c31919efe87b98639b6a5de34bd1eb`. The filesystem rejected four native pathname fixtures with `EILSEQ`: directory paths, dot lookup, pathname expansion, and redirection. These cases did not run on macOS. The Linux identity-mismatch and lowered-stack cases were not built on macOS.
- **Debian 12.14, arm64 container (LinuxKit 7.0.14):** GCC 12.2.0, glibc 2.36. The locked serial suite reported 549 passed and two ignored. The installed binary reported 218 passed and one ignored, including 89 real-PTY tests. Installed SHA-256: `7d169afdf1991182587b4497cb0040b8778b5692807e6b77ece557e52688bd9f`. The native pathname and real/effective ID mismatch cases ran. The main run was root, so permission-denial branches required separate runs as `nobody`: pathname expansion and unreadable dot passed against the Cargo binary; unreadable command-file lookup passed against the installed binary. The Czech UTF-8 IFS fixture initially skipped; it passed against the Cargo binary after generating `cs_CZ.UTF-8`.

`locale charmap` confirmed UTF-8, ISO-8859-1, and Shift-JIS on both hosts. Neither full suite ran the ignored agent timeout test, and neither suite ran the ignored Git branch-completion test. No x86-64 binary or additional OS revision was tested. No failures remained in the selected suites.

The extra installed host-utility probe returned `42\n` with status 0 and empty stderr on both hosts. Numbered conversion returned `two:one\n` with status 0 and empty stderr on macOS. Debian returned status 1, empty stdout, and `printf: %2$: invalid conversion specification`; the host utility gap remains. Together with the open shell findings above, this evidence does not establish even a complete shell-component conformance claim, much less [full POSIX conformance](https://pubs.opengroup.org/onlinepubs/9799919799/basedefs/V1_chap02.html).
