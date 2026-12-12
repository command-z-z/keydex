#!/usr/bin/env bash
# Exercise actual GTK controls, AT-SPI, layer-shell and input in a private Sway.
# Run after cargo build --locked. Requires Sway, wtype, python-gobject and gtk4.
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
timeout 50s dbus-run-session --config-file="$runtime/bus.conf" -- bash -seu -- "$exe" <<'ISOLATED'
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
wtype -s 45000 &
keyboard=$!
trap 'kill "$keyboard" "$registry" "$compositor" 2>/dev/null || true; wait "$compositor" 2>/dev/null || true' EXIT
python3 - "$1" <<'PY'
import json
from pathlib import Path
import subprocess
import sys
import time
from tempfile import TemporaryFile
import gi
gi.require_version('Gtk', '4.0')
gi.require_version('Gdk', '4.0')
from gi.repository import Gdk, Gtk, GLib

window = Gtk.Window()
box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=20)
window.set_child(box)
button = Gtk.Button(label="Click to finish")
box.append(button)
box.append(Gtk.Label(label="Static text must not receive a hint"))
box.append(Gtk.Button(label="Disabled", sensitive=False))
box.append(Gtk.Entry())
clicked = []
button.connect("clicked", lambda _: clicked.append(True))
# Observe what the receiving application actually gets, including any leaked
# selection modifiers that would turn a plain click into a modified click.
presses, positions = [], []
mask = Gdk.ModifierType.SHIFT_MASK | Gdk.ModifierType.CONTROL_MASK | Gdk.ModifierType.ALT_MASK
click = Gtk.GestureClick(button=0)
click.set_propagation_phase(Gtk.PropagationPhase.CAPTURE)
click.connect("pressed", lambda gesture, count, x, y: presses.append((
    gesture.get_current_button(), count, int(gesture.get_current_event_state() & mask),
)))
window.add_controller(click)
motion = Gtk.EventControllerMotion()
motion.set_propagation_phase(Gtk.PropagationPhase.CAPTURE)
for signal in ("enter", "motion"):
    motion.connect(signal, lambda _, x, y: positions.append((round(x), round(y))))
window.add_controller(motion)
window.present()

def pump_until(done, seconds=5):
    end = time.monotonic() + seconds
    while not done():
        assert time.monotonic() < end, "timed out waiting for compositor or application"
        GLib.MainContext.default().iteration(False)
        time.sleep(.002)

def run(*args, keys=(), held=None):
    # A 512-item dump can fill a pipe while GTK is processing events.
    with TemporaryFile(mode="w+") as output, subprocess.Popen([sys.argv[1], *args], stdout=output) as proc:
        if keys:
            start = time.monotonic()
            pump_until(lambda: time.monotonic() - start > .45)
            assert proc.poll() is None, args
            sequence = [part for key in keys for part in ("-k", key)]
            if held:
                down, up = ("-P", "-p") if held == "space" else ("-M", "-m")
                sequence = [down, held, *sequence, "-s", "100", up, held]
            subprocess.run(["wtype", *sequence], check=True)
        pump_until(lambda: proc.poll() is not None)
        assert proc.returncode == 0, args
        output.seek(0)
        return output.read().strip()

