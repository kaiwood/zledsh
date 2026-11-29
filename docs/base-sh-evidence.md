# Issue 8 base `sh` release checklist

## Target configurations

The initial assessment is for the POSIX.1-2024 **base shell component**, not the host utility set, system interfaces, User Portability, or XSI. This is an assessment plan, not a release claim.

- **macOS 26.5.1 (25F80), arm64:** Install into a scratch prefix with `cargo install --locked`, then invoke that prefix's `bin/zledsh`. Use the system `/usr/bin:/bin` utility path and an unprivileged account. The tested filesystem rejects some native pathname fixtures; mark those cases separately rather than counting them as passes.
- **Debian 12.14, arm64, LinuxKit 7.0.14 container:** Use the same scratch install procedure with the Debian system utilities and a real `/dev/pts`. Run permission fixtures as a non-root user, and run native pathname fixtures on the container filesystem rather than a macOS bind mount. This utility image has known Issue 8 gaps, so it is a shell test host, not a qualified shell-and-utilities environment.

Both targets use a fresh home and working directory, `LC_ALL=C` or `POSIX` for the baseline, and installed UTF-8, ISO-8859-1, and Shift-JIS for the corresponding fixtures. Use a real PTY for terminal tests and `-o plainprompt` for portable prompt input. Test an isolated `sh` entry pointing to the installed binary as well as the distributed `zledsh` name; do not replace the system shell. Follow the [installed procedure](installed-sh.md) for artifact verification. Other architectures, OS versions, utility sets, and locale/filesystem combinations are unassessed.
