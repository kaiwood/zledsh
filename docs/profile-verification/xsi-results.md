# XSI: Section 5 disposition

All [54 frozen entries](xsi-inventory.md) were processed after the UP pass. This closes the checklist pass, not the XSI exit gate. Shell target `22f7b4a`, macOS 26.5.1 arm64 and Debian 12.14 arm64 with Rust 1.95.0. Debian provider probes used the unchanged pinned utility image also used for UP; full shell gates used the existing locale-enabled Section 4 regression image, not a replacement utility deployment.

## Shell

- **XSI-001–003:** `type_describes_names_and_reports_misses_without_skipping_later_operands` rechecked lookup categories, non-execution, streams, and continuation on misses on both hosts.
- **XSI-004–005:** `trap_numeric_conditions_follow_xsi_mapping_and_invalid_conditions_warn` retained numeric mapping and nonfatal warning evidence on both hosts.
- **XSI-006–007:** Retained `d664a0a`, `2d44fe1`, `97195d8` for shorthand spelling, numeric mappings, `--`, and native signal names/status translation. The locked suites reran those checks.
- **XSI-008–009:** `xsi_ulimit_cpu_time_uses_seconds_and_respects_soft_and_hard_selection` rechecked query units, soft/hard selection and kernel inheritance on both hosts.
- **XSI-010:** [Native catalog evidence](../message-catalogs.md) (`589e5dc`) retained: shell, command language, and applicable individual native diagnostics. Real `gencat` fixtures reran (credential mismatch isolation on Debian); external catalogs are a separate row below.
- **XSI-011:** `type` now uses native argv and no longer aborts on an invalid UTF-8 operand before reporting later ones. The mixed native miss test exercised both hosts. Debian also passed the exact-byte executable lookup without execution; APFS refused creation of the native-byte name (`EILSEQ`), so macOS did not exercise that success case.
- **XSI-012:** `echo` is delegated. External `/usr/bin/echo` on both hosts failed the literal `-n` plus tab/`\c` witness. No shell replacement was added.

## Providers

Each row below reports only the behavior observed; untested combinations and mandatory cases remain unqualified. Run `scripts/section5/xsi-host.sh` on macOS with `/bin/sh`, or via `/bin/dash -s -- --disposable-ipc` in a fresh `--network none` container from the pinned utility image. Run `xsi-terminal.py` via Python 3 on each host. Do not use the disposable IPC option on a shared host. UP's separate provider script and evidence are linked from [UP results](up-results.md).

- **XSI-013 at:** Debian Section 3 authorized fixture ran under `atd`; presence on macOS. XSI allow/deny precedence, file constraints and privilege-only fallback not exercised as a matrix.
- **XSI-014 batch:** Same Debian scheduler witness for `batch`; no XSI allow/deny matrix on either target.
- **XSI-015 c17:** Neither pinned search path has a `c17` utility; a C compiler with a C17 switch is not the required utility or its TMPDIR semantics.
- **XSI-016 cal:** January 2024 displayed on macOS; name missing in Debian.
- **XSI-017 chmod:** `+t` set the directory sticky bit on both hosts.
- **XSI-018 compress:** macOS produced `.Z` output restorable by both consumers. Debian lacks `compress`.
- **XSI-019 crontab:** Debian has the base service and UP editor evidence. Neither host ran the XSI cron.allow/deny policy matrix; configuration is not changed on the Mac.
- **XSI-020 date:** Both have `date`; setting the system clock is unverified and was not attempted on either host.
- **XSI-021 dd:** Both converted ASCII `A` to exact EBCDIC byte `0xc1`. The full translation tables and `ibm` combinations were not tested.
- **XSI-022 df:** Debian interpreted `-t` as a filesystem-type selector, failed the `df -t .` call; macOS listed inode fields but no XSI allocated-space totals were established.
- **XSI-023 ex:** Missing on Debian. macOS edited the UP fixture; XSI `beautify` processing was not established.
- **XSI-024 fuser:** Missing on Debian. macOS accepted `-c .` and showed processes using that directory; remaining cases unqualified.
- **XSI-025 ipcrm:** Debian removed a queue allocated for the probe in a disposable IPC namespace. macOS lookup only; no shared IPC object modified.
- **XSI-026 ipcs:** `-q` accepted on both hosts. Field/ownership and other object-class combinations are not qualified.
- **XSI-027 link:** Both created a hard link to the same inode in a private work directory.
- **XSI-028 localedef:** Debian's private locale creation passed in Section 3 and the shell regression containers have working native test locales. Both report a pre-Issue-8 option indicator; macOS creation was not qualified here.
- **XSI-029 ls:** Both accepted `-go` on a regular file. Other long-output interactions and sticky-bit notation not qualified.
- **XSI-030 mailx:** Reused ordinary receive and send samples; XSI `ed` default, `debug` suppression and recipient handling were not established.
- **XSI-031 nl:** Both produced a numbered line for a text file. Extended page/control and option cases not qualified.
- **XSI-032 od:** Both accepted `-b file +0` and displayed octal `101` for `A`; other legacy radix/offset forms unqualified.
- **XSI-033 pr:** Both accepted the `-f` sample. Page boundaries and terminal prompting were not fully qualified.
- **XSI-034 ps:** Both accepted `-ef`; output not retained. XSI field semantics and all selection combinations unqualified.
- **XSI-035 stty:** In fresh PTYs, verified both transitions of ONLCR against `tcgetattr` on each host. Delay flags, raw-mode bundle and other XSI operands not exhaustively qualified.
- **XSI-036 tabs:** Both accepted `-a` and emitted xterm tab clear/set operations on a fresh slave PTY. Margin and other prespecified layouts unqualified.
- **XSI-037 tr:** Ordinary `[:lower:]`/`[:upper:]` case sample passed on both hosts; a custom XSI `charclass` locale witness is missing.
- **XSI-038 uncompress:** macOS restored the exact `.Z` payload; Debian provider present, no pinned encoder to run the same round-trip.
- **XSI-039 unlink:** Both removed the private hard link.
- **XSI-040 who:** `-a` returned success on both hosts, but the fresh Debian utility probe had no login data. Existing Section 3 base login evidence does not qualify the extended XSI options.
- **XSI-041 xargs:** Both `-I` witnesses preserved `alpha beta` as one replacement operand; other `-I` and `-L` boundary cases unqualified.
- **XSI-042 zcat:** macOS restored the exact `.Z` payload. Debian provider present, no pinned `.Z` encoder in the image for that witness.
- **XSI-043 external NLSPATH:** `gencat` presence and native shell catalog files do not establish all host providers' message behavior. GNU/gettext and host-provider catalogs remain unqualified per provider.
- **XSI-044 development:** The XSI Development Utilities group is optional and not proposed. Both paths contain `ar`, `nm`, `make`, `patch`, and `strip`; their XSI-marked behavior cannot be inferred from that or from declining the optional group. SCCS integration and archive/symbol options remain unqualified.