pump_until(window.is_active)
assert run("bisect", "--dry-run", keys=["n","Return"]) == "768 576"
assert run("grid", "--dry-run", keys=["a","a","g"]) == "56 42"
assert run("recursive_grid", "--dry-run", keys=["r","Return"]) == "170 128"
args = ["hints","--strategy","axtree"]
items = json.loads(run(*args, "--dump"))["hints"]
assert [item["label"] for item in items] == ["A","S"], items
# Search keeps the original label and uses accessible names, not field values.
assert items[0]["title"] == "Click to finish", items
assert items[0]["role"] == "button", items
assert run(*args, "--dry-run", keys=["slash", "c","t","f","Return"]) == f'512 {items[0]["height"] // 2}'
named = json.dumps({"hints":[
    {"x": x, "y": 100, "width": 40, "height": 20, "title":title}
    for title,x in [("设置", 150), ("深圳", 250), ("History", 350)]
]})
external = ["hints","--targets",named]
assert run(*external, "--dry-run", keys=["slash","s","z","Tab","Return"]) == "270 110"
assert run(*external, "--search", "shezhi", "--dry-run",keys=["Return"])=="170 110"
assert [b["label"] for b in json.loads(run(*external,"--search","sz","--dump"))["hints"]]==["A","S"]
# Filtering can uncover a target beyond the visible 512, or an alias hidden
# by a control at the same position. Confirm the label and the selected point.
dense = json.dumps({"hints": [
    {"x": i % 32 * 30, "y": i // 32 * 25, "width": 20, "height": 18,
     "title": "设置" if i == 512 else "Other"} for i in range(513)
]})
lookup = ["hints","--targets",dense,"--search","sz"]
assert [h["title"] for h in json.loads(run(*lookup,"--dump"))["hints"]] == ["设置"]
assert run(*lookup,"--dry-run",keys=["Return"]) == "10 409"
for extra in [[],["--reverse"]]:
    alternate = ["hints","--targets",dense,"--alternate-hands",*extra]
    tags = [i["label"] for i in json.loads(run(*alternate,"--dump"))["hints"]]
    assert len(set(tags)) == 512
    ordered = sorted(tags)
    assert all(not b.startswith(a) for a,b in zip(ordered,ordered[1:]))
    left = "ASDFG"
    assert all((a in left)!=(b in left) for tag in tags for a,b in zip(tag,tag[1:]))
    if extra:
        assert len(set(map(len,tags))) == 1
    assert run(*alternate,"--dry-run",keys=tags[511].lower()) == "940 384"
aliases = json.dumps({"hints": [
    {"x": x, "y": 100, "width": 40, "height": 20, "title": title}
    for title,x in [("Saved",150),("Other",250),("Save",250)]
]})
ranked = ["hints","--targets",aliases,"--search","save"]
hits = json.loads(run(*ranked,"--dump"))["hints"]
assert [(h["label"],h["title"]) for h in hits] == [("S","Save"),("A","Saved")], hits
assert run(*ranked,"--dry-run",keys=["Return"]) == "270 110"

grid = Path.home() / "grid.toml"
grid.write_text("""[grid]
row_keys = "qw"
column_keys = "ert"
subgrid_keys = "qweasdzxc"
[recursive_grid]
keys = "zxcvbnmas"
""")
grid.chmod(0o600)
layout = ["--config",str(grid)]
assert len(json.loads(run("grid",*layout,"--dump"))["hints"]) == 6
assert run("grid",*layout,"--dry-run",keys="wtq") == "739 448"
assert run("recursive_grid",*layout,"--dry-run",keys=["z","Return"]) == "170 128"

assert run("grid", "--no-subgrid", "--precise", "--dry-run", keys=["a","a","Right","Return"]) == "57 42"
grid.write_text("""[grid]
subgrid = false
[recursive_grid]
levels = [["qw","as"], ["abc","def"]]
""")
assert run("grid",*layout,"--dry-run",keys=["a","a","Escape"]) == "56 42"
first = json.loads(run("recursive_grid",*layout,"--dump"))["hints"]
assert [h["label"] for h in first] == ["Q","W","A","S"]
assert run("recursive_grid",*layout,"--dry-run",keys=["w","f","Return"]) == "938 288"
assert run("recursive_grid",*layout,"--dry-run",keys=["w","f","a","Return"]) == "881 240"
assert run("recursive_grid",*layout,"--dry-run",keys=["w","BackSpace","s","Return"]) == "768 576"

