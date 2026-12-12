#!/usr/bin/env bash
# Check mode switching and macro completion in private headless Sway.
# Requires Sway, wtype, Python and D-Bus.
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
timeout 30s dbus-run-session --config-file="$runtime/bus.conf" -- bash -seu -- "$exe" <<'ISOLATED'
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
wtype -s 25000 &
keyboard=$!
trap 'kill "$keyboard" "$compositor" 2>/dev/null || true; wait "$compositor" 2>/dev/null || true' EXIT
mkdir -p "$XDG_CONFIG_HOME/keydex"
cat > "$XDG_CONFIG_HOME/keydex/config.toml" <<'TOML'
[modes.launch]
x = ["python3", "-c", "import time,pathlib; time.sleep(.25); (pathlib.Path.home()/'launched').touch()"]
[macros]
continue_scroll = [["scroll"], ["monitor", "--dump"]]
TOML
"$1" daemon &
daemon=$!
trap 'kill "$daemon" "$keyboard" "$compositor" 2>/dev/null || true; wait "$compositor" 2>/dev/null || true' EXIT
python3 - "$1" <<'PY'
import json
from pathlib import Path
import subprocess
import sys
import time

def keydex(*args):
    return json.loads(subprocess.check_output([sys.argv[1], *args], timeout=2))

def wait_for(mode):
    end = time.monotonic() + 2
    while True:
        status = keydex("status")
        if status["running"] and status["mode"] == mode:
            break
        assert time.monotonic() < end, (mode, status)
        time.sleep(.04)
    time.sleep(.28)
    assert keydex("status")["mode"] == mode

def type_key(name):
    subprocess.run(["wtype", "-k", name], check=True)

wait_for(None)
assert keydex("query","app") == {"app_id": None}
assert keydex("query","window") == {"window": None}
cursor = subprocess.run([sys.argv[1],"query","cursor"],capture_output=True,text=True)
assert cursor.returncode != 0 and "Hyprland" in cursor.stderr
for key in ("Return", "Escape"):
    with subprocess.Popen([sys.argv[1], "macro", "continue_scroll", "--dry-run"],
                          stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True) as macro:
        try:
            wait_for("scroll")
            type_key("j")
            type_key(key)
            out, err = macro.communicate(timeout=3)
        finally:
            if macro.poll() is None:
                macro.terminate()
    if key == "Return":
        assert macro.returncode == 0 and out.splitlines()[0] == "scroll 0 1", (out, err)
        assert len(json.loads(out.splitlines()[1])["monitors"]) == 2
    else:
        assert macro.returncode != 0 and "cancelled" in err and "monitors" not in out
    wait_for(None)

for args in [("grid",), ("scroll",), ("bisect",), ("grid","--action","drag"), ("grid",)]:
    result = keydex("toggle", *args, "--dry-run")
    assert result["mode"] == args[0], result
    wait_for(args[0])
    assert len(keydex("query", "monitors")["monitors"]) == 2
    assert keydex("status")["mode"] == args[0]
assert keydex("toggle", "grid", "--dry-run")["mode"] is None
wait_for(None)
# Cleaning up failed process groups must leave successful launches alive.
keydex("toggle", "mode", "launch")
wait_for("mode")
type_key("x")
wait_for(None)
limit = time.monotonic() + 2
while not (Path.home() / "launched").exists():
    assert time.monotonic() < limit, "a successful launch was killed with its worker"
    time.sleep(.02)
print("Macro Enter advances, Escape aborts, toggles replace live modes and concurrent queries leave focus intact.")
PY
"$1" stop
wait "$daemon"
ISOLATED
