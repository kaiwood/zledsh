# Issue 8 base `sh` release checklist

## Target configurations

The initial assessment is for the POSIX.1-2024 **base shell component**, not the host utility set, system interfaces, User Portability, or XSI. This is an assessment plan, not a release claim.

- **macOS 26.5.1 (25F80), arm64:** Install into a scratch prefix with `cargo install --locked`, then invoke that prefix's `bin/zledsh`. Use the system `/usr/bin:/bin` utility path and an unprivileged account. The tested filesystem rejects some native pathname fixtures; mark those cases separately rather than counting them as passes.
- **Debian 12.14, arm64, LinuxKit 7.0.14 container:** Use the same scratch install procedure with the Debian system utilities and a real `/dev/pts`. Run permission fixtures as a non-root user, and run native pathname fixtures on the container filesystem rather than a macOS bind mount. This utility image has known Issue 8 gaps, so it is a shell test host, not a qualified shell-and-utilities environment.

Both targets use a fresh home and working directory, `LC_ALL=C` or `POSIX` for the baseline, and installed UTF-8, ISO-8859-1, and Shift-JIS for the corresponding fixtures. Use a real PTY for terminal tests and `-o plainprompt` for portable prompt input. Test an isolated `sh` entry pointing to the installed binary as well as the distributed `zledsh` name; do not replace the system shell. Follow the [installed procedure](installed-sh.md) for artifact verification. Other architectures, OS versions, utility sets, and locale/filesystem combinations are unassessed.

## Release matrix

