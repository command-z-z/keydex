#!/usr/bin/env bash
# Build a local release. No network uploads or VCS operations.
set -euo pipefail
cd "$(dirname "$0")/.."
# Do not publish the builder's home or checkout path in Rust panic messages.
if [[ -z ${CARGO_ENCODED_RUSTFLAGS:-} && -n ${RUSTFLAGS:-} ]]; then
    read -ra flags <<< "$RUSTFLAGS"
    CARGO_ENCODED_RUSTFLAGS=$(IFS=$'\x1f'; echo "${flags[*]}")
fi
separator=$'\x1f'
export CARGO_ENCODED_RUSTFLAGS="${CARGO_ENCODED_RUSTFLAGS:+$CARGO_ENCODED_RUSTFLAGS$separator}--remap-path-prefix=$HOME=/build${separator}--remap-path-prefix=$PWD=/src/keydex"
cargo build --release --locked --target-dir target
if LC_ALL=C grep -aFq -e "$PWD/" -e "$HOME/" target/release/keydex; then
    echo "Local build paths found in the binary" >&2
    exit 1
fi
version=$(target/release/keydex --version | cut -d' ' -f2)
name="keydex-$version"
mkdir -p dist
dist=$(realpath dist)
work=$(mktemp -d)
trap 'rm -r --one-file-system -- "$work"' EXIT
mkdir "$work/$name"
install -m755 target/release/keydex "$work/$name/keydex"
python3 scripts/notices.py > "$work/$name/THIRD-PARTY-NOTICES"
install -m755 scripts/install.sh "$work/$name/install.sh"
cp -R docs examples README.md README.zh-CN.md LICENSE LICENSE-NERU CHANGELOG.md "$work/$name/"
(
    cd "$work/$name"
    find . -type f ! -name SHA256SUMS -print0 | LC_ALL=C sort -z | xargs -0 sha256sum > SHA256SUMS
)
tar_options=(--sort=name --mtime="@${SOURCE_DATE_EPOCH:-0}" --owner=0 --group=0 --numeric-owner)
binary="$name-linux-$(uname -m).tar.gz"
source_archive="$name-source.tar.gz"
tar "${tar_options[@]}" -C "$work" -cf - "$name" | gzip -n > "$dist/$binary"
tar "${tar_options[@]}" --transform="s|^|$name/|" -cf - .gitignore Cargo.toml Cargo.lock src tests scripts docs examples README.md README.zh-CN.md LICENSE LICENSE-NERU CHANGELOG.md | gzip -n > "$dist/$source_archive"
(cd "$dist"; sha256sum "$binary" "$source_archive" > SHA256SUMS; sha256sum -c SHA256SUMS)
