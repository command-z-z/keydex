#!/usr/bin/env bash
# Generate metadata for a stable binary release. No downloads or uploads.
set -euo pipefail
if (( $# != 2 )); then
    echo "Usage: $0 DIST_DIR DEST_DIR" >&2
    exit 2
fi
if (( EUID == 0 )) || ! command -v makepkg >/dev/null; then
    echo 'Run as a regular user with makepkg installed.' >&2
    exit 1
fi
dist=$1
dest=$2
root=$(realpath "$(dirname "$0")/..")
version=$(awk -F'"' '/^version = / {print $2; exit}' "$root/Cargo.toml")
if [[ ! $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
    echo "Expected a stable Cargo.toml version, got '$version'" >&2
    exit 1
fi
archive="keydex-$version-linux-x86_64.tar.gz"
digest=$(sha256sum < "$dist/$archive" | cut -d' ' -f1)
expected=$(awk -v file="$archive" 'NF == 2 && $2 == file {print $1}' "$dist/SHA256SUMS")
if [[ $digest != "$expected" ]]; then
    echo "Missing, duplicate or mismatched SHA256SUMS entry for $archive" >&2
    exit 1
fi

# Stage both files before replacing anything in an existing AUR checkout.
tmp=$(mktemp -d)
trap 'rm -r --one-file-system -- "$tmp"' EXIT
sed -e "s/@VERSION@/$version/g" -e "s/@SHA256@/$digest/g" \
    "$root/scripts/PKGBUILD.in" >"$tmp/PKGBUILD"
(cd "$tmp"; makepkg --printsrcinfo >.SRCINFO)
mkdir -p -- "$dest"
mv -fT -- "$tmp/PKGBUILD" "$dest/PKGBUILD"
mv -fT -- "$tmp/.SRCINFO" "$dest/.SRCINFO"
