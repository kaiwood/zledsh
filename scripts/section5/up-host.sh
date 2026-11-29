#!/bin/sh
# Provider observations only; run on macOS or via /bin/dash in the pinned image.
set -eu
export PATH=/usr/bin:/bin LC_ALL=C
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"
export HOME="$work" TERM=xterm
for key in _POSIX_VERSION POSIX2_UPE POSIX2_CHAR_TERM; do
    printf '%s: ' "$key"
    getconf "$key" || :
done
for provider in ex man more talk vi crontab mailx; do
    command -v "$provider" || printf 'Unavailable: %s\n' "$provider"
done
if command -v ex >/dev/null; then
    printf 'sample\n' > input
    printf '1s/sample/edited/\nwq\n' | ex -s input
    grep -x edited input
fi
if command -v man >/dev/null; then
    MANPAGER=cat man sh > manual
    test -s manual && printf 'man sh: nonempty\n'
fi
printf 'first\n\n\n\nlast\n' > original
printf 'first\n\nlast\n' > expected
more -s original > actual
if cmp expected actual; then
    printf 'more -s: pass\n'
else
    printf 'more -s mismatch (octal): '
    od -An -to1 actual
fi
if [ "${1-}" = --disposable-crontab ]; then
    test "$(id -u)" -eq 0
    trap '/usr/sbin/runuser -u nobody -- crontab -r 2>/dev/null || :; rm -rf "$work"' EXIT
    chmod 755 "$work"
    cat > editor <<'EDITOR'
#!/bin/dash
sleep 1
printf '%s\n' '* * * * * : # UP crontab editor witness' > "$1"
EDITOR
    chmod 755 editor
    /usr/sbin/runuser -u nobody -- env EDITOR="$work/editor" VISUAL="$work/editor" crontab -e </dev/null
    /usr/sbin/runuser -u nobody -- crontab -l | grep -Fx '* * * * * : # UP crontab editor witness'
    /usr/sbin/runuser -u nobody -- crontab -r
fi
printf 'From fixture Thu Jan  1 00:00:00 1970\nSubject: UP mailbox witness\n\nMessage body\n\n' > mailbox
printf 'print\nexit\n' | mailx -n -f "$work/mailbox" > viewed
grep -F 'UP mailbox witness' viewed
grep -F 'Message body' viewed
