#!/usr/bin/env bash
# Check actual pressed, moved and released events in an isolated Sway and GTK client.
# Run after cargo build --locked. Requires Sway, wtype, python-gobject and gtk4.
set -euo pipefail
cd "$(dirname "$0")/.."
exe="$(realpath "${1:-target/debug/keydex}")"
test -x "$exe"
runtime="$(mktemp -d)"
trap 'rm -rf --one-file-system -- "$runtime"' EXIT
export XDG_RUNTIME_DIR="$runtime" HOME="$runtime" XDG_CONFIG_HOME="$runtime/config" XDG_CACHE_HOME="$runtime/cache"
export WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1
export XDG_CURRENT_DESKTOP=sway GDK_BACKEND=wayland GTK_A11Y=none GSK_RENDERER=cairo GIO_USE_VFS=local
unset DISPLAY WAYLAND_DISPLAY WAYLAND_SOCKET SWAYSOCK HYPRLAND_INSTANCE_SIGNATURE AT_SPI_BUS_ADDRESS NO_AT_BRIDGE GTK_MODULES DBUS_SESSION_BUS_ADDRESS
printf 'output * mode 1024x768\ndefault_border none\nxwayland disable\n' > "$runtime/sway.conf"
# Do not autostart portals on the private test bus.
sed 's|<standard_session_servicedirs />||' /usr/share/dbus-1/session.conf > "$runtime/bus.conf"
timeout 30s dbus-run-session --config-file="$runtime/bus.conf" -- bash -seu -- "$exe" <<'ISOLATED'
sway -c "$XDG_RUNTIME_DIR/sway.conf" 2>"$XDG_RUNTIME_DIR/sway.log" &
compositor=$!
trap 'kill "$compositor" 2>/dev/null || true; wait "$compositor" 2>/dev/null || true' EXIT
for i in {1..50}; do
    socket=$(find "$XDG_RUNTIME_DIR" -type s -name 'wayland-*' -print -quit)
    [[ -n "$socket" ]] && break
    sleep .1
done
if [[ -z "$socket" ]]; then cat "$XDG_RUNTIME_DIR/sway.log"; exit 1; fi
export WAYLAND_DISPLAY="$socket"
export SWAYSOCK="$(find "$XDG_RUNTIME_DIR" -type s -name 'sway-ipc*.sock' -print -quit)"
[[ -S "$WAYLAND_DISPLAY" && -S "$SWAYSOCK" ]]
wtype -s 25000 &
keyboard=$!
trap 'kill "$keyboard" "$compositor" 2>/dev/null || true; wait "$compositor" 2>/dev/null || true' EXIT
python3 - "$1" <<'PY'
import json
import subprocess
import sys
import time
import gi
from pathlib import Path
gi.require_version('Gtk', '4.0')
gi.require_version('Gdk', '4.0')
from gi.repository import Gdk, Gtk, GLib

window = Gtk.Window()
buttons, motion = [], []
mods = Gdk.ModifierType
mask = mods.SHIFT_MASK | mods.CONTROL_MASK | mods.ALT_MASK
click = Gtk.GestureClick(button=0)
for signal in ("pressed", "released"):
    def record(c, n, x, y, signal=signal):
        buttons.append((signal, c.get_current_button(), n, round(x), round(y),
                        int(c.get_current_event_state() & mask)))
    click.connect(signal, record)
window.add_controller(click)
movement = Gtk.EventControllerMotion()
movement.connect("motion", lambda m, x, y: motion.append(
    (round(x), round(y), int(m.get_current_event_state()))))
window.add_controller(movement)
wheel = []
scroll = Gtk.EventControllerScroll.new(Gtk.EventControllerScrollFlags.BOTH_AXES)
scroll.connect("scroll", lambda _, dx, dy: wheel.append((dx, dy)) or True)
window.add_controller(scroll)
window.present()

