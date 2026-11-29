#!/bin/sh
# Inventory lookup only. The XCU index includes optional utilities.
set -eu

case ${1-} in
    /*) binary=$1 ;;
    *) echo 'usage: inventory-host-utilities.sh /absolute/path/to/zledsh' >&2; exit 2 ;;
esac
[ "$#" -eq 1 ] && [ -x "$binary" ] || exit 2
index=$(dirname "$0")/issue8-utility-names.txt
export LC_ALL=C PATH=/usr/bin:/bin
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
printf 'name\tlookup\tresolution\n'
while IFS= read -r name; do
    case $name in ''|\#*) continue ;; esac
    if result=$(env -i HOME="$scratch" LC_ALL=C PATH=/nonexistent \
        "$binary" -c 'command -p -v "$1"' inventory "$name"); then
        case $result in
            /*) if [ -x "$result" ]; then status=external; else status=not-executable; fi ;;
            *) status=shell ;;
        esac
    else
        status=unresolved
        result=
    fi
    printf '%s\t%s\t%s\n' "$name" "$status" "$result"
done <"$index"
