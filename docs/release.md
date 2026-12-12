# Publishing a stable Keydex release

Build on Arch Linux x86_64. Start from a clean checkout with the stable version in `Cargo.toml`, `Cargo.lock`, both READMEs and the changelog. Review dependency notices, test the [isolated Wayland sessions](porting.md) and check that the version is newer than the AUR version. Keep release credentials outside the checkout.

## Local checks

```sh
set -eu
version=$(awk -F'"' '/^version = / {print $2; exit}' Cargo.toml)
tag=v$version
bin=keydex-$version-linux-x86_64.tar.gz
src=keydex-$version-source.tar.gz
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
python3 tests/readme.py
scripts/package.sh
exe=target/release/keydex
tests/config-files.sh "$exe"
tests/daemon-smoke.sh "$exe"
python3 tests/detection.py "$exe"
tests/install-smoke.sh "dist/$bin"
tests/aur-smoke.sh
scripts/prepare-aur.sh dist dist/recipe
(cd dist && sha256sum -c SHA256SUMS)
```

The packaging script creates a binary archive, source archive and checksum list. For a reproducibility check, unpack the source archive into a fresh directory, run `scripts/package.sh` there with the same toolchain and compare both checksum lists. Run `scripts/prepare-aur.sh` as a regular user with `makepkg`. It checks the binary against the local checksum list, then generates `PKGBUILD` and `.SRCINFO` without publishing anything.

## GitHub

Review the commit and release notes. With the release commit on `main`, tag it once. The commands below publish the tag, release and archives.

```sh
test -z "$(git status --porcelain)"
test "$(git branch --show-current)" = main
git tag -a "$tag" -m "Keydex $version"
git push --atomic origin main "refs/tags/$tag"
sed -n '5,/^# Keydex /{ /^# Keydex /!p; }' CHANGELOG.md > dist/notes.md
gh release create "$tag" --verify-tag --latest --title "Keydex $version" \
  --notes-file dist/notes.md "dist/$bin" "dist/$src" dist/SHA256SUMS
```

## Verify downloads and update the AUR

Use a fresh directory and the public URLs. Compare the public checksum list to the one created locally before building the Arch package. Keep the AUR Git checkout separate from the source repository.

```sh
check=$(mktemp -d)
for file in "$bin" "$src" SHA256SUMS; do
    curl -fLsS --retry 3 "https://github.com/command-z-z/keydex/releases/download/$tag/$file" -o "$check/$file"
done
cmp dist/SHA256SUMS "$check/SHA256SUMS"
(cd "$check" && sha256sum -c SHA256SUMS)
git clone ssh://aur@aur.archlinux.org/keydex-wayland-bin.git "$check/aur"
scripts/prepare-aur.sh "$check" "$check/aur"
(cd "$check/aur" && makepkg --cleanbuild --clean)
git -C "$check/aur" diff --check
git -C "$check/aur" diff
```

Inspect the package contents with `bsdtar`. Compare `usr/bin/keydex` with the release executable, check the service and Lua paths, and run `keydex --version`. After review, publish only the two recipe files.

```sh
git -C "$check/aur" add PKGBUILD .SRCINFO
git -C "$check/aur" commit -m "Package Keydex Wayland $version"
git -C "$check/aur" push origin master
```

Check the [public package page](https://aur.archlinux.org/packages/keydex-wayland-bin) and verify the public Git checkout matches. AUR helpers may cache a previous version.
