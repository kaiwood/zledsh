#!/bin/sh
# Run against an installed artifact, not Cargo's integration-test binary.
set -eu
[ "$#" -eq 1 ] && [ -x "$1" ] || exit 2
case $1 in /*) binary=$1 ;; *) exit 2 ;; esac
if [ "$(id -u)" -eq 0 ]; then
    echo 'permission fixtures require a non-root user' >&2
    exit 2
fi
scratch=$(mktemp -d)
trap 'chmod -R u+rwx "$scratch"; rm -rf "$scratch"' EXIT
cd "$scratch"
mkdir denied open home
printf 'printf unreachable\n' >unreadable
: >denied/found
: >open/found
chmod 000 unreadable denied
[ ! -r unreadable ] && [ ! -x denied ] || exit 2
invoke() {
    env -i HOME="$scratch/home" PATH=/usr/bin:/bin LC_ALL=C "$binary" "$@"
}

if invoke ./unreadable >out 2>err; then exit 1; fi
[ ! -s out ] && grep -F unreadable err >/dev/null || exit 1
printf '%s\n' 'PASS: installed named script rejects unreadable input'

if invoke -c '. ./unreadable; printf unreachable' >out 2>err; then exit 1; fi
[ ! -s out ] && grep -F unreadable err >/dev/null || exit 1
invoke -ic '. ./unreadable; printf continued' >out 2>err
[ "$(cat out)" = continued ] && grep -F unreadable err >/dev/null || exit 1
printf '%s\n' 'PASS: installed dot rejects unreadable input in batch and recovers interactively'

invoke -c 'printf "%s\n" */found' >out 2>err
printf 'open/found\n' >expected
cmp -s expected out && [ ! -s err ] || exit 1
printf '%s\n' 'PASS: installed pathname expansion ignores denied traversal'
