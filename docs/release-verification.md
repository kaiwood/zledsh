# Section 4 release verification

## Frozen inventory

Candidate: unpublished `zledsh` 0.4.0 at `ddfbfdda71a895a85e5e904214bb35f1ea53e29d`. Use Rust 1.95.0 (`59807616e`) and Cargo 1.95.0 (`f2d3ce0bd`), `cargo install --locked` in a fresh prefix from the candidate's Git archive, and the [installed acceptance procedure](installed-sh.md#run-the-checks). Targets: macOS 26.5.1 (25F80) arm64 and Debian 12.14 arm64 on LinuxKit 7.0.14, using the existing locale-enabled test image `sha256:db3b400736fc22e29ec82ae1253a8504cad9ab44a34420cc05cbc9c2dff9e370`. These are shell regression targets, not utility-environment claims. Use the host utilities on each test target. Evaluate the Debian utility candidate independently using its [existing frozen evidence](host-utility-qualification.md#service-and-terminal-fixture-follow-up).

Proposed scope: **The named arm64 candidate builds have recorded shell regression and installed-binary acceptance results for the named test configurations, with explicit exclusions. This is not a POSIX.1-2024 conformance claim.** No UP, XSI, system-interface, or certification claim is proposed.

The following 15 tasks are frozen before implementation or verification. These group only Section 4 requirements; do not expand Sections 2 or 3.

1. **R01 — Pin.** Record candidate revision, Rust/Cargo, installation and target configurations.
2. **R02 — Automate.** Provide a repeatable release check using a fresh candidate archive, named gates, separate logs, and artifact identity; reject report-directory reuse. Verify the guard.
3. **R03 — Format.** Run `cargo fmt --check` on the archived candidate.
4. **R04 — Lint.** Run strict locked Clippy on both targets.
5. **R05 — macOS regressions.** Run the full locked serial suite with real PTYs on macOS arm64.
6. **R06 — Debian regressions.** Run the full locked serial suite with real PTYs on Debian arm64.
7. **R07 — macOS artifact.** Install in a fresh prefix, hash the binary, and run the four installed acceptance targets with real PTYs on macOS.
8. **R08 — Debian artifact.** Install in a fresh prefix, hash the binary, and run the four installed acceptance targets with real PTYs on Debian.
9. **R09 — Permissions.** Run unreadable script, unreadable dot file and denied traversal against the installed binaries as non-root.
10. **R10 — Skip disposition.** Inspect ignored and silently skipped fixtures, naming required gaps and optional/out-of-scope cases. Reuse evidence only where build inputs and relevant target assumptions are unchanged.
11. **R11 — Failure disposition.** Inspect failed checks; record causes before retrying. Rerun affected gates if a relevant input changes.
12. **R12 — Preserve.** Record named gate results and log hashes against installed binaries, retaining logs separately and specifying what invalidates the report.
13. **R13 — Claim review.** Review the Section 2 clause matrix and Section 3 host evidence against the exact proposed scope. Record limits and choices and do not broaden the README disclaimer.
14. **R14 — Conditional claims.** Decide applicability of XBD §2.1.2 and §2.1.3.1 full-implementation qualification and certification; do neither absent such a proposed claim.
15. **R15 — Reconcile.** Update the active plan's three Section 4 checkboxes separately and record the exit gate disposition without reopening earlier inventories.

## Repeat the gates

From the repository root, with the pinned compiler selected and the target locales installed:

```sh
scripts/verify-release.sh ddfbfdda71a895a85e5e904214bb35f1ea53e29d /absolute/new-report-dir
```

The runner archives the named Git revision, uses a private Cargo target directory and a fresh install root, then runs the four installed targets and permission probes against that binary. It records an input manifest, one log per gate, status codes, pre- and post-test artifact hashes, and a checksum file. It returns nonzero on a failed or blocked automated check. A fresh directory is mandatory. A zero runner status still requires review of ignores and early returns before publishing the report. Use it again for a different revision, toolchain, host, or installation procedure; do not copy a previous result to the new candidate.