## Host prerequisites and sign-off

- **XSI-045:** `_XOPEN_UNIX=1` on both; `_XOPEN_VERSION=600` on macOS and `700` on Debian, not the required `800`. `_POSIX_VERSION=200112` and `200809` respectively, not `202405`. Existing base gate remains unchanged.
- **XSI-046:** UP requirement not established; see UP gate.
- **XSI-047:** Terminal Characteristics capability not qualified for either deployment. PTY samples and pre-Issue-8 indicators do not meet the whole requirement.
- **XSI-048:** Debian has locale creation evidence and `_POSIX_VERSION`-era characteristic `POSIX2_LOCALEDEF=200809`; macOS reports `200112`. Neither result certifies Issue 8 locale creation.
- **XSI-049:** XBD §2.1.4.1 requires the marked headers, functions, and extensions. These are kernel/libc/SDK responsibilities; no exhaustive system interface evidence or Issue 8 declaration exists for either host.
- **XSI-050:** `getconf _POSIX_FSYNC` gave 200112/200809 (macOS/Debian); indicator only, not functional Issue 8 qualification.
- **XSI-051:** `getconf _POSIX_THREAD_ATTR_STACKADDR` gave 200112/200809; same limitation.
- **XSI-052:** `getconf _POSIX_THREAD_ATTR_STACKSIZE` gave 200112/200809; same limitation.
- **XSI-053:** `getconf _POSIX_THREAD_PROCESS_SHARED` gave 200112/200809; no all-interface qualification follows.
- **XSI-054:** No optional encryption, realtime, advanced realtime, realtime threads or advanced realtime threads claim; no XBD §2.1.2 conformance document proposed. The documented shell behavior is not such a document.

**Exit gate open.** Scope is named shell regression evidence and the listed provider observations. Neither platform qualifies for a full UP, XSI or POSIX.1-2024 claim. No changes to the pinned provider deployment or to Sections 2–4.

## Final verification

`cargo fmt --check` and `cargo clippy --locked --all-targets -- -D warnings` passed on both targets. The pinned utility image lacks Rust formatting/lint components; the Debian final gates used the existing locale-enabled regression image `sha256:db3b400736fc22e29ec82ae1253a8504cad9ab44a34420cc05cbc9c2dff9e370`. `cargo test --locked -j 2 -- --nocapture --test-threads=1` finished with **602 passed / 3 ignored on macOS** and **607 passed / 2 ignored on Debian**, with 94 real-PTY passes and one Git-completion ignore on each. These are harness totals, not executed requirement counts: macOS still has the APFS early returns and unprivileged identity exclusion described above and in the UP report.

The first macOS full run timed out before `command-finished` in `without_notify_a_stop_notice_waits_for_the_next_prompt`. The unchanged focused test and then the unchanged full suite passed; the first failure is retained as intermittent, not removed or excused by a changed timeout. `sh -n` passed for both provider scripts; the XSI terminal script ran against fresh PTYs on both targets. Raw shell test logs are retained locally under `target/section5-reports/22f7b4a/` (including the failed first run).

### Subsequent work (not added to either inventory)

If a later pass is authorized, separately qualify an alternate Darwin filesystem for native-byte names and an issued-release artifact under the intended locale/terminal combination. Revisit uncommon vi expansion/terminal combinations before making a wider editor claim. No subsequent audit was started here.
