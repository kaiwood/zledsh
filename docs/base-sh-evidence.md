# Issue 8 base `sh` release checklist

## Target configurations

The initial assessment is for the POSIX.1-2024 **base shell component**, not the host utility set, system interfaces, User Portability, or XSI. This is an assessment plan, not a release claim.

- **macOS 26.5.1 (25F80), arm64:** Install into a scratch prefix with `cargo install --locked`, then invoke that prefix's `bin/zledsh`. Use the system `/usr/bin:/bin` utility path and an unprivileged account. The tested filesystem rejects some native pathname fixtures; mark those cases separately rather than counting them as passes.
- **Debian 12.14, arm64, LinuxKit 7.0.14 container:** Use the same scratch install procedure with the Debian system utilities and a real `/dev/pts`. Run permission fixtures as a non-root user, and run native pathname fixtures on the container filesystem rather than a macOS bind mount. This utility image has known Issue 8 gaps, so it is a shell test host, not a qualified shell-and-utilities environment.

Both targets use a fresh home and working directory, `LC_ALL=C` or `POSIX` for the baseline, and installed UTF-8, ISO-8859-1, and Shift-JIS for the corresponding fixtures. Use a real PTY for terminal tests and `-o plainprompt` for portable prompt input. Test an isolated `sh` entry pointing to the installed binary as well as the distributed `zledsh` name; do not replace the system shell. Follow the [installed procedure](installed-sh.md) for artifact verification. Other architectures, OS versions, utility sets, and locale/filesystem combinations are unassessed.

## Release matrix

