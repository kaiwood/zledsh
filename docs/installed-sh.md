# Installed shell verification

This checks the **shell component**, not [POSIX.1-2024 conformance](https://pubs.opengroup.org/onlinepubs/9799919799/basedefs/V1_chap02.html). The current verification candidate is the unpublished `zledsh` 0.4.0 build at `425f06de9a5e80085da1233ad76daebd2bdd9d73`, not the `v0.4.0` tag. The earlier candidate remains in the [historical record](#historical-results). The project supports macOS and Linux; this run targets arm64 on macOS 26.5.1 and Debian 12.14 in a Linux container. Neither User Portability nor XSI is in scope as a profile; individual tests for those features are not profile evidence.

## Environment under test

Invoke the installed `bin/zledsh` by absolute path, with `-c`, a script path, or `-s` for stdin, as in the [`sh` utility specification](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/sh.html). For interactive tests, attach stdin and stderr to a real PTY. Use a fresh working directory and home without startup files or saved state. Clear the environment and set `HOME`, `PATH=/usr/bin:/bin`, and `LC_ALL=C` or `POSIX` for baseline byte-oriented cases. Set `TERM` as required by the terminal fixture. The UTF-8, ISO-8859-1, and Shift-JIS cases explicitly select an installed locale of the indicated encoding; some editor fixtures use the no-locale UTF-8 compatibility default. French diagnostic tests select French `LC_MESSAGES` separately.

There is no separate POSIX mode. Use portable shell syntax for the base assessment. Extensions including brace expansion, indexed arrays, `[[ ... ]]`, `(( ... ))`, `<<<`, `print`, `source`, and interactive startup-file handling are still available. Keep `globstar` and `promptsubst` off for the base assessment. The [shell limits and extensions guide](shell-limits-and-extensions.md) explains using `-o plainprompt` to isolate prompt shortcuts. PTY regression tests also deliberately exercise the default shortcuts with local fixtures. Some regression fixtures use extensions as test probes (for example, native `print` writes a large variable without an external `exec`). See [shell limits and extensions](shell-limits-and-extensions.md) and [source encoding](shell-bytes.md#choose-a-source-encoding) for scripting and interactive differences.

The host supplies standard utilities not implemented by the shell. In particular, `printf` resolves on `PATH`; the fixtures also use host utilities such as `cat`, `env`, `grep`, `sort`, `sleep`, `ps`, and `stty`. macOS uses the system utilities; the Debian container uses system utilities including GNU coreutils 9.1. The test harness also uses `gencat`, Linux util-linux `script`, and Git for the optional branch-completion fixture. The Debian `printf` is known not to support Issue 8 numbered conversions, so this `PATH` is not a fully conforming utility environment even if the shell dispatches correctly.

## Build and install the candidate

From a repository containing the candidate revision, archive that revision into a fresh directory and install without replacing the user's shell:

```sh
scratch=$(mktemp -d)
mkdir "$scratch/source"
git archive 425f06de9a5e80085da1233ad76daebd2bdd9d73 | tar -xf - -C "$scratch/source"
cargo install --locked --path "$scratch/source" --root "$scratch/install"
```

Run the following commands from the archived source directory, which contains the acceptance harness at the same revision. The full suite uses the Cargo-built binary; the acceptance run selects the installed artifact.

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

- [§2.11 Job Control](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#tag_19_11) and [§2.13 Shell Execution Environment](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#tag_19_13): `terminal` uses real PTYs for foreground signals, terminal handoff and restoration, background work, and substitution with terminal input. It also runs interactive startup, locale, history, editing, and extension regressions; their presence does not put UP or XSI conformance in scope.

## Shell choices and known boundaries

- The default command search path and `command -p` use `/usr/bin:/bin`. Intrinsic utilities are listed in the [command lookup guide](scripting.md#find-and-run-commands). Executable text that returns `ENOEXEC` is interpreted by a new zledsh process, not `/bin/sh`.
- The startup character locale fixes source tokenization. Explicit `C`/`POSIX` handles single bytes, except literal NUL; an unset or unavailable locale uses UTF-8 compatibility parsing. Non-UTF-8 terminals use canonical input. Character-based expansion can follow a later locale change. See [shell bytes](shell-bytes.md) for value, pathname, and collation choices.
- The default prompts are `$ ` and `> `. Interactive startup files are the zledsh files described in the README, then `ENV` if set; the shell skips them when real and effective IDs differ. `nolog` is a reportable compatibility option with no effect on history, recorded in the separate [User Portability inventory](posix-portability.md#user-portability).
- Redirections accept descriptors 0–9. Capture volume and nesting in functions, `eval`, and dot scripts are subject to available resources; see the [limits and extensions audit](shell-limits-and-extensions.md) for the remaining guards and the [byte-handling notes](shell-bytes.md) for the scope of the native-byte fixes.

## Recorded results

Source and harness: `425f06de9a5e80085da1233ad76daebd2bdd9d73`. Both installs used `cargo install --locked` from fresh archives of that revision. No release was tagged or published. Both hosts used Rust 1.95.0 (`59807616e`) and Cargo 1.95.0 (`f2d3ce0bd`); formatting and strict Clippy passed.

- **macOS 26.5.1 (25F80), arm64:** Apple Clang 15.0.0 with SDK 14.2. The full serial suite reported 554 passed and two ignored. The installed acceptance suite reported 224 passed and one ignored, including 90 real-PTY passes. Installed SHA-256: `c94299470850e587beaeb4f64a63b14152bfd9bf347268420ec9e5414b907e70`. Five fixtures returned early because the filesystem rejected their native names with `EILSEQ`: command/hash lookup, directory paths, dot lookup, pathname expansion, and redirection. The Linux-only real/effective ID mismatch and reduced-stack cases were not built here.
- **Debian 12.14, arm64 container (LinuxKit 7.0.14):** GCC 12.2.0, glibc 2.36. The full serial suite reported 559 passed and two ignored. The installed acceptance suite reported 228 passed and one ignored, including 90 real-PTY passes. Installed SHA-256: `389e5fad9f8d421a8925221e2a5df79c79dd4711d9597239f035822217a7eb44`. The native pathname, real/effective ID mismatch, and reduced-stack cases ran. Czech UTF-8 was generated before the run so the locale-sensitive IFS fixture could run.

`locale charmap` confirmed the UTF-8, ISO-8859-1, and Shift-JIS fixtures on both hosts. The macOS tests ran unprivileged. The Debian full and installed runs used root, so the permission-denial fixtures were rerun as `nobody`. On both hosts, separate unprivileged probes against the installed binary verified unreadable named input, unreadable dot input in batch and interactive modes, and pathname expansion past unreadable or unsearchable branches. Counts above are harness counts, not counts of clauses or cases that ran after every precondition. The ignored agent timeout and Git branch-completion tests were not run. No x86-64 build or other OS revision was assessed.

### Host utility probes

The installed shell and the host utility were tested separately under `LC_ALL=C`: directly invoking `/usr/bin/printf`, resolving `printf` on `PATH=/usr/bin:/bin`, and using `command -p printf` with `PATH=/nonexistent`. All three routes returned status 0, `42` plus newline, and empty stderr for `%d` on both hosts. For Issue 8 [numbered conversions](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/printf.html), all three returned status 0, `two:one` plus newline, and empty stderr on macOS. Debian's GNU coreutils 9.1 returned status 1, empty stdout, and an `invalid conversion specification` diagnostic on all three routes.

On both hosts, `command -p -v printf` resolved `/usr/bin/printf` and the caller's `PATH` stayed `/nonexistent`. For example:

```sh
env -i HOME="$scratch" PATH=/nonexistent LC_ALL=C "$scratch/install/bin/zledsh" -c '
    command -p -v printf
    command -p printf "caller PATH=%s\n" "$PATH"
    command -p printf "%2$s:%1$s\n" one two
'
```

The [default search requirement for `command -p`](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/command.html) is broader than finding `printf`. A spot check found `awk`, `cat`, `getconf`, `grep`, `sed`, `sh`, `sort`, and `stty` on both configured default paths. It also found [`bc`](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/bc.html) and [`pax`](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/pax.html) on macOS but not in the Debian image. That image and default path do not meet the Issue 8 utility environment requirements; no replacement utilities were installed. Correct delegation of the numbered conversion failure does not satisfy the host `printf` contract. The macOS spot check was not a complete utility inventory or behavior audit.

### Experimental Debian utility overlay

The Section 3 experiment keeps the shell's ordinary and default utility search path `/usr/bin:/bin`. It uses the Debian 12.14 arm64 test image (`zledsh-package2-locales`, local image ID `sha256:db3b400736fc22e29ec82ae1253a8504cad9ab44a34420cc05cbc9c2dff9e370`) with three explicit host changes:

- Debian `bc=1.07.1-3` and `pax=1:20201030-1`, installed before changing the `sh` entry.
- [`uu_printf` 0.12.0](https://crates.io/crates/uu_printf), built with Rust 1.95.0 and `cargo install --locked --version 0.12.0 uu_printf --root /candidate`, installed as `/usr/bin/printf` for this experiment only. The tested artifact SHA-256 was `d995ac027205feccb15801d82fb049b48a71655935367bc30eed6d6cd1c1c5e6`. An attempt to build GNU coreutils 9.12's `printf` on the same base failed on build prerequisites (`stdckdint.h`, `wint_t`); it is not a tested provider.
- `/usr/bin/sh` points to `/opt/zledsh`, a locked debug build at `839dd7b` (SHA-256 `5863fab3cfc32c1df441037e90faf11470f27b31e6776060533e5c7456403518`).

Use only a **disposable container** for the overlay. Do not replace `printf` or `sh` on a development workstation or a host that needs its existing shell for package maintenance. With the built `zledsh`, `printf`, and the tracked probe mounted read-only in `/fixture`, the experiment ran:

```sh
# In the disposable Debian container, after building the two binaries.
apt-get update
apt-get install -y --no-install-recommends bc=1.07.1-3 pax=1:20201030-1
install -m 755 /fixture/zledsh /opt/zledsh
install -m 755 /fixture/printf /usr/bin/printf
ln -sfn /opt/zledsh /usr/bin/sh
/bin/dash /fixture/probe-host-utilities.sh /opt/zledsh
```

[The probe](../scripts/probe-host-utilities.sh) compares direct and `command -p` status and streams, allowing only the absolute executable prefix to differ in diagnostics. Dispatched calls use a nonexistent caller `PATH`. The unchanged image exited 1: `sh` was the host shell, numbered `printf` failed, and `bc`/`pax` were missing. In a fresh disposable overlay the probe exited 0: the default `sh` identified the candidate, numbered `printf` and a diagnostic case passed, decimal `bc` and ustar `pax` passed, and `wc` counted beyond 4 GiB. These are smoke tests, not the full mandatory inventory or a host qualification. The base image build, complete provider inventory and utility-by-utility behavior still need to be pinned and verified before using this overlay for deployment.

### Pinned Debian utility candidate

The [candidate Dockerfile](../scripts/host-utilities.Dockerfile) replaces the manual overlay for new experiments. It pins the Rust 1.95 Bookworm image by digest, the signed Debian archive to `20260501T000000Z`, the versions of `bc`, `pax`, `ed`, and `sharutils`, and `uu_printf` 0.12.0 with its Cargo lockfile. Build from a Git archive so local artifacts and uncommitted files cannot change the build context. The pinning makes the inputs repeatable; byte-identical images across builders have not been established.

```sh
revision=$(git rev-parse HEAD)
git archive "$revision" | docker build --platform linux/arm64 \
  -f scripts/host-utilities.Dockerfile -t zled-issue8-probe -
docker run --rm --platform linux/arm64 zled-issue8-probe
```

The default entry runs the independent `/bin/dash` smoke harness. At `2c19cfa` a fresh build context and container passed all eight smoke checks, including the `ed` output and saved file and a binary `uuencode`/`uudecode` round trip. The selected `zledsh` SHA-256 was `8ea46dfc3e7c9fd338172fc06e7f7f2a8ea83d538fed429f650867e71695daca`; the `printf` SHA-256 was `d995ac027205feccb15801d82fb049b48a71655935367bc30eed6d6cd1c1c5e6`. The local image ID was `sha256:b8072051d5dea2121d702320158755d2b59dcc8c1badcad5e30fe14547ca5e7d`. The documented `git archive` build was also rerun and passed all eight checks in a fresh container. This candidate is for audit only; it is not a distribution image or a fully assessed host.

Run the lookup inventory separately, from the same revision as the image:

```sh
docker run --rm --platform linux/arm64 --entrypoint /bin/dash \
  -v "$PWD/scripts:/audit:ro" zled-issue8-probe \
  /audit/inventory-host-utilities.sh /opt/zledsh >utility-lookup.tsv
```

The list is extracted from the [Issue 8 XCU contents](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/contents.html#tag_20); it includes optional Chapter 3 entries. Chapter 2 special built-ins are handled by the shell ledger. With a nonexistent caller `PATH`, the expanded candidate resolved 98 entries to executable paths and 19 to shell names; 38 were unresolved. The lookup does not invoke or qualify those providers. The [individual utility pages](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap03.html) still control scope and behavior: for example `at`, `batch`, `crontab`, `gettext`, `lp`, `mailx`, `msgfmt`, `ngettext`, `time`, and `write` have base synopsis forms and remain unresolved on this image. Do not count a matching optional name as a base pass or assume that all 38 missing names are required.

### Claim review

Keep the README disclaimer. The results establish that the pinned **shell component** passed the selected checks on these hosts. The Debian **shell and utility environment** has concrete gaps, and the macOS environment was only sampled. **Full POSIX conformance** additionally covers system interfaces and requires the documentation and coverage in [XBD §2.1](https://pubs.opengroup.org/onlinepubs/9799919799/basedefs/V1_chap02.html#tag_02_01). For context, the host `getconf _POSIX_VERSION` reported `200112` on macOS and `200809` on Debian, not Issue 8's `202405`. Neither User Portability nor XSI was assessed as a profile.

## Historical results

Candidate `0dbfd4f069777e53a5de5e65d30765b5e1acfdfb`; verification harness `b0c3663`. Both builds used Rust 1.95.0 (`59807616e`) and Cargo 1.95.0 (`f2d3ce0bd`). Formatting and strict Clippy passed on both hosts. All counts below are harness counts; cases that returned early are noted separately.

- **macOS 26.5.1 (25F80), arm64:** Apple Clang 15.0.0 with SDK 14.2. The locked serial suite reported 545 passed and two ignored. The installed binary reported 215 passed and one ignored across the four acceptance targets, including 89 real-PTY tests. Installed SHA-256: `b99cc23a2aa88c6453e7b60096b464ccd3c31919efe87b98639b6a5de34bd1eb`. The filesystem rejected four native pathname fixtures with `EILSEQ`: directory paths, dot lookup, pathname expansion, and redirection. These cases did not run on macOS. The Linux identity-mismatch and lowered-stack cases were not built on macOS.
- **Debian 12.14, arm64 container (LinuxKit 7.0.14):** GCC 12.2.0, glibc 2.36. The locked serial suite reported 549 passed and two ignored. The installed binary reported 218 passed and one ignored, including 89 real-PTY tests. Installed SHA-256: `7d169afdf1991182587b4497cb0040b8778b5692807e6b77ece557e52688bd9f`. The native pathname and real/effective ID mismatch cases ran. The main run was root, so permission-denial branches required separate runs as `nobody`: pathname expansion and unreadable dot passed against the Cargo binary; unreadable command-file lookup passed against the installed binary. The Czech UTF-8 IFS fixture initially skipped; it passed against the Cargo binary after generating `cs_CZ.UTF-8`.

`locale charmap` confirmed UTF-8, ISO-8859-1, and Shift-JIS on both hosts. Neither full suite ran the ignored agent timeout test, and neither suite ran the ignored Git branch-completion test. No x86-64 binary or additional OS revision was tested. No failures remained in the selected suites.

The extra installed host-utility probe returned `42\n` with status 0 and empty stderr on both hosts. Numbered conversion returned `two:one\n` with status 0 and empty stderr on macOS. Debian returned status 1, empty stdout, and `printf: %2$: invalid conversion specification`; the host utility gap remains. The historical run did not establish complete shell-component conformance or [full POSIX conformance](https://pubs.opengroup.org/onlinepubs/9799919799/basedefs/V1_chap02.html).
