# Issue 8 shell limits and extensions

## Input and host limits

Shell input has no fixed line-length cap. Pathname expansion matches names without reading file contents or imposing a file-size limit. Redirections use descriptors 0–9 and the host’s open-file offset limits: `off_t` is signed 64-bit on supported macOS and Linux systems, but the filesystem and process resource limits may set lower bounds.

Command substitution has no fixed capture size. Passing a captured value to an external command is still subject to the host’s argument-size limits. Deep shell input can exhaust the available stack, and nested workers can reach host process or descriptor limits.

## Recursion

[Shell Command Language §2.9.5][functions] requires executing function bodies when called and restoring caller positionals. [`eval`][eval] and [dot][dot] execute in the current shell. None of these clauses specifies a fixed recursion count. `zledsh` replaced its shared 32-level cap with a check for available stack space, leaving headroom to report an error and unwind. Redirection descriptors remain 0–9. Host stack, memory, and descriptor limits still apply. The first recursion change did not cover alias expansion or arithmetic expressions; those limits were handled in the follow-up below.

The current-shell regression exercises each path at depths 31, 32, 33, and 64, checking status, state, and function positionals. Linux also exercises all three with a reduced stack limit and verifies an exhaustion diagnostic rather than a process crash.

## Remaining limit follow-up

- [§2.3.1][aliases]: alias expansion walks replacement frames iteratively and still blocks repeated aliases in the same expansion. Acyclic chains of 63–65 and 256 definitions now work directly and inside command substitution; the old parser rejected 65. With a lowered stack limit on Linux, a replacement that introduces deeply nested compound syntax still fails with a stack diagnostic.
- [§2.6.4][arithmetic]: arithmetic expansion now checks stack availability instead of imposing a fixed depth of 64. The regressions exercise 63–65 and 512 parenthesis pairs, assignment and short-circuit effects, invalid operands, and clean exhaustion on a reduced Linux stack.
- [Dot][dot] and [return][return]: the old 8-bit source counter overflowed on the 256th call, panicking in a debug build or wrapping in a release build so `return` no longer recognized the source. The bookkeeping now uses `usize`. A regression exercises 255–257 sourced files with status propagation and checks that statements after `return` are not executed.
- [§2.6.1][tilde]: the old 1 MiB `getpwnam_r` buffer limit left a recognized login literal if its record needed more space. The buffer now grows on `ERANGE` until lookup succeeds or reallocation fails. On Debian, a disposable user database with a 1,100,051-byte record reproduced `~limitprobe` on the old build and resolved `/home/limitprobe` on the new build. The unit test covers retrying past the old ceiling without modifying the test host's user database.

The sweep also checked the parser/runtime stack guards and worker AST transfer against [§§2.6, 2.9, and 2.10][expansion]. Existing worker tests cross the former nesting limits; on the macOS debug build a subshell with 256 nested brace groups succeeded, and 512 reported stack exhaustion without a crash. Normal workers use stack checks during recursive AST transfer in place of the JSON library's fixed recursion limit. The smaller pipeline worker payload carries no recursive AST. Command substitution still has no fixed capture cap; the existing 17 MiB regression checks exact bytes.

The retained 32-level `[[ … ]]` guard (31 unary negations parsed, 32 were rejected) and the 4,096-alternative brace expansion guard (4,096 succeeded, 4,097 were rejected) cover extension paths, not limits on required arithmetic or compound syntax. Completion-result limits likewise apply to a non-standard completion callback. Descriptor range 0–9 is unchanged. The 256-byte executable-prefix check is the heuristic permitted by [§2.9.1.4][lookup], not an input-line limit; [existing execution tests](../tests/posix_boundaries/execution.rs) distinguish executable text from rejected binary input.

## Run portable scripts without prompt shortcuts

For batch use, invoke `zledsh` with the existing script pathname, `-c`, or `-s`. To assess the shell in isolation, use a fresh working directory and home, clear inherited settings, and supply a known locale and the utility search path under test. For interactive input, also pass `-o plainprompt` and attach a terminal. This sends a line starting with `?` or an exact `history pause`, `history resume`, or `history status` line through normal shell parsing. Keep the test home free of zledsh startup files; set `ENV` only when testing its specified behavior. No script edits are needed. See [installed shell verification](installed-sh.md) for the host utility requirements and test setup.

This is not a POSIX mode or a conformance claim. `plainprompt` does not turn off the editor, change history recording, or remove the documented extensions. Restore the prompt shortcuts with `set +o plainprompt`. For the base assessment, keep `globstar` and `promptsubst` off (their defaults), and do not pass the agent or filter invocation flags in this environment.

## Extension audit

[XBD §2.1.1][conformance] permits extensions but requires a documented environment that does not alter required behavior or require edits to strictly conforming applications. This audit found two overlaps:

- **Brace expansion**: [§2.6][expansion] permits it in field-splitting contexts for the specified unquoted shape, before other expansions. `$${a,b}` was incorrectly split into two arguments because the parser had already consumed the second dollar sign. It now produces one argument consisting of the PID and literal `{a,b}`. `${$}{a,b}` and a quoted dollar before an unquoted brace group still expand as before.
- **Interactive shortcuts**: leading `?` intercepted a valid pathname pattern in command position, and the exact `history` shortcuts intercepted an otherwise valid function call. `-o plainprompt` isolates both; a real-PTY regression checks normal dispatch and restoring the shortcut.

Other reviewed extensions did not need isolation for these cases: `[[` and `]]` are explicitly permitted reserved words in [§2.4][reserved]; standalone `((`/`))` uses the operator spelling discussed in the [token-recognition rationale][rationale], not the standard `$((…))` expansion. `<<<`, indexed-array syntax, and extension-only utility options do not replace valid base forms in the cases audited. The additional builtin lookup names are documented under [Find and run commands](scripting.md#find-and-run-commands) and follow the implementation-defined intrinsic utility mechanism in [XCU §1.7][intrinsics]. User Portability and XSI claims remain separate.

[functions]: https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#tag_19_09_05
[eval]: https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#eval
[dot]: https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#dot
[conformance]: https://pubs.opengroup.org/onlinepubs/9799919799/basedefs/V1_chap02.html#tag_02_01_01
[expansion]: https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#tag_19_06
[reserved]: https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#tag_19_04
[rationale]: https://pubs.opengroup.org/onlinepubs/9799919799/xrat/V4_xcu_chap02.html
[intrinsics]: https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap01.html#tag_18_07
[aliases]: https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#tag_19_03_01
[arithmetic]: https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#tag_19_06_04
[return]: https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#return
[tilde]: https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#tag_19_06_01
[lookup]: https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#tag_19_09_01_04
