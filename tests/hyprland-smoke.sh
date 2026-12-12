#!/usr/bin/env bash
# Run the shipped Lua hotkeys against the daemon in nested Hyprland.
# Run after cargo build --locked. Requires labwc, Hyprland, wtype, gtk4, python-gobject, grim, Tesseract eng and dbus.
set -euo pipefail
cd "$(dirname "$0")/.."
exe="$(realpath "${1:-target/debug/keydex}")"
test -x "$exe"
runtime="$(mktemp -d)"
trap 'rm -rf --one-file-system -- "$runtime"' EXIT
export XDG_RUNTIME_DIR="$runtime" HOME="$runtime" XDG_CONFIG_HOME="$runtime/config" XDG_CACHE_HOME="$runtime/cache"
export WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1
export XDG_CURRENT_DESKTOP=labwc
unset DISPLAY WAYLAND_DISPLAY WAYLAND_SOCKET SWAYSOCK HYPRLAND_INSTANCE_SIGNATURE AT_SPI_BUS_ADDRESS NO_AT_BRIDGE GTK_MODULES DBUS_SESSION_BUS_ADDRESS
install -Dm755 "$exe" "$HOME/.local/bin/keydex"
install -Dm600 examples/keydex.toml "$XDG_CONFIG_HOME/keydex/config.toml"
sed -i 's/chi_sim+eng/eng/g' "$XDG_CONFIG_HOME/keydex/config.toml"
cp examples/hyprland.lua "$runtime/binds.lua"
# Do not autostart portals on the private test bus.
sed 's|<standard_session_servicedirs />||' /usr/share/dbus-1/session.conf > "$runtime/bus.conf"
timeout 30s dbus-run-session --config-file="$runtime/bus.conf" -- bash -seu -- "$exe" <<'ISOLATED'
export WLR_BACKENDS=headless WLR_RENDERER=gles2 WLR_RENDER_DRM_DEVICE="${WLR_RENDER_DRM_DEVICE:-/dev/dri/renderD128}" WLR_RENDERER_ALLOW_SOFTWARE=1 WLR_LIBINPUT_NO_DEVICES=1 XDG_CONFIG_DIRS="$XDG_RUNTIME_DIR" XDG_CURRENT_DESKTOP=labwc
labwc -C "$XDG_RUNTIME_DIR" > "$XDG_RUNTIME_DIR/labwc.log" 2>&1 &
outer=$!
trap 'kill "$outer" 2>/dev/null || true' EXIT
for n in {1..50}; do
    socket=$(find "$XDG_RUNTIME_DIR" -type s -name 'wayland-*' -print -quit)
    [[ -n "$socket" ]] && break
    sleep .1
done
if [[ -z "$socket" ]]; then cat "$XDG_RUNTIME_DIR/labwc.log"; exit 1; fi
[[ -S "$socket" && "$socket" = "$XDG_RUNTIME_DIR"/wayland-* ]]
export WAYLAND_DISPLAY="${socket##*/}"
wtype -s 24000 &
firstKeyboard=$!
trap 'kill "$outer" "$firstKeyboard" 2>/dev/null || true' EXIT
cat >"$XDG_RUNTIME_DIR/hyprland.lua" <<'LUA'
hl.monitor({ output = "", mode = "preferred", position = "auto", scale = 1 })
-- wtype supplies a virtual keymap whose keycodes do not match real hardware.
hl.config({input={resolve_binds_by_sym=true},general={gaps_in=0,gaps_out=0,border_size=0}, animations={enabled=false},ecosystem={no_donation_nag=true,no_update_news=true}, misc={disable_hyprland_logo=true,disable_splash_rendering=true}})
LUA
cat "$XDG_RUNTIME_DIR/binds.lua" >> "$XDG_RUNTIME_DIR/hyprland.lua"
Hyprland -c "$XDG_RUNTIME_DIR/hyprland.lua" >"$XDG_RUNTIME_DIR/hypr.log" 2>&1 &
compositor=$!
trap 'kill "$compositor" "$outer" "$firstKeyboard" 2>/dev/null || true' EXIT
for n in {1..70}; do
    nested=$(find "$XDG_RUNTIME_DIR" -type s -name 'wayland-*' '!' -path "$socket" -print -quit)
    command=$(find "$XDG_RUNTIME_DIR" -type s -name '.socket.sock' -print -quit)
    [[ -n "$command" && -n "$nested" ]] && break
    sleep .1