def until(condition, seconds=4):
    timeout = time.monotonic() + seconds
    while not condition():
        assert time.monotonic() < timeout, "timed out waiting for input"
        GLib.MainContext.default().iteration(False)
        time.sleep(.001)

until(window.is_active)
data = json.dumps({"hints": [
    {"x": 180, "y": 290, "width": 40, "height": 20},
    {"x": 780, "y": 490, "width": 40, "height": 20}
]})

def run(action, keys):
    buttons.clear()
    motion.clear()
    args = [sys.argv[1], "hints", "--targets", data, "--action", action, "--smooth-ms", "150"]
    with subprocess.Popen(args) as process:
        start = time.monotonic()
        until(lambda: process.poll() is not None or time.monotonic() - start > .35)
        assert process.poll() is None, args
        subprocess.run(["wtype", *[a for key in keys for a in ("-k", key)]], check=True)
        until(lambda: process.poll() is not None)
        assert process.returncode == 0, args
    window.get_display().sync()
    while GLib.MainContext.default().pending():
        GLib.MainContext.default().iteration(False)

# Alternate the target so GTK never counts separate invocations as part of
# one multi-click sequence, regardless of the configured double-click delay.
for action, modifier, count, label in [
    ("triple_click", 0, 3, "s"),
    ("ctrl_click", mods.CONTROL_MASK, 1, "a"),
    ("shift_click", mods.SHIFT_MASK, 1, "s"),
    ("alt_click", mods.ALT_MASK, 1, "a"),
    ("left_click", 0, 1, "s"),
]:
    run(action, [label])
    x, y = (200, 300) if label == "a" else (800, 500)
    assert buttons == [
        (event, 1, i + 1, x, y, int(modifier))
        for i in range(count) for event in ("pressed", "released")
    ], (action, buttons)

for action, button, held in [
    ("drag", 1, mods.BUTTON1_MASK), ("drag_right", 3, mods.BUTTON3_MASK),
    ("drag_middle", 2, mods.BUTTON2_MASK), ("box_select", 1, mods.BUTTON1_MASK)
]:
    run(action, ["a", "s"])
    assert len(buttons) == 2, (action, buttons)
    assert buttons[0][:2] == ("pressed", button) and buttons[0][3:] == (200, 300, 0), buttons
    assert buttons[1][:2] == ("released", button) and buttons[1][3:] == (800, 500, 0), buttons
    assert any(200 < x < 800 and 300 < y < 500 and state & held for x, y, state in motion), motion

run("drag", ["a", "Escape"])
assert not buttons, buttons

# GDK reports wheel steps for a discrete source, surface units for continuous
# motion. Pump before exiting so GTK can dispatch all the coalesced frames.
for smooth in (False, True):
    config = Path.home() / "scroll.toml"
    config.write_text("[scroll]\nsmooth = " + str(smooth).lower() + "\n")
    config.chmod(0o600)
    with subprocess.Popen([sys.argv[1], "scroll", "--config", str(config)]) as process:
        start = time.monotonic()
        until(lambda: time.monotonic() - start > .35)
        assert process.poll() is None
        for key, dx, dy in [("j", 0, 1), ("h", -1, 0), ("u", 0, -6)]:
            wheel.clear()
            subprocess.run(["wtype", "-k", key], check=True)
            start = time.monotonic()
            until(lambda: time.monotonic() - start > .20)
            scale = 15 if smooth else 1
            assert sum(x for x, _ in wheel) == dx * scale, (smooth, key, wheel)
            assert sum(y for _, y in wheel) == dy * scale, (smooth, key, wheel)
            assert (len(wheel) > 1) == smooth, (smooth, key, wheel)
        subprocess.run(["wtype", "-k", "Escape"], check=True)
        until(lambda: process.poll() is not None)
        assert process.returncode == 0
print("GTK verified triple click, native Ctrl/Shift/Alt clicks, all drag buttons, box select, cancellation and smooth scrolling.")
PY
ISOLATED
