<div align="center">

# Keydex

**Click a button, drag a selection, or copy text without reaching for the mouse.**

[![Stable release](https://img.shields.io/badge/release-v2.0.0-23516d?style=flat-square)](https://github.com/command-z-z/keydex/releases/tag/v2.0.0)
[![Arch Linux](https://img.shields.io/badge/AUR-keydex--wayland--bin-1793d1?style=flat-square)](https://aur.archlinux.org/packages/keydex-wayland-bin)
[![License](https://img.shields.io/badge/license-MIT-237759?style=flat-square)](LICENSE)

English · [简体中文](README.zh-CN.md) · [Install](#install) · [Shortcuts](#shortcuts) · [Configuration](#configuration)

</div>

Keydex brings keyboard navigation to **Hyprland and Sway** on Linux Wayland. With the example bindings, press <kbd>Super</kbd> + <kbd>I</kbd>, release both keys, then type the label next to a button to click it.

![The Keydex Hints overlay shows twenty letter labels on a calculator](docs/hints.png)

In this example, type `g` to click **7** or `k` then `s` to click **4**. You don't need Shift. For a closer look before clicking, press <kbd>Super</kbd> + <kbd>.</kbd>, type a label, adjust with the arrow keys and press Enter.

## Five modes

**Hints** looks for controls in the focused window through AT-SPI. Press `/` to search by name, pinyin or initials. For example, `sz` finds 设置. Local OCR and contour detection can help find text and icons in custom interfaces. On a canvas or a remote desktop, use a grid or bisect the screen.

| Grid | Recursive Grid |
| :---: | :---: |
| [![A grid over the notes window with Save in cell JK](docs/grid.png)](docs/grid.png) | [![A nine-cell overlay on the same notes window](docs/recursive-grid.png)](docs/recursive-grid.png) |
| Type `j k` to choose the large cell over Save, then `k` for the bottom center. | Use `r t y`, `f g h` and `v b n` to narrow the selection one level at a time. |
| **Bisect** | **Vim** |
| [![Bisect centers the crosshair on Save](docs/bisect.png)](docs/bisect.png) | [![Vim selects a line in the notes window](docs/vim.png)](docs/vim.png) |
| Keep half with `h j k l` or a quadrant with `y u b n`. Press Enter to confirm. | Find a word with `/`, start a selection with `v`, move with `hjkl` and copy with `y`. |

## Install

**[Keydex v2.0.0](CHANGELOG.md)** is the stable release. The binary targets Linux x86_64 with glibc 2.39 or newer. Keydex uses `hyprctl` or `swaymsg` and requires layer-shell and the virtual pointer protocol.

### Arch Linux

```sh
paru -S keydex-wayland-bin
```

Alternatively, use `yay -S keydex-wayland-bin`. Check the [AUR package name](https://aur.archlinux.org/packages/keydex-wayland-bin) carefully. The unrelated `keydex-bin` password manager also installs a command named `keydex`.

With `git` and `base-devel` installed, you can also fetch the recipe directly. This works even while a new package is waiting to appear in search results.

```sh
git clone https://aur.archlinux.org/keydex-wayland-bin.git &&
cd keydex-wayland-bin &&
makepkg -si
```

The AUR package installs `/usr/bin/keydex`. To enable the example reading mode and English and Chinese OCR settings, run `keydex config init` once on a fresh installation. If you already have a config, skip the first command. It refuses to overwrite existing files.

```sh
keydex config init
keydex config check
```

<details>
<summary>GitHub binaries and building from source</summary>

Download the binary and checksums from [GitHub Releases](https://github.com/command-z-z/keydex/releases/tag/v2.0.0) in an empty directory.

```sh
base=https://github.com/command-z-z/keydex/releases/download/v2.0.0
curl -fLO "$base/keydex-2.0.0-linux-x86_64.tar.gz" &&
curl -fLO "$base/SHA256SUMS" &&
sha256sum --check --ignore-missing SHA256SUMS &&
tar -xzf keydex-2.0.0-linux-x86_64.tar.gz &&
cd keydex-2.0.0 &&
./install.sh
```

Add `~/.local/bin` to your PATH. The installer preserves existing settings. To restore the previous executable, run `./install.sh --rollback` from the extracted package and restore the corresponding configuration. Restart the user service after an upgrade or rollback.

To build from source, install Rust 1.92+, Cargo, pkg-config, a C toolchain and development libraries for Cairo, libxkbcommon, AT-SPI and GLib. Packaging also uses Python 3.

```sh
git clone --branch v2.0.0 https://github.com/command-z-z/keydex.git
cd keydex
cargo build --release --locked
./target/release/keydex doctor
```

</details>

| Optional feature | Arch Linux packages |
| --- | --- |
| Screenshots and contours | `grim` |
| OCR, including Vim mode | `grim`, `tesseract`, `tesseract-data-eng` and `tesseract-data-chi_sim` for Simplified Chinese |
| Copy and paste | `wl-clipboard` |
| Editing | `wtype` and an application that exposes editable text over AT-SPI |

## First run

```sh
keydex doctor
keydex grid --dry-run
```

Press `a a g` in sequence. The terminal prints coordinates without clicking. Esc cancels. Add the bindings you want to your compositor configuration. Installation leaves your shortcuts untouched.

- **Hyprland** users with a Lua configuration can copy bindings from [hyprland.lua](examples/hyprland.lua). Use `/usr/share/doc/keydex/examples/hyprland.lua` on Arch with the AUR package. That file points to `/usr/bin/keydex`. Run `hyprctl reload` and check `hyprctl configerrors`.
- **Sway** users can add `bindsym Mod4+i exec keydex toggle hints` and run `swaymsg reload`. Check for conflicts before adding other keys.
- **Optional daemon.** With the AUR package, run `systemctl --user enable --now keydex.service` in your graphical session. If needed, import `WAYLAND_DISPLAY` and `HYPRLAND_INSTANCE_SIGNATURE` (or `SWAYSOCK`) using `systemctl --user import-environment`, then restart the service. For a local install, first copy [keydex.service](examples/keydex.service) to `~/.config/systemd/user/` and run `systemctl --user daemon-reload`.

Switching from a local install to the AUR package? Check `type -a keydex` and `systemctl --user cat keydex.service`. Local files can take precedence over the system package.

## Shortcuts

These bindings match the [Hyprland example](examples/hyprland.lua). The example adds `toggle` before the mode. With the daemon running, press the same shortcut to close a mode or a different one to switch. The commands below also work independently.

| Shortcut | Use | Standalone command |
| --- | --- | --- |
| `Super+I` | Click a label | `keydex hints` |
| `Super+.` | Adjust a selection before clicking | `keydex hints --precise` |
| `Super+/` | Search by name, pinyin or initials | `keydex hints --search` |
| `Super+Ctrl+/` | Find both text and icons, then confirm | `keydex hints --strategy segment --precise` |
| `Super+Shift+S` | Keep picking targets until Esc | `keydex hints --repeat` |
| `Super+Shift+I` | Choose a grid cell | `keydex grid` |
| `Super+Alt+I` | Zoom into a region | `keydex recursive_grid` |
| `Super+Ctrl+I` | Bisect a region | `keydex bisect` |
| `Super+Shift+D` | Pick a start and end point to drag | `keydex grid --action drag` |
| `Super+Shift+B` | Pick two corners for a box selection | `keydex grid --action box_select` |
| `Super+O` | Scroll at the pointer with `j/k` | `keydex scroll` |
| `Super+Shift+V` | Select and copy text | `keydex vim` |
| `Super+Alt+V` | Edit once | `keydex vim --edit` |
| `Super+Ctrl+V` | Read the screen again after each edit | `keydex vim --edit --repeat` |
| `Super+P` | Move to the center of a monitor | `keydex monitor` |
| `Super+Shift+R` | Use the sample `[modes.read]` mapping | `keydex mode read` |

### Clicks and fine adjustment

Type a label to left-click. Hold Shift for a right-click, Ctrl for a middle-click, Alt for a double-click, or Space to move without clicking. Hold the key on the final letter, or on Enter when confirming a precise selection. Esc cancels before you release the modifier.

For a **Ctrl + left-click**, tap F2 before the label. F3 and F4 select Shift + left-click and Alt + left-click. Tap the same function key to clear the selection.

### Text

In Vim mode, search with `/` and Enter. Use `yiw` to copy a word or `yy` to copy a line. Ctrl + L reads the screen again. Ctrl + D and Ctrl + U scroll and refresh. OCR can misread visible text.

Editing is opt-in. Try `keydex vim --edit --dry-run` first. Change a word with `ciw` or preview a literal substitution on one line with `:s/cat/dog/g`. Enter commits the change. `x` and `dd` delete immediately. Editing stops if Keydex cannot verify the target text and required selection through AT-SPI. Focus, caret or selection may have moved.

## Configuration

Try these options for one session. The default bindings still work as before.

- `keydex hints --alternate-hands` alternates hands within each multi-letter label on QWERTY. Set `alternate_hands = true` in `[hints]` to keep it. Choose at least two different letters per hand.
- `keydex grid --no-subgrid --precise` takes two keys for the row and column, then lets you adjust the center with the arrow keys. Press Enter to click. Omit `--precise` to click on the second key. Set `subgrid = false` in `[grid]` to skip subdivision by default.
- To start with a 2×2 grid and zoom into a 3×3 grid, replace `keys` in `[recursive_grid]` with `levels = [["qw", "as"], ["rty", "fgh", "vbn"]]`. Keydex repeats the last layout. Backspace goes back one level.

The [sample TOML](examples/keydex.toml) uses `chi_sim+eng`. Without a config, OCR defaults to `eng`. Run `keydex config path` to locate the file, `keydex config check` to validate it and `keydex reload` to refresh a running daemon. Use a regular file you own, at most 1 MiB, with no group or other write access.

The detailed [command reference](docs/usage.md), [pointer guide](docs/pointer.md), [Vim guide](docs/vim.md), [daemon guide](docs/daemon.md) and [test results](docs/performance.md) are in Chinese. Please [report issues](https://github.com/command-z-z/keydex/issues) with your compositor, Keydex version and steps to reproduce.

Keydex is a Rust port of desktop navigation features from [Neru](https://github.com/y3owk1n/neru). It runs without Neru or Go. See the [MIT license](LICENSE) and [Neru copyright notice](LICENSE-NERU).