On Debian, run the same command inside the locale-enabled image above, with the checkout read-only and a writable report directory. Generate `cs_CZ.UTF-8` with `localedef -i cs_CZ -f UTF-8 cs_CZ.UTF-8` if it is not present. The full and installed harnesses run as container root for the identity fixture; the runner drops to `nobody` for the installed permission probes. The fixture image uses the package and locale prerequisites in [installed verification](installed-sh.md#run-the-checks); it is separate from the isolated Section 3 utility image. On macOS the runner and permission probes use the current unprivileged account.

## Scope and claim review

The [base-shell ledger](base-sh-requirements.md) records scoped dispositions. The [Darwin byte-path exceptions](base-sh-evidence.md#native-pathname-dispositions) are not covered by that row count. The [Section 3 results](host-utility-qualification.md#service-and-terminal-fixture-follow-up) verify 112 frozen fixtures in a named disposable Debian utility image. They do not establish every required utility behavior and do not describe the utility set used in the shell regression containers. Neither record justifies describing the installed binary as a conforming POSIX environment.

The named configurations retain the documented [`sh` invocation and extension isolation](installed-sh.md#environment-under-test), [source encodings and byte handling](shell-bytes.md), [limits and enabled extensions](shell-limits-and-extensions.md), and [signal and job behavior](shell-signals.md). In particular, clean invocations use `/usr/bin:/bin`, baseline shell source is byte-oriented under `C` and `POSIX`, and `-o plainprompt` disables the prompt shortcuts without changing portable shell input. The report excludes other architectures and host versions, UP and XSI profiles, unverified native pathname spellings on Darwin, and exhaustive host utility behavior.

The README's no-conformance disclaimer remains unchanged. A full implementation claim would require the mandatory system interfaces and `_POSIX_VERSION` of `202405L` under [XBD §2.1.3.1](https://pubs.opengroup.org/onlinepubs/9799919799/basedefs/V1_chap02.html#tag_02_01_03_01) and the conformance documentation in [XBD §2.1.2](https://pubs.opengroup.org/onlinepubs/9799919799/basedefs/V1_chap02.html#tag_02_01_02). These are not applicable to the proposed regression-only wording and were not attempted. No certification is claimed.

## Candidate result

The runner at `79eee5a` completed on both frozen targets with exit status **0**. Formatting, strict locked Clippy, full locked serial tests, fresh installation, the four installed acceptance targets, non-root permissions, and artifact hash stability all returned zero on each target. Both full and installed test runs used real PTYs. The runner's duplicate-directory guard returned status 2 and left the existing directory empty. No failed automated check needed a retry.

- **macOS arm64:** full suite 596 passed, 3 ignored; installed acceptance 243 passed, 2 ignored. Binary SHA-256: `f9d23b3312864db21b54e45717d276e325c7a01446ef2d234683d3f786ee69f1`.
- **Debian arm64:** full suite 601 passed, 2 ignored; installed acceptance 247 passed, 1 ignored. Binary SHA-256: `9a6f9f366b071f2ee67c52d8c47fe69a103ad2ab214205ef4ccae819916d25fc`.
- **Installed permission probes:** unreadable named input, unreadable dot input (batch failure and interactive recovery), and denied pathname traversal passed on both targets. Debian ran these as `nobody`; macOS ran as the invoking unprivileged user. The Debian full-suite root-only omissions do not serve as permission evidence.

The numbers are harness totals, not counts of executed mandatory behavior. The macOS full and installed logs each record five native-byte fixture early returns with `EILSEQ` during pathname creation on APFS, before the shell ran. Debian exercised those cases. No alternate Darwin filesystem was available; those five cases remain unverified and are excluded from the proposed scope. The macOS strict UID/GID launcher did not run against this exact installed artifact (non-root); the independent GID fixture was ignored in the normal suite. The [earlier Darwin identity observations](base-sh-evidence.md#administrator-run-darwin-identity-result) remain separate evidence, not exact-artifact passes; shell, tests and Cargo build inputs are unchanged from `4307e89`. Debian's credential fixture ran as container root. The agent timeout and Git completion ignores are not evidence for base shell behavior. The tested hosts reported `_POSIX_VERSION` `200112` (macOS) and `200809` (Debian); no system-interface qualification was attempted.

[macOS gate record](release-reports/ddfbfdd/mac/status.tsv) and [log checksums](release-reports/ddfbfdd/mac/SHA256SUMS); [Debian gate record](release-reports/ddfbfdd/debian/status.tsv) and [log checksums](release-reports/ddfbfdd/debian/SHA256SUMS). The raw logs are retained locally under `target/release-reports/ddfbfdda71a895a85e5e904214bb35f1ea53e29d/`; export that directory before removing the Cargo target tree. Both checksum manifests were checked successfully. Requalify on relevant source, build, utility provider, host, filesystem, or locale changes; use a new report directory for each artifact.

**Frozen disposition:** R01–R13 and R15 are complete for the regression-only scope. R14 is not applicable to that wording. Section 4 publishes the named regression evidence and exclusions; this does not close a POSIX conformance gate. No failure or skip was retried as a pass. No additional requirements were added and no earlier inventory was reopened.
