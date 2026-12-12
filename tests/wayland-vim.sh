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
timeout 45s dbus-run-session --config-file="$runtime/bus.conf" -- bash -seu -- "$exe" <<'ISOLATED'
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
export AT_SPI_BUS_ADDRESS="$(gdbus call --session --dest org.a11y.Bus --object-path /org/a11y/bus --method org.a11y.Bus.GetAddress | cut -d"'" -f2)"
/usr/lib/at-spi2-registryd &
registry=$!
# Headless Sway has no physical keyboard. Keep one present for the whole run.
wtype -s 40000 &
keyboard=$!
trap 'kill "$keyboard" "$registry" "$compositor" 2>/dev/null || true; wait "$compositor" 2>/dev/null || true' EXIT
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
if [ -n "$TEST_FILE" ]; then
    cat "$TEST_FILE"
    echo ready >> "$TEST_FILE.count"
else
    printf '%s\\n' "$TEST_TSV"
fi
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
# OCR estimates glyph locations from the width of a word. Keep this test
# deterministic regardless of the desktop's proportional UI font.
css = Gtk.CssProvider()
css.load_from_string("entry { font-family: monospace; font-size: 18px; }")
Gtk.StyleContext.add_provider_for_display(window.get_display(), css, Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION)
entry.set_text("hello")
box.append(entry)
other = Gtk.Entry()
other.set_text("keep me")
box.append(other)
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

def test_env(static_target=False, stale=False):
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
        word["text"] = "hxxxx" if stale is True else stale
    env = os.environ.copy()
    env.pop("TEST_FILE", None)
    env["PATH"] = f'{ocr.parent}:{env["PATH"]}'
    env["TEST_TSV"] = ("level\tpage_num\theader\n5\t1\t1\t1\t1\t1\t"
        + "{x}\t{y}\t{width}\t{height}\t98\t{text}".format(**word))
    return env

def run(keys, preview=False, editable=True, static_target=False, stale=False, redirect=False):
    env=test_env(static_target,stale)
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
        elif redirect:
            assert other.get_text()=="keep me", other.get_text()
            assert proc.returncode and "focus" in err, err
        elif stale:
            assert proc.returncode and "match" in err, err
        else:
            assert proc.returncode == 0, err
        return out.strip()

pump(window.is_active)
pause(.2)
# Selecting a range may focus a different field inside the same window.
def redirect_selection(field, _spec):
    if field.get_selection_bounds() == (0, 1):
        other.grab_focus()

handler = entry.connect("notify::cursor-position", redirect_selection)
run(["r","z"], redirect=True)
entry.disconnect(handler)
assert window.get_focus() == other.get_first_child()
assert entry.get_text()=="hello" and other.get_text()=="keep me"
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
entry.set_text("hello world")
pause(.05)
for stale in ["hello other","hello"]:
    run(["d","d"], stale=stale)
    assert entry.get_text()=="hello world"
run(["y","x","Escape"])
assert entry.get_text()=="hello world"
run(["d","d"])
assert entry.get_text()==""
# Literal replacement operates on the verified logical line. A matching
# prefix must never allow replacement of a changed or clipped suffix.
entry.set_text("cat cat")
pause(.08)
sub=["colon","s","slash","c","a","t","slash","d","o","g","slash"]
run([*sub,"g","Return"],stale="cat dog")
run([*sub,"g","Return"],stale="cat")
run([*sub,"g","d","d","Return","Escape","Escape"])
assert entry.get_text()=="cat cat"
run([*sub,"Return"])
assert entry.get_text()=="dog cat",entry.get_text()
entry.set_text("cat cat")
pause(.08)
run([*sub,"g","Return"])
assert entry.get_text()=="dog dog",entry.get_text()
# Named registers stay in the session. Pasting from one leaves the system
# clipboard alone even when it contains unrelated data.
entry.set_text("hello")
pause(.08)
run(["quotedbl","a","y","i","w","quotedbl","a","p"])
assert entry.get_text()=="hhelloello", entry.get_text()
assert subprocess.check_output(["wl-paste","--no-newline","--type","text"])==b"t"
# A second change must use the new word, pointer location and caret. A
# repeat with deliberately stale OCR must stop without changing another byte.
for stale in (False, True):
    entry.set_text("aaaa")
    pause(.1)
    env=test_env()
    sample=ocr.parent / ("stale.tsv" if stale else "fresh.tsv")
    counter=Path(str(sample)+".count")
    sample.write_text(env["TEST_TSV"])
    env["TEST_FILE"]=str(sample)

    def wait_capture(n):
        pump(lambda: proc.poll() is not None or
             (counter.exists() and len(counter.read_text().splitlines()) >= n))
        assert proc.poll() is None, proc.stderr.read()
        pause(.15)

    def send(*keys):
        subprocess.run(["wtype",*[arg for k in keys for arg in ("-k",k)]],check=True)

    with subprocess.Popen([sys.argv[1],"vim","--edit","--repeat"], env=env,
                          stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True) as proc:
        try:
            wait_capture(1)
            send("quotedbl","b","y","i","w","F5")
            wait_capture(2)
            send("r","b")
            pump(lambda: entry.get_text()=="baaa" or proc.poll() is not None)
            assert entry.get_text()=="baaa"
            if not stale:
                sample.write_text(test_env()["TEST_TSV"])
            wait_capture(3)
            send("l","period")
            if stale:
                pump(lambda: proc.poll() is not None)
                assert proc.returncode and "match" in proc.stderr.read()
                assert entry.get_text()=="baaa"
            else:
                pump(lambda: entry.get_text()=="bbaa" or proc.poll() is not None)
                assert entry.get_text()=="bbaa",entry.get_text()
                sample.write_text(test_env()["TEST_TSV"])
                wait_capture(4)
                send("quotedbl","b","p")
                pump(lambda: entry.get_text()=="bbaaaaaa" or proc.poll() is not None)
                assert entry.get_text()=="bbaaaaaa",entry.get_text()
                sample.write_text(test_env()["TEST_TSV"])
                wait_capture(5)
                send("Escape")
                pump(lambda: proc.poll() is not None)
                assert proc.returncode==0,proc.stderr.read()
        finally:
            if proc.poll() is None: proc.kill()
assert subprocess.check_output(["wl-paste","--no-newline","--type","text"])==b"t"
assert not activated
assert modifiers and not any(modifiers), modifiers
print("Vim: search, stale/noneditable refusal, GTK ciw/r/i/x/undo/redo/p/dd/:s/:s-g, named registers, refresh, safe repeat, no leaked modifiers or Return")
PY
ISOLATED
