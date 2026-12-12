#!/usr/bin/env bash
# End-to-end wheel, clipboard, custom command and monitor checks.
# Requires Sway, wtype, python-gobject, GTK 4, D-Bus and wl-clipboard.
# With grim and the Tesseract eng model, also read a real GTK label.
set -euo pipefail
umask 077
cd "$(dirname "$0")/.."
exe="$(realpath "${1:-target/debug/keydex}")"
test -x "$exe"
runtime="$(mktemp -d)"
trap 'rm -rf --one-file-system -- "$runtime"' EXIT
export XDG_RUNTIME_DIR="$runtime" HOME="$runtime" XDG_CONFIG_HOME="$runtime/config" XDG_CACHE_HOME="$runtime/cache"
export WLR_BACKENDS=headless WLR_HEADLESS_OUTPUTS=2 WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1
export XDG_CURRENT_DESKTOP=sway GDK_BACKEND=wayland GTK_A11Y=none GSK_RENDERER=cairo GIO_USE_VFS=local
unset DISPLAY WAYLAND_DISPLAY WAYLAND_SOCKET SWAYSOCK HYPRLAND_INSTANCE_SIGNATURE AT_SPI_BUS_ADDRESS GTK_MODULES DBUS_SESSION_BUS_ADDRESS
cat > "$runtime/sway.conf" <<'CONF'
output HEADLESS-1 mode 1024x768 pos 0 0
output HEADLESS-2 mode 800x600 pos 1024 0
default_border none
xwayland disable
CONF
# No host session services or portals in this bus.
sed '/<standard_session_servicedirs \/>/d' /usr/share/dbus-1/session.conf > "$runtime/bus.conf"
timeout 45s dbus-run-session --config-file="$runtime/bus.conf" -- bash -seu -- "$exe" <<'ISOLATED'
sway -c "$XDG_RUNTIME_DIR/sway.conf" 2>"$XDG_RUNTIME_DIR/sway.log" &
compositor=$!
trap 'kill "$compositor" 2>/dev/null || true; wait "$compositor" 2>/dev/null || true' EXIT
for i in {1..50}; do
    WAYLAND_DISPLAY=$(find "$XDG_RUNTIME_DIR" -type s -name 'wayland-*' -print -quit)
    SWAYSOCK=$(find "$XDG_RUNTIME_DIR" -type s -name 'sway-ipc*.sock' -print -quit)
    [[ -S "$WAYLAND_DISPLAY" && -S "$SWAYSOCK" ]] && break
    sleep .1
done
if [[ ! -S "$WAYLAND_DISPLAY" || ! -S "$SWAYSOCK" ]]; then cat "$XDG_RUNTIME_DIR/sway.log"; exit 1; fi
export WAYLAND_DISPLAY SWAYSOCK
# Keep a keyboard available while individual wtype senders come and go.
wtype -s 40000 &
keyboard=$!
trap 'kill "$keyboard" "$compositor" 2>/dev/null || true; wait "$compositor" 2>/dev/null || true' EXIT
python3 - "$1" <<'PY'
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import time
import gi
gi.require_version('Gtk', '4.0')
from gi.repository import Gtk, GLib

def pump(done, seconds=4):
    end = time.monotonic() + seconds
    while not done():
        assert time.monotonic() < end, "timed out waiting for test action"
        GLib.MainContext.default().iteration(False)
        time.sleep(.002)

def run(*args, keys, delay=.35, hold=None):
    proc = subprocess.Popen([sys.argv[1], *args], stdout=subprocess.PIPE, text=True)
    try:
        start = time.monotonic()
        pump(lambda: proc.poll() is not None or time.monotonic() - start > delay)
        assert proc.poll() is None, args
        sequence = [item for key in keys for item in ("-k", key, "-s", "50")]
        if hold:
            sequence = ["-P", hold, "-s", "1100", "-p", hold, "-s", "100", *sequence]
        # Dispatch wheel events while the virtual pointer is still alive.
        with subprocess.Popen(["wtype", *sequence]) as sender:
            pump(lambda: sender.poll() is not None)
            assert sender.returncode == 0
        pump(lambda: proc.poll() is not None)
        assert proc.returncode == 0, args
        window.get_display().sync()
        while GLib.MainContext.default().pending():
            GLib.MainContext.default().iteration(False)
        return proc.stdout.read().strip()
    finally:
        if proc.poll() is None:
            proc.kill()
        proc.wait()