# Detect a renamed GTK button while the overlay is active. F5 and the idle
# timer should both acquire live names on a second scan.
for name,timer in [("Archive",False),("Camera",True)]:
    flags = ["--refresh-ms","1200"] if timer else []
    with subprocess.Popen([sys.argv[1],*args,"--dry-run",*flags],stdout=subprocess.PIPE,text=True) as proc:
        start=time.monotonic()
        pump_until(lambda: time.monotonic()-start>.5)
        button.set_label(name)
        pump_until(lambda: time.monotonic()-start>.7)
        if not timer:
            subprocess.run(["wtype","-k","F5"],check=True)
        pump_until(lambda: time.monotonic()-start>1.77)
        subprocess.run(["wtype","-k","slash","-k",name[0].lower(),"-k","Return"],check=True)
        pump_until(lambda: proc.poll() is not None)
        assert proc.returncode==0 and proc.stdout.read().strip()==f'512 {items[0]["height"] // 2}'
button.set_label("Click to finish")
with subprocess.Popen([sys.argv[1], *args,"--repeat","--dry-run"],stdout=subprocess.PIPE,text=True) as proc:
    for key in ["a","s","Escape"]:
        stamp=time.monotonic()
        pump_until(lambda: time.monotonic()-stamp>.65)
        subprocess.run(["wtype","-k",key],check=True)
    pump_until(lambda: proc.poll() is not None)
    assert proc.returncode==0 and len(proc.stdout.read().splitlines())==2

assert run(*args, keys=["Escape"]) == ""
assert run(*args, "--dry-run", keys=["a"]) == f'512 {items[0]["height"] // 2}'
data = json.dumps({"hints": [{"x": 240, "y": 120, "width": 40, "height": 20}]})
assert run("hints", "--targets", data, "--dry-run", keys=["a"]) == "260 130"
assert not clicked and not presses
run(*args, keys=["a"])
pump_until(lambda: bool(clicked))
assert len(clicked) == 1
assert presses == [(1, 1, 0)], presses

# With alphabet AS the three targets are A, SA and SS. Move between targets
# so the last case must actually move the pointer, even without a click.
targets = json.dumps({"hints": [
    {"x": x - 20, "y": 390, "width": 40, "height": 20} for x in (200, 500, 800)
]})
# Expected presses are (GTK button, consecutive press count, modifiers).
cases = [
    (None, "left_click", "a", 200, [(1, 1, 0)]),
    ("shift", "right_click", "sa", 500, [(3, 1, 0)]),
    ("ctrl", "middle_click", "ss", 800, [(2, 1, 0)]),
    ("alt", "double_click", "sa", 500, [(1, 1, 0), (1, 2, 0)]),
    ("space", "move_mouse", "ss", 800, []),
]
def check_pointer(x, expected, case):
    # Drain the complete event sequence before checking for extra clicks.
    window.get_display().sync()
    while GLib.MainContext.default().pending():
        GLib.MainContext.default().iteration(False)
    assert positions and positions[-1] == (x, 400), (case, positions)
    assert presses == expected, (case, presses)

for explicit in (False, True):
    for held, action, label, x, expected in cases:
        presses.clear()
        positions.clear()
        options = ["--action", action] if explicit else []
        run("hints", "--targets", targets, "--alphabet", "as", *options,
            keys=label, held=None if explicit else held)
        check_pointer(x, expected, options or held)

# Space can go down during detection, before the overlay gains focus.
space_down = []
keys = Gtk.EventControllerKey()
keys.set_propagation_phase(Gtk.PropagationPhase.CAPTURE)
def observe_key(_, key, code, state):
    if key == Gdk.KEY_space:
        space_down.append(True)
        return True
    return False
keys.connect("key-pressed", observe_key)
window.add_controller(keys)
presses.clear()
positions.clear()
with subprocess.Popen(["wtype", "-P", "space", "-s", "800", "-k", "s", "-k", "a", "-p", "space"]) as sender:
    pump_until(lambda: bool(space_down))
    run("hints", "--targets", targets, "--alphabet", "as")
    assert sender.wait() == 0
check_pointer(500, [], "early space")
print("Wayland: full search, aliases, ranking, grid settings, repeat, refresh, four navigation modes, cancel, dry run and five GTK pointer actions passed.")
PY
ISOLATED
