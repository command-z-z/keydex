#!/usr/bin/env bash
# Verify Vim navigation, edits and refusal on a noneditable label in private Sway.
# Run after cargo build --locked. Requires Sway, grim, wtype, wl-clipboard, python-gobject and gtk4.
set -euo pipefail
cd "$(dirname "$0")/.."
exe="$(realpath "${1:-target/debug/keydex}")"
test -x "$exe"
runtime="$(mktemp -d)"
trap 'rm -rf --one-file-system -- "$runtime"' EXIT
export XDG_RUNTIME_DIR="$runtime" HOME="$runtime" XDG_CONFIG_HOME="$runtime/config" XDG_CACHE_HOME="$runtime/cache"
export WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1
export XDG_CURRENT_DESKTOP=sway GDK_BACKEND=wayland GTK_A11Y=atspi GSK_RENDERER=cairo GIO_USE_VFS=local
unset DISPLAY WAYLAND_DISPLAY WAYLAND_SOCKET SWAYSOCK HYPRLAND_INSTANCE_SIGNATURE AT_SPI_BUS_ADDRESS NO_AT_BRIDGE GTK_MODULES DBUS_SESSION_BUS_ADDRESS
printf 'output * mode 1024x768\ndefault_border none\nxwayland disable\n' > "$runtime/sway.conf"
# Give the test bus only the accessibility service. Avoid starting portals
# or mounting the host document portal in the disposable runtime directory.
mkdir -p "$runtime/data/dbus-1/services"
ln -s /usr/share/dbus-1/services/org.a11y.Bus.service "$runtime/data/dbus-1/services/"
sed "s|<standard_session_servicedirs />|<servicedir>$runtime/data/dbus-1/services</servicedir>|" \
    /usr/share/dbus-1/session.conf > "$runtime/bus.conf"
timeout 30s dbus-run-session --config-file="$runtime/bus.conf" -- bash -seu -- "$exe" <<'ISOLATED'
sway -c "$XDG_RUNTIME_DIR/sway.conf" 2>"$XDG_RUNTIME_DIR/sway.log" &
compositor=$!
trap 'kill "$compositor" 2>/dev/null || true' EXIT
for i in {1..50}; do
    socket=$(find "$XDG_RUNTIME_DIR" -type s -name 'wayland-*' -print -quit)
    [[ -n "$socket" ]] && break
    sleep .1
done
if [[ -z "$socket" ]]; then cat "$XDG_RUNTIME_DIR/sway.log"; exit 1; fi
export WAYLAND_DISPLAY="$socket"
export SWAYSOCK="$(find "$XDG_RUNTIME_DIR" -type s -name 'sway-ipc*.sock' -print -quit)"
[[ -S "$WAYLAND_DISPLAY" && -S "$SWAYSOCK" ]]
export AT_SPI_BUS_ADDRESS="$(gdbus call --session --dest org.a11y.Bus --object-path /org/a11y/bus --method org.a11y.Bus.GetAddress | cut -d"'" -f2)"
/usr/lib/at-spi2-registryd &
registry=$!
# Headless Sway has no physical keyboard. Keep one present for the whole run.
wtype -s 25000 &
keyboard=$!
trap 'kill "$keyboard" "$registry" "$compositor" 2>/dev/null || true' EXIT
python3 - "$1" <<'PY'
import json
import os
from pathlib import Path
import subprocess
import sys
import time
import gi
gi.require_version('Gtk', '4.0')
gi.require_version('Gdk', '4.0')
from gi.repository import Gdk, Gtk, GLib

# Exercise real screenshot acquisition but control OCR boxes so results stay
# deterministic across installed language models, font settings and DPI.
ocr = Path(os.environ["XDG_RUNTIME_DIR"]) / "tesseract"
ocr.write_text("""#!/bin/sh
cat >/dev/null
printf '%s\\n' "$TEST_TSV"
""")
ocr.chmod(0o755)

