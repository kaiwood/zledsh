#!/bin/sh
# Smoke checks for a candidate utility image, not an Issue 8 conformance suite.
set -eu

case ${1-} in
    /*) binary=$1 ;;
    *) echo 'usage: probe-host-utilities.sh /absolute/path/to/zledsh' >&2; exit 2 ;;
esac
[ "$#" -eq 1 ] && [ -x "$binary" ] || exit 2
export LC_ALL=C PATH=/usr/bin:/bin
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
cd "$scratch"
mkdir home
failures=0

fail() {
    printf 'FAIL: %s\n' "$*" >&2
    failures=$((failures + 1))
}

invoke() {
    env -i LC_ALL=C HOME="$scratch/home" PATH=/nonexistent "$binary" "$@"
}

dispatch() {
    invoke -c 'command -p "$@"' probe "$@"
}

lookup() {
    invoke -c 'command -p -v "$1"' probe "$1"
}

# Compare status and both streams against the same executable invoked directly.
compare() {
    utility=$1
    executable=$2
    shift 2
    direct_status=0 dispatched_status=0
    env -i LC_ALL=C HOME="$scratch/home" PATH=/nonexistent "$executable" "$@" \
        <input >direct.out 2>direct.err || direct_status=$?
    dispatch "$utility" "$@" <input >dispatch.out 2>dispatch.err || dispatched_status=$?
    # A direct absolute invocation can include that spelling in its diagnostic.
    sed "s|^/usr/bin/$utility:|$utility:|;s|^/bin/$utility:|$utility:|" direct.err >direct.normalized
    if [ "$direct_status" -ne "$dispatched_status" ] ||
        ! cmp -s direct.out dispatch.out || ! cmp -s direct.normalized dispatch.err; then
        fail "$utility: direct and command -p results differ"
    fi
}

expect_success() {
    if [ "$direct_status" -ne 0 ] || [ -s direct.err ] || ! cmp -s expected direct.out; then
        fail "$1: unexpected direct result (status $direct_status)"
    else
        printf 'PASS: %s\n' "$1"
    fi
}

selected_sh=$(lookup sh) || selected_sh=
case $selected_sh in
    /*)
        if ! [ "$selected_sh" -ef "$binary" ]; then
            fail "command -p sh resolves to $selected_sh, not the candidate binary"
        else
            printf 'PASS: command -p sh selects the candidate binary\n'
        fi ;;
    *) fail 'command -p cannot resolve an external sh' ;;
esac

: >input
if executable=$(lookup printf) && [ -x "$executable" ]; then
    compare printf "$executable" '%2$s:%1$s\n' one two
    printf 'two:one\n' >expected
    expect_success 'printf numbered conversions'
    compare printf "$executable" '%d' not-a-number
    if [ "$direct_status" -gt 0 ] && [ -s direct.err ]; then
        printf 'PASS: printf reports an invalid numeric operand\n'
    else
        fail 'printf accepted an invalid numeric operand without a diagnostic'
    fi
else
    fail 'command -p cannot resolve printf'
fi

if executable=$(lookup bc) && [ -x "$executable" ]; then
    printf 'scale=2; 1/8\n' >input
    # bc may omit the leading zero when the integral part is zero.
    compare bc "$executable"
    printf '0.12\n' >expected
    if ! cmp -s expected direct.out; then printf '.12\n' >expected; fi
    expect_success 'bc decimal arithmetic'
else
    fail 'command -p cannot resolve bc'
fi

: >input
if executable=$(lookup pax) && [ -x "$executable" ]; then
    printf 'archive payload\n' >member
    if dispatch pax -w -x ustar -f sample.tar member >archive.out 2>archive.err &&
        [ ! -s archive.out ] && [ ! -s archive.err ]; then
        compare pax "$executable" -f sample.tar
        printf 'member\n' >expected
        expect_success 'pax ustar create and list'
    else
        fail 'pax could not create a ustar archive'
    fi
else
    fail 'command -p cannot resolve pax'
fi

if executable=$(lookup ed) && [ -x "$executable" ]; then
    printf 'a\neditor payload\n.\n1p\nw edited\nq\n' >input
    compare ed "$executable" -s
    printf 'editor payload\n' >expected
    expect_success 'ed scripted edit and print'
    if ! cmp -s expected edited; then fail 'ed did not save the expected file'; fi
else
    fail 'command -p cannot resolve ed'
fi

if executable=$(lookup uuencode) && [ -x "$executable" ]; then
    printf 'encoded payload\000\377' >input
    compare uuencode "$executable" -m decoded
    if [ "$direct_status" -eq 0 ] && [ ! -s direct.err ] && [ -s dispatch.out ]; then
        mv dispatch.out encoded
        cp input payload
        cp encoded input
        if executable=$(lookup uudecode) && [ -x "$executable" ]; then
            compare uudecode "$executable" -o decoded
            : >expected
            expect_success 'uuencode and uudecode Base64 round trip'
            if ! cmp -s payload decoded; then fail 'uudecode changed the payload'; fi
        else
            fail 'command -p cannot resolve uudecode'
        fi
    else
        fail 'uuencode did not produce an encoded payload'
    fi
else
    fail 'command -p cannot resolve uuencode'
fi

: >input
if executable=$(lookup wc) && [ -x "$executable" ]; then
    if truncate -s 4294967297 sparse; then
        compare wc "$executable" -c sparse
        # wc is permitted to pad its count field.
        if [ "$direct_status" -eq 0 ] && [ ! -s direct.err ] &&
            [ "$(awk '{print $1, $2}' direct.out)" = '4294967297 sparse' ]; then
            printf 'PASS: wc counts a file beyond 4 GiB\n'
        else
            fail 'wc did not report the large-file byte count'
        fi
    else
        fail 'could not create the sparse large-file fixture'
    fi
else
    fail 'command -p cannot resolve wc'
fi

[ "$failures" -eq 0 ]