done
if [[ -z "$nested" || -z "$command" ]]; then tail -28 "$XDG_RUNTIME_DIR/hypr.log"; exit 1; fi
[[ -S "$nested" && -S "$command" && "$nested" = "$XDG_RUNTIME_DIR"/wayland-* && "$command" = "$XDG_RUNTIME_DIR"/hypr/*/.socket.sock ]]
export WAYLAND_DISPLAY="${nested##*/}" HYPRLAND_INSTANCE_SIGNATURE="$(basename "$(dirname "$command")")" XDG_CURRENT_DESKTOP=Hyprland
sleep .35
hyprctl -j monitors | python3 -c 'import json,sys; m=json.load(sys.stdin); print([(x["name"],x["width"],x["height"]) for x in m]); assert len(m)==1 and m[0]["name"].startswith("WAYLAND")'
[[ -z "$(hyprctl configerrors)" ]]
wtype -s 24000 &
keyboard=$!
trap 'kill "$keyboard" "$compositor" "$outer" "$firstKeyboard" 2>/dev/null || true' EXIT
# Only render and interact with a known window on the private compositor.
export GDK_BACKEND=wayland GTK_A11Y=none GSK_RENDERER=cairo GIO_USE_VFS=local
python3 - <<'WINDOW' &
import gi
gi.require_version("Gtk", "4.0")
from gi.repository import Gtk, GLib
window = Gtk.Window(title="Keydex test")
label = Gtk.Label()
label.set_markup('<span font_desc="DejaVu Sans 40">keyboard</span>')
window.set_child(label)
window.present()
GLib.MainLoop().run()
WINDOW
app=$!
bin="$HOME/.local/bin/keydex"
"$bin" daemon &
daemon=$!
trap 'kill "$daemon" "$app" "$keyboard" "$compositor" "$outer" "$firstKeyboard" 2>/dev/null || true' EXIT
python3 - "$bin" <<'PY'
import json
import subprocess
import sys
import time

def read(*args):
    return json.loads(subprocess.check_output(args, timeout=2))

def status():
    return read(sys.argv[1], "status")

def until(check):
    limit = time.monotonic() + 3
    while not check():
        assert time.monotonic() < limit, status()
        time.sleep(.03)

until(lambda: status()["running"])
assert "point_read" in status()["macros"]
keys = [b for b in read("hyprctl", "-j", "binds") if b["description"].startswith("Keydex ")]
bindings = {(b["modmask"], b["key"].lower()) for b in keys}
assert len(keys) == len(bindings) == 16, bindings
assert {(64,"period"), (68,"slash"), (68,"v")} <= bindings, bindings
until(lambda: read("hyprctl","-j","activewindow").get("title") == "Keydex test")
time.sleep(.3)
words = read(sys.argv[1],"vim","--capture-scope","window","--dump")["words"]
assert "keyboard" in [w["text"].lower() for w in words], words
for key, mode in [("i", "grid"), ("d", "grid"), ("b", "grid"), ("r", "mode")]:
    chord = ["-M", "logo", "-M", "shift", "-s", "80", "-k", key, "-s", "80", "-m", "shift", "-m", "logo"]
    subprocess.run(["wtype", *chord], check=True)
    until(lambda: status()["mode"] == mode)
    until(lambda: "keydex" in json.dumps(read("hyprctl", "-j", "layers")))
    subprocess.run(["wtype", *(chord if key == "i" else ["-k", "Escape"])], check=True)
    until(lambda: status()["mode"] is None)
for key, mode in [("period", "hints"), ("slash", "hints"), ("v", "vim")]:
    ctrl = key != "period"
    chord = ["-M", "logo", *(["-M","ctrl"] if ctrl else []), "-s", "80", "-k", key,
             "-s", "80", *(["-m","ctrl"] if ctrl else []), "-m", "logo"]
    subprocess.run(["wtype", *chord], check=True)
    until(lambda: status()["mode"] == mode)
    until(lambda: "keydex" in json.dumps(read("hyprctl", "-j", "layers")))
    time.sleep(.6)
    assert status()["mode"] == mode, status()
    subprocess.run(["wtype", "-k", "Escape"], check=True)
    until(lambda: status()["mode"] is None)
print("Hyprland loaded 16 bindings. Window OCR, grid, drag, box select, read, precise hints, segmentation and live Vim passed.")
PY
"$bin" stop
wait "$daemon"
ISOLATED