window = Gtk.Window()
box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=20)
window.set_child(box)
static = Gtk.Label(label="static")
box.append(static)
focus = Gtk.Button(label="Focus other widget")
box.append(focus)
entry = Gtk.Entry()
entry.set_text("hello")
box.append(entry)
activated = []
entry.connect("activate", lambda _: activated.append(True))
modifiers = []
mask = Gdk.ModifierType.SHIFT_MASK | Gdk.ModifierType.CONTROL_MASK | Gdk.ModifierType.ALT_MASK
click = Gtk.GestureClick(button=0)
click.set_propagation_phase(Gtk.PropagationPhase.CAPTURE)
click.connect("pressed", lambda c,*_: modifiers.append(int(c.get_current_event_state() & mask)))
window.add_controller(click)
window.present()

def pump(done, seconds=4):
    end = time.monotonic() + seconds
    while not done():
        assert time.monotonic() < end, "timeout"
        GLib.MainContext.default().iteration(False)
        time.sleep(.002)

def pause(seconds):
    end = time.monotonic() + seconds
    pump(lambda: time.monotonic() > end)

def run(keys, preview=False, editable=True, static_target=False, stale=False):
    text = entry.get_first_child()
    _, bounds = text.compute_bounds(window)
    left = text.compute_cursor_extents(0)[0]
    value = entry.get_text()
    right = text.compute_cursor_extents(len(value))[0]
    word = dict(x=int(bounds.get_x() + left.get_x()), y=int(bounds.get_y() + left.get_y()),
                width=max(1,int(right.get_x() - left.get_x())), height=int(left.get_height()), text=value)
    if static_target:
        word = dict(x=500, y=2, width=30, height=10, text="static")
    if stale:
        word["text"] = "hxxxx"  # Same length and leading letter as hello.
    env = os.environ.copy()
    env["PATH"] = f'{ocr.parent}:{env["PATH"]}'
    env["TEST_TSV"] = ("level\tpage_num\theader\n5\t1\t1\t1\t1\t1\t"
        + "{x}\t{y}\t{width}\t{height}\t98\t{text}".format(**word))
    cmd=[sys.argv[1],"vim"]
    if editable:
        cmd.append("--edit")
    if preview:
        cmd.append("--dry-run")
    with subprocess.Popen(cmd, env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True) as proc:
        pause(.32)
        assert proc.poll() is None, proc.stderr.read()
        sequence = []
        for key in keys:
            if key == "ctrl+r":
                sequence.extend(["-M","ctrl","-k","r","-s","90","-m","ctrl"])
            else:
                sequence.extend(["-k",key])
        subprocess.run(["wtype", *sequence],check=True)
        pump(lambda: proc.poll() is not None)
        pause(.08)
        out, err = proc.communicate()
        if static_target:
            assert proc.returncode and "editable" in err, err
        elif stale:
            assert proc.returncode and "match" in err, err
        else:
            assert proc.returncode == 0, err
        return out.strip()

pump(window.is_active)
pause(.2)
assert run(["slash","e","Return","v","l","y"],preview=True,editable=False)=="el"
assert json.loads(run(["x"],preview=True))["edit"]["count"] == 1
run(["x"], static_target=True)
run(["x"], stale=True)
assert entry.get_text()=="hello"
focus.grab_focus()
pause(.05)
run(["c","i","w","o","k","Return"])
assert entry.get_text()=="ok", entry.get_text()
run(["r","a"])
assert entry.get_text()=="ak",entry.get_text()
run(["i","b","Return"])
assert entry.get_text()=="bak",entry.get_text()
run(["x"])
assert entry.get_text()=="ak",entry.get_text()
run(["u"])
assert entry.get_text()=="bak",entry.get_text()
run(["ctrl+r"])
assert entry.get_text()=="ak",entry.get_text()
run(["u"])
assert entry.get_text()=="bak",entry.get_text()
subprocess.run(["wl-copy","--type","text/plain"],input=b"t",check=True,stderr=subprocess.DEVNULL)
run(["p"])
assert entry.get_text()=="btak",entry.get_text()
run(["d","d"])
assert entry.get_text()=="",entry.get_text()
assert not activated
assert modifiers and not any(modifiers), modifiers
print("Vim: search, stale/noneditable refusal, GTK ciw/r/i/x/undo/redo/p/dd, no leaked modifiers or Return")
PY
ISOLATED