positions, clicks, wheel = [], [], []
def observer(output):
    subprocess.run(["swaymsg", "-q", "focus", "output", "HEADLESS-" + str(output)], check=True)
    window = Gtk.Window()
    label = Gtk.Label(can_target=False)
    label.set_markup('<span font_desc="DejaVu Sans 40">keyboard</span>')
    window.set_child(label)
    motion = Gtk.EventControllerMotion()
    for event in ("enter", "motion"):
        motion.connect(event, lambda _, x, y: positions.append((output, round(x), round(y))))
    window.add_controller(motion)
    click = Gtk.GestureClick(button=0)
    click.connect("pressed", lambda gesture, _, x, y: clicks.append((output, gesture.get_current_button())))
    window.add_controller(click)
    scroll = Gtk.EventControllerScroll.new(Gtk.EventControllerScrollFlags.BOTH_AXES)
    scroll.connect("scroll", lambda _, dx, dy: wheel.append((dx, dy)) or True)
    window.add_controller(scroll)
    window.present()
    pump(window.is_active)
    return window

second, window = observer(2), observer(1)
# Move into the first application's content before scrolling.
run("grid", "--action", "move_mouse", keys="aag")
assert positions[-1] == (1, 56, 42), positions
if shutil.which("grim"):
    # While OCR is running the overlay must consume Esc and reap the helper.
    fake = Path.home() / "tesseract"
    fake.write_text("#!/bin/sh\necho $$ > \"$HOME/ocr.pid\"\ncat >/dev/null\nexec sleep 3\n")
    fake.chmod(0o700)
    path = os.environ["PATH"]
    os.environ["PATH"] = str(Path.home()) + ":" + path
    begin = time.monotonic()
    try:
        assert run("vim", "--dry-run", keys=["Escape"]) == ""
        assert run("hints", "--strategy", "vision", "--search", "--dry-run", keys=["s","z","Escape"]) == ""
    finally:
        os.environ["PATH"] = path
    assert time.monotonic() - begin < 2
    pid = int((Path.home() / "ocr.pid").read_text())
    assert not Path(f"/proc/{pid}").exists(), "did not reap OCR on cancel"

if (shutil.which("grim") and shutil.which("tesseract") and
        "eng" in subprocess.check_output(["tesseract", "--list-langs"], text=True).splitlines()):
    words = json.loads(subprocess.check_output([sys.argv[1], "vim", "--lang", "eng", "--dump"]))["words"]
    assert any(w["text"].lower() == "keyboard" and
               w["x"] <= 512 < w["x"] + w["width"] and
               w["y"] <= 384 < w["y"] + w["height"] for w in words), words
    assert run("vim", "--lang", "eng", "--dry-run", keys="yy", delay=1.5).lower() == "keyboard"
    center = run("hints", "--strategy", "vision", "--search", "keyb", "--dry-run", keys=["Return"], delay=1.5)
    assert all(abs(actual-expected) < 30 for actual,expected in zip(map(int,center.split()),(512,384),strict=True)), center
    print("Vim and Hints OCR read and selected the center label.")
