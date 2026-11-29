# Issue 8 shell limits and extensions

## Recursion

[Shell Command Language §2.9.5][functions] requires executing function bodies when called and restoring caller positionals. [`eval`][eval] and [dot][dot] execute in the current shell. None of these clauses specifies a fixed recursion count. `zledsh` replaced its shared 32-level cap with a check for available stack space, leaving headroom to report an error and unwind. Redirection descriptors remain 0–9. Host stack, memory, and descriptor limits still apply. The separate guards for alias expansion, arithmetic expressions, and `[[ … ]]` were outside this recursion slice.

The current-shell regression exercises each path at depths 31, 32, 33, and 64, checking status, state, and function positionals. Linux also exercises all three with a reduced stack limit and verifies an exhaustion diagnostic rather than a process crash.

## Run portable scripts without prompt shortcuts

For batch use, invoke `zledsh` with the existing script pathname, `-c`, or `-s`. To assess the shell in isolation, use a fresh working directory and home, clear inherited settings, and supply a known locale and the utility search path under test. For interactive input, also pass `-o plainprompt` and attach a terminal. This sends a line starting with `?` or an exact `history pause`, `history resume`, or `history status` line through normal shell parsing. Keep the test home free of zledsh startup files; set `ENV` only when testing its specified behavior. No script edits are needed. See [installed shell verification](installed-sh.md) for the host utility requirements and test setup.

This is not a POSIX mode or a conformance claim. `plainprompt` does not turn off the editor, change history recording, or remove the documented extensions. Keep `globstar` and `promptsubst` off (their defaults), and do not pass the agent or filter invocation flags in this environment.

## Extension audit

[XBD §2.1.1][conformance] permits extensions but requires a documented environment that does not alter required behavior or require edits to strictly conforming applications. This audit found two overlaps:

- **Brace expansion**: [§2.6][expansion] permits it in field-splitting contexts for the specified unquoted shape, before other expansions. `$${a,b}` was incorrectly split into two arguments because the parser had already consumed the second dollar sign. It now produces one argument consisting of the PID and literal `{a,b}`. `${$}{a,b}` and a quoted dollar before an unquoted brace group still expand as before.
- **Interactive shortcuts**: leading `?` intercepted a valid pathname pattern in command position, and the exact `history` shortcuts intercepted an otherwise valid function call. `-o plainprompt` isolates both; a real-PTY regression checks normal dispatch and restoring the shortcut.

Other reviewed extensions did not need isolation for these cases: `[[` and `]]` are explicitly permitted reserved words in [§2.4][reserved]; standalone `((`/`))` uses the operator spelling discussed in the [token-recognition rationale][rationale], not the standard `$((…))` expansion. `<<<`, indexed-array syntax, and extension-only utility options do not replace valid base forms in the cases audited. The additional builtin lookup names are documented under [Script with zledsh](../README.md#script-with-zledsh) and follow the implementation-defined intrinsic utility mechanism in [XCU §1.7][intrinsics]. User Portability and XSI claims remain separate.

[functions]: https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#tag_19_09_05
[eval]: https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#eval
[dot]: https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#dot
[conformance]: https://pubs.opengroup.org/onlinepubs/9799919799/basedefs/V1_chap02.html#tag_02_01_01
[expansion]: https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#tag_19_06
[reserved]: https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#tag_19_04
[rationale]: https://pubs.opengroup.org/onlinepubs/9799919799/xrat/V4_xcu_chap02.html
[intrinsics]: https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap01.html#tag_18_07
