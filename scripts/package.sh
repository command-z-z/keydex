#!/usr/bin/env bash
# Build a local release. No network uploads or VCS operations.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --release --locked --target-dir target
version=$(target/release/keydex --version | cut -d' ' -f2)
name="keydex-$version"
mkdir -p dist
dist=$(realpath dist)
work=$(mktemp -d)
trap 'rm -r --one-file-system -- "$work"' EXIT
mkdir "$work/$name"
install -m755 target/release/keydex "$work/$name/keydex"
install -m755 scripts/install.sh "$work/$name/install.sh"
cp -R docs examples README.md LICENSE-NERU CHANGELOG.md "$work/$name/"
(
    cd "$work/$name"
    find . -type f ! -name SHA256SUMS -print0 | LC_ALL=C sort -z | xargs -0 sha256sum > SHA256SUMS
)
tar_options=(--sort=name --mtime="@${SOURCE_DATE_EPOCH:-0}" --owner=0 --group=0 --numeric-owner)
binary="$name-linux-$(uname -m).tar.gz"
source_archive="$name-source.tar.gz"
tar "${tar_options[@]}" -C "$work" -cf - "$name" | gzip -n > "$dist/$binary"
tar "${tar_options[@]}" --transform="s|^|$name/|" -cf - .gitignore Cargo.toml Cargo.lock src tests scripts docs examples README.md LICENSE-NERU CHANGELOG.md | gzip -n > "$dist/$source_archive"
(cd "$dist"; sha256sum "$binary" "$source_archive" > SHA256SUMS; sha256sum -c SHA256SUMS)