Use the [current Issue 8 text](https://pubs.opengroup.org/onlinepubs/9799919799/mindex.html), including published corrections, not another shell’s behavior, to settle each row. This index points to existing evidence and identifies what each group requires; a link to a test target is not a pass for every clause. For release sign-off, split groups into individual requirements where evidence differs, and record clause, observed result, fixture, revision, target, and disposition: **verified**, **permitted choice**, **unspecified**, **optional**, **failed**, or **untested**. A platform skip is untested, not verified. Keep the release matrix open until every mandatory row has evidence.

### Shell language

The clause numbers below refer to the [Shell Command Language](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html).

- **§2.1 Interpretation:** source entry paths, complete command boundaries, expansion and execution order. Start with `sh_invocation`, `stdin_mode`, and `posix_boundaries`.
- **§2.2 Quoting:** escape, single, double and dollar-single quotes; logical continuation and nested quote rules. Start with `word_expansion` and `redirections`.
- **§§2.3–2.4 Tokens, aliases, reserved words:** operators, token boundaries and alias eligibility, recursion and activation; keyword positions and quoting. Start with `posix_grammar`, `shell_language`, and `posix_boundaries`.
- **§2.5 Parameters:** positional and special parameters, variable initialization and shell variables. Start with `word_expansion`, `sh_invocation`, and `portability_audit`; separate UP prompt/history rows.
- **§2.6 Expansions:** order and field counts, tilde, parameter, command and arithmetic expansion, splitting, pathname generation and quote removal. Start with `word_expansion`, `pathname_expansion`, `portability_audit` and the [limits audit](shell-limits-and-extensions.md). Track optional braces separately.
- **§2.7 Redirection:** all mandatory operators, operand expansion, left-to-right effects, noclobber, here-document order and expansion timing, descriptor duplication and closure. Start with `redirections`, `pipelines`, and `posix_boundaries`. Descriptors 0–9 meet the minimum; `IO_LOCATION` is optional.
- **§2.8 Status and errors:** error category, diagnostic, fatality, and status; verify interactive, noninteractive and subshell distinctions. Start with `special_builtins`, `sh_invocation` and `posix_boundaries`.
- **§2.9 Commands:** simple-command order, lookup, declaration and assignment context, functions, pipeline status, lists, asynchronous execution, compound forms and function redirections. Start with `posix_boundaries`, `posix_grammar`, `shell_language`, and `pipelines`.
- **§2.10 Grammar:** lexer classifications and required productions, including error handling and complete-command boundaries. Start with `posix_grammar`; do not count acceptance of an extension as required grammar coverage.
- **§§2.11–2.12 Job control and signals:** standard job and signal transitions, disposition inheritance, foreground wait and trap timing, stopped jobs and terminal recovery where applicable. Start with `terminal`, `posix_boundaries`, `sh_invocation` and [signal notes](shell-signals.md); tag profile-specific rows separately.
- **§2.13 Environments:** current and subshell environments, inherited descriptors, parameters, traps, and job identifiers. Start with `posix_boundaries`, `portability_audit`, and `pipelines`.
- **§2.14 Patterns:** matching rules, brackets, quoting, locale-dependent characters and collation, slash/dot exceptions for filenames. Start with `pathname_expansion` and `portability_audit`; record host matcher dependencies.
- **§2.15 Special builtins:** apply each utility description and the common special-builtin rules to `break`, `:`, `continue`, `.`, `eval`, `exec`, `exit`, `export`, `readonly`, `return`, `set`, `shift`, `times`, `trap`, and `unset`. Start with `special_builtins`, `posix_boundaries`, and [special builtin notes](special-builtins.md).

### Invocation, utilities, and cross-references

- **[`sh`](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/sh.html):** options, operands, stdin/input files, environment, asynchronous events, stdout/stderr, status and consequences of errors. Start with `sh_invocation`, `stdin_mode`, and `terminal`.
- **[XCU §1.7 intrinsic lookup](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap01.html#tag_18_07):** `alias`, `bg`, `cd`, `command`, `fc`, `fg`, `getopts`, `hash`, `jobs`, `kill`, `read`, `type`, `ulimit`, `umask`, `unalias`, and `wait`. Audit lookup and applicable utility pages, separating `bg`/`fc`/`fg`/`jobs` profile requirements and XSI `type` from the base gate. Start with `posix_boundaries`, [utility syntax](utility-syntax.md), and the [optional profile inventory](posix-portability.md). Ordinary external utilities and default-path completeness are a separate host gate.
- **XBD:** [definitions](https://pubs.opengroup.org/onlinepubs/9799919799/basedefs/V1_chap03.html), [file format notation](https://pubs.opengroup.org/onlinepubs/9799919799/basedefs/V1_chap05.html), [character set](https://pubs.opengroup.org/onlinepubs/9799919799/basedefs/V1_chap06.html), [locale](https://pubs.opengroup.org/onlinepubs/9799919799/basedefs/V1_chap07.html), [environment](https://pubs.opengroup.org/onlinepubs/9799919799/basedefs/V1_chap08.html), [utility conventions](https://pubs.opengroup.org/onlinepubs/9799919799/basedefs/V1_chap12.html), and [limits](https://pubs.opengroup.org/onlinepubs/9799919799/basedefs/limits.h.html). Map applicable clauses to `portability_audit`, `sh_invocation`, `posix_boundaries`, and [byte handling](shell-bytes.md).
- **XSH shell-facing integration:** [exec](https://pubs.opengroup.org/onlinepubs/9799919799/functions/exec.html), [open](https://pubs.opengroup.org/onlinepubs/9799919799/functions/open.html), [dup](https://pubs.opengroup.org/onlinepubs/9799919799/functions/dup.html), [sigaction](https://pubs.opengroup.org/onlinepubs/9799919799/functions/sigaction.html), [wait](https://pubs.opengroup.org/onlinepubs/9799919799/functions/wait.html), [setpgid](https://pubs.opengroup.org/onlinepubs/9799919799/functions/setpgid.html), and [tcsetpgrp](https://pubs.opengroup.org/onlinepubs/9799919799/functions/tcsetpgrp.html). Verify the shell-facing results with `posix_boundaries`, `redirections`, and `terminal`; no system-interface conformance claim follows.

### Cross-clause acceptance follow-up

The macOS arm64 `posix_boundaries` suite passed 87 tests in this pass. New acceptance cases isolate three interactions: §2.3.1 alias eligibility across logical continuations and quoted/expanded words; §§2.7/2.9.1.3 commandless descriptor changes versus persistent `exec` descriptors; and §§2.8.2/2.13 command-substitution status versus caller positionals. These supplement the existing clause inventory and do not close unassessed rows.

### Confirmed mismatch fixed: logical `cd` at `PATH_MAX`

[Issue 8 `cd`, DESCRIPTION step 9](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/cd.html) requires converting an overlong absolute `curpath` to a relative pathname when the original directory operand fits and the old `PWD` is the prefix. Debian arm64 reproduced status 1 with `ENAMETOOLONG` for `cd -L "$child"` from a parent just below `PATH_MAX`. The shell now passes the short relative path to `chdir` and preserves the full logical path in `PWD`. `cd_uses_a_short_relative_operand_at_the_path_max_boundary` checks status, streams, the complete `PWD`, and file creation in the new directory. The regression and all 91 boundary tests passed on Debian; the three focused existing `cd` boundary tests passed on macOS. The long-path fixture is currently Linux-only.

### Locale and filesystem recheck

At `63f3816`, `locale charmap` verified C/POSIX, UTF-8 (including Czech), ISO-8859-1, and Shift-JIS on both arm64 targets. The locked serial `portability_audit`, `sh_invocation`, `pathname_expansion`, and `special_builtins` suites reported 78 passes on macOS and 80 on Debian. Debian ran all five native pathname cases; macOS returned early with `EILSEQ` on command/hash, directory paths, dot, globbing, and redirection. These are not macOS passes for the native-path behaviors. The macOS run used a non-root user. Debian reran the named-script lookup, pathname traversal, and dot permission cases as `nobody`; all three passed. The installed artifact for the next release remains a separate verification step.

### Installed entry point and extension isolation

Scratch installs on both arm64 targets passed `isolated_sh_entry_runs_portable_code_in_each_input_mode` with the test harness pointed at the installed binary. The fixture creates a temporary `sh` symlink without changing the system shell. It checks `-c`, a named file, and `-s` with a clean environment, POSIX locale, portable function and substitution syntax, and exact `$0` and argument values. The installed binaries also passed `plainprompt_can_be_enabled_before_interactive_input` and the real-PTY `plainprompt_leaves_question_globs_and_history_function_to_shell`. These checks verify the tested entry and prompt behaviors, not installation over the host shell or a complete extension audit.
