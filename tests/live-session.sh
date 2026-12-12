#!/usr/bin/env bash
# Isolated Sway. Verify re-capture, edits, precision, scroll, cancellation.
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
wtype -s 25000 &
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
cat "$XDG_RUNTIME_DIR/next.tsv"
echo read >> "$XDG_RUNTIME_DIR/reads"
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


pump(window.is_active)
pause(.2)
root = ocr.parent
env=dict(os.environ, PATH=f'{root}:{os.environ["PATH"]}')
def stage():
    field=entry.get_first_child()
    _, bounds=field.compute_bounds(window)
    left=field.compute_cursor_extents(0)[0]
    value=entry.get_text()
    right=field.compute_cursor_extents(len(value))[0]
    x=int(bounds.get_x()+left.get_x())
    y=int(bounds.get_y()+left.get_y())
    width=max(1,int(right.get_x()-left.get_x()))
    height=int(left.get_height())
    (root/"next.tsv").write_text(f"level\tpage_num\theader\n5\t1\t1\t1\t1\t1\t{x}\t{y}\t{width}\t{height}\t98\t{value}\n")

def send(*keys):
    subprocess.run(["wtype",*keys],check=True)

def reads(n,proc):
    log=root/"reads"
    pump(lambda:proc.poll() is not None or (log.exists() and len(log.read_text().splitlines())>=n))
    pause(.16)
    assert proc.poll() is None,proc.stderr.read()

def finish(proc):
    pump(lambda:proc.poll() is not None)
    out,err=proc.communicate()
    assert proc.returncode==0,err
    return out.strip()

stage()
with subprocess.Popen([sys.argv[1],"vim","--edit","--repeat","--capture-scope","window"],env=env,stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True) as proc:
    reads(1,proc)
    send("-k","r","-k","m")
    pump(lambda:entry.get_text()=="mello")
    stage()
    reads(2,proc)
    send("-k","r","-k","b")
    pump(lambda:entry.get_text()=="bello")
    stage()
    reads(3,proc)
    send("-M","ctrl","-k","l","-m","ctrl")
    reads(4,proc)
    send("-k","Escape")
    finish(proc)
assert entry.get_text()=="bello" and not activated

with subprocess.Popen([sys.argv[1],"vim","--dry-run"],env=env,stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True) as proc:
    reads(5,proc)
    send("-M","ctrl","-k","d","-m","ctrl")
    reads(6,proc)
    send("-k","Escape")
    assert finish(proc)=="scroll 0 6"

# A refresh must not turn a preview into a click or drop a latched modifier.
modifiers.clear()
with subprocess.Popen([sys.argv[1],"hints","--strategy","vision"],env=env,stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True) as proc:
    try:
        reads(7,proc)
        send("-k","period","-k","F2","-k","F5")
        reads(8,proc)
        send("-k","slash","-k","b","-k","Return")
        pause(.25)
        assert proc.poll() is None and not modifiers, ("preview skipped after refresh",modifiers)
        send("-k","Return")
        finish(proc)
        pump(lambda:len(modifiers)>0)
        assert modifiers==[int(Gdk.ModifierType.CONTROL_MASK)],modifiers
    finally:
        if proc.poll() is None:
            proc.terminate()

# A held arrow still repeats after a search has entered fine adjustment.
with subprocess.Popen([sys.argv[1],"hints","--strategy","vision","--precise","--search","be","--dry-run"],env=env,stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True) as proc:
    reads(9,proc)
    send("-k","Return","-s","80","-P","Right","-s","1000","-p","Right","-k","Return")
    x,y=map(int,finish(proc).split())
    row=(root/"next.tsv").read_text().splitlines()[1].split("\t")
    assert x>int(row[6])+int(row[8])//2+1, (x,row)

for args,sequence,want in [
        (["grid","--precise"],["a","a","g","Right","Down","Return"],"57 43"),
        (["bisect"],["n","Up","Left","Return"],"767 575"),
        (["grid","--precise","--action","drag"],["a","a","g","Right","Return","s","s","g","Down","Return"],"57 42 170 128")]:
    with subprocess.Popen([sys.argv[1],*args,"--dry-run"],env=env,stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True) as proc:
        pause(.34)
        send(*[a for k in sequence for a in ("-k",k)])
        actual=finish(proc)
        assert actual==want,(actual,want)
print("Verified repeated GTK editing, Ctrl+L, scrolling, precision and two-point drag.")
PY
ISOLATED
