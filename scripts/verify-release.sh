#!/bin/sh
# Run from the repository root. Preserve each gate's output, even on failure.
set -eu
if [ "$#" -ne 2 ]; then
    echo 'usage: scripts/verify-release.sh REV /absolute/new-report-directory' >&2
    exit 2
fi
case $2 in /*) report=$2 ;; *) exit 2 ;; esac
repo=$(pwd -P)
revision=$(git rev-parse --verify --end-of-options "$1^{commit}")
if ! mkdir "$report"; then
    echo 'release reports require a new directory; refusing to reuse an old result' >&2
    exit 2
fi
: >"$report/status.tsv"
failed=0
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
# The Linux permission gate must be able to traverse the prefix as nobody.
chmod 755 "$scratch"
mkdir "$scratch/source"
git archive "$revision" >"$scratch/source.tar"
tar xf "$scratch/source.tar" -C "$scratch/source"
cd "$scratch/source"
export CARGO_TARGET_DIR="$scratch/target"
export CARGO_BUILD_JOBS=2
unset ZLEDSH_TEST_BINARY ZLEDSH_REQUIRE_IDENTITY_FIXTURE ZLEDSH_REQUIRE_NATIVE_PATH_FIXTURES || :

sha256() {
    if command -v sha256sum >/dev/null; then sha256sum "$@"; else shasum -a 256 "$@"; fi
}

gate() {
    name=$1
    shift
    status=0
    "$@" >"$report/$name.log" 2>&1 || status=$?
    printf '%s\t%s\n' "$name" "$status" >>"$report/status.tsv"
    [ "$status" -eq 0 ] || failed=1
}

{
    printf 'revision=%s\n' "$revision"
    uname -a
    if command -v sw_vers >/dev/null; then sw_vers; else cat /etc/os-release; fi
    rustc -Vv
    cargo -V
    cargo clippy -V
    cargo fmt --version
    cc --version
    id
    getconf _POSIX_VERSION
    for name in C POSIX en_US.UTF-8 en_US.ISO8859-1 ja_JP.SJIS cs_CZ.UTF-8; do
        printf '%s: ' "$name"
        LC_ALL="$name" locale charmap || :
    done
    sha256 "$scratch/source.tar" "$repo/scripts/verify-release.sh" "$repo/scripts/probe-installed-permissions.sh"
} >"$report/inputs.log" 2>&1

gate fmt cargo fmt --check
gate clippy cargo clippy --locked --all-targets -- -D warnings
gate full cargo test --locked --no-fail-fast -- --test-threads=1 --nocapture
gate install cargo install --locked --path . --root "$scratch/install"
binary=$scratch/install/bin/zledsh
if [ -x "$binary" ]; then
    sha256 "$binary" >"$report/artifact.before.log"
    gate installed env ZLEDSH_TEST_BINARY="$binary" cargo test --locked --no-fail-fast \
        --test sh_invocation --test posix_boundaries --test portability_audit --test terminal \
        -- --test-threads=1 --nocapture
    if [ "$(id -u)" -eq 0 ]; then
        # Copy the fixture away from repository mount/private home permissions.
        cp "$repo/scripts/probe-installed-permissions.sh" "$scratch/permissions.sh"
        chmod 644 "$scratch/permissions.sh"
        cd "$scratch"
        gate permissions runuser -u nobody -- /bin/sh "$scratch/permissions.sh" "$binary"
    else
        gate permissions /bin/sh "$repo/scripts/probe-installed-permissions.sh" "$binary"
    fi
    sha256 "$binary" >"$report/artifact.after.log"
    gate artifact cmp "$report/artifact.before.log" "$report/artifact.after.log"
else
    printf 'installed\tblocked\npermissions\tblocked\nartifact\tblocked\n' >>"$report/status.tsv"
    failed=1
fi
(cd "$report" && sha256 ./*.log status.tsv >SHA256SUMS)
exit "$failed"
