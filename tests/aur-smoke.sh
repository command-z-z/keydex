#!/usr/bin/env bash
# Generate AUR metadata from an isolated release fixture without network access.
set -euo pipefail
root=$(realpath "$(dirname "$0")/..")
prepare="$root/scripts/prepare-aur.sh"
version=$(awk -F'"' '/^version = / {print $2; exit}' "$root/Cargo.toml")
archive="keydex-$version-linux-x86_64.tar.gz"
tmp=$(mktemp -d)
trap 'rm -r --one-file-system -- "$tmp"' EXIT
export HOME="$tmp"
cd "$tmp"
mkdir "mock dist" "keydex-$version"
printf 'fixture\n' >"keydex-$version/keydex"
tar -czf "mock dist/$archive" "keydex-$version"
(cd "mock dist"; sha256sum "$archive" > SHA256SUMS)
digest=$(cut -d' ' -f1 "mock dist/SHA256SUMS")

"$prepare" "mock dist" aur
test "$(find aur -mindepth 1 | wc -l)" -eq 2
(cd aur; makepkg --printsrcinfo) | diff -u aur/.SRCINFO -
sed 's/^[[:space:]]*//' aur/.SRCINFO >metadata
for value in \
    "pkgbase = keydex-wayland-bin" "pkgname = keydex-wayland-bin" \
    "pkgver = $version" "pkgrel = 1" "arch = x86_64" "license = MIT" \
    "url = https://github.com/command-z-z/keydex" \
    "source = https://github.com/command-z-z/keydex/releases/download/v$version/$archive" \
    "sha256sums = $digest" "provides = keydex-wayland=$version" "conflicts = keydex"; do
    grep -Fxq "$value" metadata
done

touch aur/keep
cp -r aur expected
"$prepare" "$tmp/mock dist" "$tmp/aur"
diff -r expected aur
printf 'tampered\n' >>"mock dist/$archive"
if "$prepare" "mock dist" aur >failure.log 2>&1; then
    echo "Accepted a modified archive" >&2
    exit 1
fi
grep -Fq 'SHA256SUMS' failure.log
diff -r expected aur
echo 'Offline AUR generation, package metadata and checksum rejection passed.'
