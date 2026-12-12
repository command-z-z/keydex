#!/usr/bin/env bash
# Isolate HOME and run the installed binary, including update and rollback.
set -euo pipefail
archive=$(realpath "$1")
version=$(awk -F'"' '/^version = / {print $2; exit}' "$(dirname "$0")/../Cargo.toml")
test -n "$version"
tmp=$(mktemp -d)
trap 'rm -r --one-file-system -- "$tmp"' EXIT
export HOME="$tmp" XDG_RUNTIME_DIR="$tmp" XDG_CONFIG_HOME="$tmp/.config" XDG_STATE_HOME="$tmp/.local/state"
unset WAYLAND_DISPLAY DISPLAY HYPRLAND_INSTANCE_SIGNATURE SWAYSOCK
tar -xzf "$archive" -C "$tmp"
cd "$tmp/keydex-$version"
sha256sum --quiet -c SHA256SUMS
for file in LICENSE LICENSE-NERU THIRD-PARTY-NOTICES README.md README.zh-CN.md; do test -s "$file"; done
./install.sh
bin="$HOME/.local/bin/keydex"
[[ "$("$bin" --version)" == "keydex $version" ]]
"$bin" config check
config="$XDG_CONFIG_HOME/keydex/config.toml"
echo '# keep this local setting' >> "$config"
printf '#!/bin/sh\necho prior\n' > "$bin"
./install.sh
[[ "$("$bin" --version)" == "keydex $version" ]]
grep -q 'keep this local setting' "$config"
./install.sh --rollback
[[ "$("$bin" --version)" == prior ]]
test -f "$config"
printf '\n[nonexistent]\n' >> "$config"
if ./install.sh > "$HOME/bad-config.log" 2>&1; then exit 1; fi
[[ "$("$bin" --version)" == prior ]]
grep -q 'invalid config' "$HOME/bad-config.log"
echo "Installation, local config preservation and rollback passed."
