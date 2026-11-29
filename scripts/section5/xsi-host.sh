#!/bin/sh
# Narrow witnesses only, not certification. No system clock or service changes.
set -u
export PATH=/usr/bin:/bin LC_ALL=C TZ=UTC0
work=$(mktemp -d) || exit 1
trap 'rm -rf "$work"' EXIT
cd "$work" || exit 1
export HOME="$work"
probe() {
    label=$1; shift
    printf '\n== %s\n' "$label"
    "$@"
    printf 'status=%s\n' "$?"
}
for key in _POSIX_VERSION _XOPEN_UNIX _XOPEN_VERSION POSIX2_UPE POSIX2_CHAR_TERM POSIX2_LOCALEDEF _POSIX_FSYNC _POSIX_THREAD_ATTR_STACKADDR _POSIX_THREAD_ATTR_STACKSIZE _POSIX_THREAD_PROCESS_SHARED; do
    probe "$key" getconf "$key"
done
for name in at batch c17 cal chmod compress crontab date dd df ex fuser ipcrm ipcs link localedef ls mailx nl od pr ps stty tabs tr uncompress unlink who xargs zcat ar nm make patch strip gencat; do
    probe "provider $name" command -v "$name"
done
printf '%s\tZ' '-n a' > echo.expected
/usr/bin/echo -n 'a\tZ\c' skipped > echo.actual
probe 'echo XSI literal -n and escapes' cmp echo.expected echo.actual
probe 'cal month/year' cal 1 2024
mkdir sticky
probe 'chmod +t' chmod +t sticky
probe 'sticky bit' test -k sticky
printf 'A' > ascii
probe 'dd EBCDIC conversion' dd if=ascii of=ebcdic conv=ebcdic
printf '\301' > ebcdic.expected
probe 'dd byte' cmp ebcdic.expected ebcdic
probe 'df XSI totals' df -t .
probe 'fuser current directory' fuser -c .
probe 'ipcs message queues' ipcs -q
probe 'link original to hardlink' link ascii hardlink
probe 'hardlink same inode' test ascii -ef hardlink
probe 'ls -go' ls -go ascii
probe 'nl default' nl ascii
probe 'od legacy offset' od -b ascii +0
probe 'pr -f' pr -f ascii
ps -ef > ps.out
printf '\n== ps -ef\nstatus=%s\n' "$?"
printf 'aB\n' | tr '[:lower:]' '[:upper:]' > tr.actual
printf 'AB\n' > tr.expected
probe 'tr class mapping' cmp tr.expected tr.actual
probe 'unlink hardlink' unlink hardlink
probe 'hardlink removed' test ! -e hardlink
who -a > who.out
printf '\n== who -a\nstatus=%s\n' "$?"
printf 'alpha beta\n' | xargs -I '{}' printf '<%s>\n' '{}' > xargs.actual
printf '<alpha beta>\n' > xargs.expected
probe 'xargs -I' cmp xargs.expected xargs.actual
if command -v compress >/dev/null; then
    yes 'fixture compression line' | head -n 100 > source
    if compress -c source > source.Z; then
        probe 'compress .Z nonempty' test -s source.Z
        uncompress -c source.Z > restored
        probe 'uncompress .Z' cmp source restored
        zcat source.Z > restored
        probe 'zcat .Z' cmp source restored
    fi
fi
if [ "${1-}" = --disposable-ipc ] && command -v ipcmk >/dev/null; then
    queue=$(ipcmk -Q | awk 'NF { print $NF }')
    case $queue in ''|*[!0-9]*) exit 1;; esac
    trap 'ipcrm -q "$queue" 2>/dev/null || :; rm -rf "$work"' EXIT
    probe 'ipcrm remove own queue' ipcrm -q "$queue"
fi
