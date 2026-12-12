#!/usr/bin/env bash
# Install from the extracted binary archive. Never replace a user's settings.
set -euo pipefail
cd "$(dirname "$0")"
dest="$HOME/.local/bin/keydex"
config="${XDG_CONFIG_HOME:-$HOME/.config}/keydex/config.toml"
state="${XDG_STATE_HOME:-$HOME/.local/state}/keydex"
previous="$state/previous"
if [[ $# == 1 && $1 == --rollback ]]; then
    [[ -x "$previous" ]] || { echo "No saved Keydex executable." >&2; exit 1; }
    source_bin="$previous"
elif [[ $# == 0 ]]; then
    sha256sum --quiet -c SHA256SUMS
    source_bin=./keydex
    "$source_bin" config check --config examples/keydex.toml
    if [[ -e "$config" || -L "$config" ]]; then
        "$source_bin" config check --config "$config"
    fi
else
    echo "Usage: ./install.sh [--rollback]" >&2
    exit 2
fi
mkdir -p "$(dirname "$dest")" "$state"
if [[ -L "$dest" || ( -e "$dest" && ! -f "$dest" ) ]]; then
    echo "Refusing to replace non-regular file $dest" >&2
    exit 1
fi
temp=$(mktemp "$(dirname "$dest")/.keydex.XXXXXXXX")
trap 'if [[ -f "$temp" ]]; then unlink "$temp"; fi' EXIT
install -m755 "$source_bin" "$temp"
if [[ $# == 0 ]]; then
    if [[ -f "$dest" ]] && ! cmp -s "$dest" "$temp"; then
        prev_temp=$(mktemp "$state/.previous.XXXXXXXX")
        install -m700 "$dest" "$prev_temp"
        mv -fT "$prev_temp" "$previous"
    fi
    if [[ ! -e "$config" && ! -L "$config" ]]; then
        install -Dm600 examples/keydex.toml "$config"
    fi
fi
mv -fT "$temp" "$dest"
echo "Installed $dest. Restart the user service if it is running."
