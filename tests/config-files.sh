#!/usr/bin/env bash
# Exercise the real CLI with private paths and no desktop session.
set -euo pipefail
cd "$(dirname "$0")/.."
exe=$(realpath "${1:-target/debug/keydex}")
test -x "$exe"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mkdir "$tmp/run" "$tmp/keydex"
chmod 700 "$tmp/run"
export HOME="$tmp" XDG_CONFIG_HOME="$tmp" XDG_RUNTIME_DIR="$tmp/run"
unset WAYLAND_DISPLAY DISPLAY HYPRLAND_INSTANCE_SIGNATURE
umask 077
config="$tmp/keydex/config.toml"
failed=0

expect_error() {
    local status=0 expected=$1
    shift
    timeout 2s "$exe" "$@" 2>"$tmp/error" || status=$?
    if (( status == 0 || status >= 124 )) || ! grep -Fq "$expected" "$tmp/error"; then
        echo "Expected $* error containing '$expected', got exit $status" >&2
        cat "$tmp/error" >&2
        failed=1
    fi
}

reject() {
    expect_error "$1" config check --config "$config"
    expect_error "$1" mode read --dry-run
    expect_error "$1" daemon
}

mkfifo "$config"
reject 'regular file'
rm "$config"
printf '%*s' 1048576 '' >"$config"
timeout 2s "$exe" config check --config "$config"
printf ' ' >>"$config"
reject '1 MiB'
: >"$config"
chmod 0660 "$config"
reject 'write access'
exit "$failed"