Use the [current Issue 8 text](https://pubs.opengroup.org/onlinepubs/9799919799/mindex.html), including published corrections, not another shell’s behavior, to settle each row. The [requirement ledger](base-sh-requirements.md) gives the earlier atomic checks stable IDs; this index points to evidence and identifies what each group requires. A link to a test target is not a pass for every clause. For release sign-off, split groups into individual requirements where evidence differs, and record clause, observed result, fixture, revision, target, and disposition: **verified**, **permitted choice**, **unspecified**, **optional**, **failed**, or **untested**. A platform skip is untested, not verified. Keep the release matrix open until every mandatory row has evidence.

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

### Invocation rows: disposition and evidence

These are the individual `sh` invocation rows rechecked against the [Issue 8 utility page](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/sh.html). The current online text incorporates the changes listed in its CHANGE HISTORY, including the exit-status clarification (Austin Group defect 1629). Historical checks in the local audit are evidence leads, not release passes.

- **Verified — OPTIONS `-c`/`-s` and OPERANDS:** `isolated_sh_entry_runs_portable_code_in_each_input_mode` exercised file, command string, and stdin with the installed shell on both arm64 targets. `invocation_modes_respect_operand_and_stdin_boundaries` covers default `$0`, supplied `$0` and positionals, `-`, and stdin not used as command input with `-c`.
- **Verified — OPTIONS interactivity:** `interactivity_depends_on_input_source_and_both_terminal_descriptors_unless_forced` covers independent stdin/stderr terminal attachment and forced mode. `startup_is_suppressed_for_independent_real_and_effective_id_mismatches` covers the Linux identity restriction; the corresponding native macOS mismatch was not exercised by this Linux-only fixture.
- **Verified — OPTIONS and named toggles:** `grouped_named_options_preserve_following_operands`, `monitor_and_notify_named_and_short_options_share_state`, and `invocation_plus_and_minus_options_update_flags_and_pipeline_status` exercise parsing and representative flag interactions. `-o` without an option operand is unspecified; the `-h` prefill feature is obsolescent, and `nolog` belongs to UP. The obsolescent SYNOPSIS lists `+i`, while the OPTIONS prose explicitly applies the leading-plus rule to flags derived from `set`. zledsh accepts `+i` for compatibility: it cancels an earlier explicit `-i` without suppressing automatic interactive classification. The interactivity fixture checks both option orderings and both terminal and pipe stdin.
- **Verified — OPERANDS command-file:** `command_file_lookup_prefers_cwd_and_requires_read_not_execute_permission` covers lookup in the working directory, relative slash spelling, and an actual unreadable file on an unprivileged account. Searching `PATH` after a missing slashless operand is permitted, not required; zledsh does not perform that search.
- **Verified — STDIN shared descriptor:** `parser_and_read_take_turns_consuming_the_same_pipe` and `external_program_can_read_the_next_line_of_a_pipe` cover read-ahead both with native `read` and an external process. `stdin_mode_clears_nonblocking_on_an_empty_fifo` and `terminal_stdin_stays_blocking_after_each_invocation_mode` check the shared open file description, including flag persistence. The interactive asynchronous stdin consumer is unspecified.
- **Verified — INPUT FILES and DESCRIPTION boundaries:** `reads_long_lines_from_regular_files_fifos_and_stream_sockets`, `posix_source_rejects_literal_nul_without_running_the_line`, `utf8_compatibility_source_rejects_invalid_utf8`, and `pathname_expansion_and_append_work_past_the_32_bit_offset_boundary`; locale and filesystem qualifications are recorded above. The file offset limit is supplied by the host's open file description.
- **Verified — streams, environment and signals:** `prompts_trace_and_diagnostics_are_separate_from_command_output`, `batch_shell_preserves_default_and_inherited_ignored_signal_actions`, `clean_invocation_uses_working_directory_default_search_path_and_default_prompts`, and `expanded_env_runs_in_the_current_shell_and_bad_startup_does_not_end_it`. The last fixture exercises an interactive startup feature, not UP as a whole.
- **Verified — EXIT STATUS and consequences of errors:** `missing_named_script_fails_without_reading_stdin_as_commands`, `executable_data_and_missing_interpreters_do_not_fall_back_to_scripts`, and `consequences_of_shell_errors_by_utility_class_and_mode`. Blank-only status after an interactive startup failure is covered by the follow-up below. For shell errors, the [§2.8.1 table](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#tag_19_08_01) distinguishes an invalid command stream from a failing command within a valid stream.

The release index is not yet a fully dispositioned matrix. Continue the same split for the remaining shell-language and utility groups above, then resolve any failed or untested mandatory rows rather than marking the entire group verified.

### Cross-clause recheck: pipeline and command descriptors

**Verified — [§2.9.2](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#tag_19_09_02):** `pipeline_stage_redirects_override_the_pipeline_descriptors` verifies that explicit redirects override both the pipe's input and output connections. It checks stdout, status, diagnostics, and the redirected file. It passed in the `posix_boundaries` suite on both arm64 targets.

### Confirmed mismatch fixed: blank script status

[`sh` INPUT FILES and EXIT STATUS](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/sh.html#tag_20_110_14) require status zero for a script containing only blank lines or comments. A `.zledshrc` ending in `false` followed by a blank-only `-ic` string previously returned 1. `blank_or_comment_only_scripts_do_not_inherit_startup_failure_status` now passes for `-ic` and `-i` with a named script on both arm64 targets. The same test checks that the first real command can still observe the startup status via `$?`. The same regression now covers `-is` with non-terminal stdin: startup failure no longer supplies the status of a blank or comment-only input file. Real terminal sessions keep their last status on EOF.

### Redirection rows: disposition and evidence

The locked `redirections` target passed all 30 tests on both arm64 targets. The following rows are separate so a failure in one operator does not hide behind the rest of §2.7.

- **Verified — §2.7.1 `<`:** `input_redirect_is_local_to_the_command_and_works_for_builtins_and_children` and `failed_input_redirect_skips_the_command_and_leaves_input_intact` cover successful reads and failure before utility execution.
- **Verified — §§2.7.2–2.7.3 `>`, `>|`, `>>`:** `append_preserves_existing_output_and_force_write_replaces_it`, `noclobber_rejects_existing_regular_files_but_allows_force_append_and_devices`, `noclobber_allows_only_one_writer_to_create_a_path`, and `noclobber_never_writes_a_regular_file_during_symlink_replacement` cover creation, truncation, append, override, and regular-file race cases.
- **Verified — §2.7.4 `<<` and `<<-`:** `here_document_joins_lines_before_testing_the_delimiter`, `continued_here_delimiters_keep_their_quoting_mode`, `here_document_quotes_and_tab_stripping_control_expansion`, and `here_document_bodies_are_read_in_order_but_only_expanded_if_executed` cover delimiter recognition, quoting, tab removal, and timing. `nested_substitution_reads_its_own_here_documents` covers nested input. Seekability of the resulting descriptor is unspecified.
- **Verified — §§2.7.5–2.7.6 `<&` and `>&`:** `descriptor_duplication_obeys_redirection_order_and_uses_the_pipeline`, `closed_duplication_sources_fail_without_running_the_utility`, and `closing_an_inherited_descriptor_is_local_to_one_command` distinguish copying, invalid sources, and closing across commands. Descriptors 0–9 meet the minimum; allocation with `IO_LOCATION` remains optional.
- **Verified — §2.7.7 `<>`:** `read_write_redirection_creates_files_without_truncating_existing_files` exercises create and reopen without truncation.
- **Verified — §2.9 descriptor context:** `commandless_redirects_create_output_without_changing_persistent_descriptors`, `compound_and_function_redirects_are_ordered_and_scoped`, `exec_redirections_persist_across_lists_and_nested_execution`, and the pipeline-order case above distinguish temporary versus persistent changes.
- **Platform-limited — native pathname operands:** `redirects_use_native_path_bytes` passed on Debian in the preceding locale recheck but returned early with `EILSEQ` on the tested macOS filesystem. This is not a macOS verification of that row. `<<<` is an extension; its tests are not base evidence.

### Native pathname dispositions

The [XBD filename rules](https://pubs.opengroup.org/onlinepubs/9799919799/basedefs/V1_chap04.html) distinguish portable filename spellings from host filesystem behavior. [XBD §2.1.1](https://pubs.opengroup.org/onlinepubs/9799919799/basedefs/V1_chap02.html#tag_02_01_01) permits additional nonconforming filesystems, but that does not establish a compliant filesystem on the tested target. Keep shell behavior on supported native pathnames separate from a host's ability to create them.

In recheck A (`f876778`), the following cases ran and passed on the Debian container filesystem; each returned early on the tested macOS filesystem because fixture creation returned `EILSEQ`:

- §2.9.1.4, `command`, and `hash`: `command_and_hash_round_trip_native_executable_names_and_paths`.
- `cd` and `pwd`: `directory_builtins_keep_native_path_bytes`.
- Dot utility: `dot_opens_native_paths_explicitly_and_on_path`.
- §§2.6.6 and 2.14.3 pathname expansion: `pathname_expansion_passes_exact_filename_bytes_in_each_execution_scope`.
- §2.7 redirection: `redirects_use_native_path_bytes`.

**Disposition:** Verified on Debian only; untested on macOS for those byte spellings, not a failing shell implementation and not a pass. An end-to-end macOS check still needs a filesystem that accepts the fixture names; otherwise any macOS claim must explicitly exclude that unassessed configuration and cannot imply filesystem or full POSIX conformance.