if (shutil.which("grim") and shutil.which("tesseract") and shutil.which("fc-list")
        and "chi_sim" in subprocess.check_output(["tesseract", "--list-langs"], text=True).splitlines()
        and "Source Han Sans CN" in subprocess.check_output(["fc-list", ":lang=zh", "family"], text=True)):
    label = window.get_child()
    label.set_markup('<span font_desc="Source Han Sans CN 40">系统设置</span>')
    start = time.monotonic()
    pump(lambda: time.monotonic() - start > .2)
    where = run("vim", "--lang", "chi_sim", "--capture-scope", "window", "--dry-run",
                keys=["slash","s","z","Return","Return"], delay=1.3)
    x, y = map(int, where.split())
    # The third glyph is just right of center. The old search jumped to 系.
    assert 512 < x < 570 and abs(y - 384) < 32, (x, y)
    for strategy in ("vision", "segment"):
        args = ["hints", "--strategy", strategy, "--lang", "chi_sim", "--capture-scope", "window"]
        target, = json.loads(subprocess.check_output([sys.argv[1], *args, "--search", "sz", "--dump"]))["hints"]
        cx, cy = target["x"] + target["width"] // 2, target["y"] + target["height"] // 2
        assert 540 < cx < 615 and abs(cy - 384) < 32, target
        assert run(*args, "--dry-run", keys=["slash", "s", "z", "Return"], delay=1.3) == f"{cx} {cy}"
        assert run(*args, "--search", "sz", "--dry-run", keys=["Return"], delay=1.3) == f"{cx} {cy}"
    print("Chinese OCR: Vim found 设 and both Hints strategies selected 设置 in 系统设置.")
assert run("scroll", "--dry-run", keys=["3", "j", "Escape"]) == "scroll 0 3"
assert not wheel
run("scroll", keys=[*'hjkldu', "Escape"])
assert wheel == [(-1,0), (0,1), (0,-1), (1,0), (0,6), (0,-6)], wheel
assert positions[-1] == (1, 56, 42) and not clicks
wheel.clear()
run("scroll", keys=["Escape"], hold="j")
assert len(wheel) > 1 and all(event == (0,1) for event in wheel), wheel
wheel.clear()

config, marker = Path.home() / "modes.toml", Path.home() / "output file"
config.write_text(f'[modes.read]\nx = ["touch", "{marker}"]\nj = "scroll_down"\nf = "right_click"\n')
mode = ["mode", "read", "--config", str(config)]
assert json.loads(run(*mode, "--dry-run", keys="x")) == {"launch": ["touch", str(marker)]}
assert not marker.exists()
run(*mode, keys="jx")
pump(marker.exists)
assert wheel[-1] == (0,1), wheel
run(*mode, keys="f")
assert clicks == [(1, 3)] and positions[-1] == (1, 56, 42), (clicks, positions)
clicks.clear()

words = json.dumps({"words": [
    {"x": 100, "y": 210, "width": 100, "height": 20, "text": "hello"},
    {"x": 240, "y": 210, "width": 100, "height": 20, "text": "world"},
]})
vim = ["vim", "--targets", words]
subprocess.run(["wl-copy", "original"], check=True)
assert run(*vim, "--dry-run", keys="vly") == "he"
assert subprocess.check_output(["wl-paste", "-n"]) == b"original"
run(*vim, keys="vly")
assert subprocess.check_output(["wl-paste", "-n"]) == b"he"
subprocess.run(["wl-copy", "--clear"], check=True)
assert run(*vim, "--dry-run", keys=["w", "Return"]) == "250 220"
# Repeating l walks over characters but must not click.
assert run(*vim, "--dry-run", keys=["Return"], hold="l") == "330 220"
assert not clicks
run(*vim, keys=["w", "Return"])
assert positions[-1] == (1, 250, 220) and clicks == [(1, 1)], (positions, clicks)

clicks.clear()
monitors = json.loads(subprocess.check_output([sys.argv[1], "monitor", "--dump"]))["monitors"]
assert [(m["label"], m["x"], m["width"], m["height"]) for m in monitors] == [
    ("A", 0, 1024, 768), ("S", 1024, 800, 600)
], monitors
assert run("monitor", "--dry-run", keys="a") == "512 384"
assert run("monitor", "--dry-run", keys="s") == "1424 300"
assert positions[-1] == (1, 250, 220)
run("monitor", keys="s")
assert positions[-1] == (2, 400, 300) and not clicks, (positions, clicks)
print("Wayland: scroll, custom keys, Vim selection, clipboard and two monitors passed.")
PY
ISOLATED
