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
