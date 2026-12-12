#!/usr/bin/env bash
# Isolated runtime, no compositor, desktop session, user config or service needed.
set -euo pipefail
cd "$(dirname "$0")/.."
exe=$(realpath "${1:-target/debug/keydex}")
test -x "$exe"
timeout 25s python3 - "$exe" <<'PY'
import json
import os
import signal
from pathlib import Path
import socket
import subprocess
import sys
import tempfile
import time

def until(test):
    end = time.monotonic() + 3
    while not test():
        assert time.monotonic() < end, "timed out waiting for daemon"
        time.sleep(.02)

def spawn(*args):
    proc = subprocess.Popen([sys.argv[1], *args], env=env, stdout=subprocess.PIPE,
                            stderr=subprocess.PIPE, text=True)
    processes.append(proc)
    return proc

def run(*args, ok=True):
    proc = spawn(*args)
    stdout, stderr = proc.communicate(timeout=4)
    assert (proc.returncode == 0) == ok, (args, proc.returncode, stdout, stderr)
    return stdout

def running():
    return json.loads(run("status"))["running"]

def helper(name, code):
    path = root / name
    path.write_text("#!/usr/bin/env python3\n" + code)
    path.chmod(0o700)

with tempfile.TemporaryDirectory() as base:
    root = Path(base)
    env = dict(HOME=base, XDG_RUNTIME_DIR=base, XDG_CONFIG_HOME=base, PATH=f"{base}:/usr/bin")
    config = root / "keydex" / "config.toml"
    sock = root / "keydex" / "daemon.sock"
    marker = root / "worker"
    helper("hyprctl", '''import sys
print('[{"name":"TEST-1","x":0,"y":0,"width":1200,"height":800,"focused":true,"transform":0,"scale":1}]' if sys.argv[-1] == "monitors" else '{}')
''')
    helper("grim", '''import os, time
from pathlib import Path
assert os.environ["KEYDEX_WORKER"] == "1"
marker = Path.home() / "worker"
marker.with_suffix(".tmp").write_text(str(os.getpid()))
marker.with_suffix(".tmp").replace(marker)
time.sleep(12)
''')
    processes = []
    try:
        assert "daemon" in run("daemon", "--help")
        assert not running()
        assert json.loads(run("query", "monitors"))["monitors"][0]["name"] == "TEST-1"
        assert len(json.loads(run("toggle", "grid", "--dump"))["hints"]) == 81
        daemon = spawn("daemon")
        until(sock.is_socket)
        assert running() and sock.stat().st_mode & 0o077 == 0
        run("daemon", ok=False)
        run("run", "stop", ok=False)
        run("run", "macro", "loop", ok=False)
        run("watch", "extra", ok=False)
        watcher = spawn("watch")
        assert json.loads(watcher.stdout.readline())["event"] == "status"
        with socket.socket(socket.AF_UNIX) as raw:
            raw.connect(str(sock))
            raw.sendall(b'["run", "daemon"]\n')
            assert raw.recv(1000), "invalid request should receive an error"
        config.write_text('[macros]\ninspect = [["monitor", "--dump"], ["grid", "--dump"]]\n')
        config.chmod(0o600)
        run("reload")
        first, second = [json.loads(line) for line in run("macro", "inspect", "--dry-run").splitlines()]
        assert first["monitors"][0]["width"] == 1200 and len(second["hints"]) == 81
        config.write_text('[macros]\ninspect = [["daemon"]]\n')
        run("reload", ok=False)
        assert len(run("macro", "inspect").splitlines()) == 2
        config.write_text('[macros]\ninspect = [["monitor", "--dump"]]\n')
        run("reload")
        assert len(run("macro", "inspect").splitlines()) == 1
        run("query", "hints", "--targets", "broken", ok=False)
        run("toggle", "hints", "--strategy", "contour", "--dry-run")
        until(marker.exists)
        assert json.loads(run("status"))["mode"] == "hints"
        run("run", "grid", "--dump", ok=False)
        run("toggle")
        assert json.loads(run("status"))["mode"] is None
        until(lambda: not Path(f"/proc/{marker.read_text()}/exe").exists())
        marker.unlink()
        active = spawn("run", "hints", "--strategy", "contour", "--dry-run")
        until(marker.exists)
        run("cancel")
        assert active.wait(timeout=3) != 0
        until(lambda: not Path(f"/proc/{marker.read_text()}/exe").exists())
        run("stop")
        assert daemon.wait(timeout=3) == 0
        records = [json.loads(line) for line in watcher.communicate(timeout=3)[0].splitlines()]
        assert any(r.get("error") and r.get("mode") == "hints" and r["event"] == "failed" for r in records)
        events = [r["event"] for r in records]
        assert {"started", "finished", "failed", "cancelled", "reloaded", "stopped"} <= set(events), events
        assert not sock.exists() and not running()

        # A stale socket from an unclean exit is recoverable.
        with socket.socket(socket.AF_UNIX) as stale:
            stale.bind(str(sock))
        daemon = spawn("daemon")
        until(running)
        marker.unlink()
        active = spawn("run", "hints", "--strategy", "contour", "--dry-run")
        until(marker.exists)
        active.terminate()
        active.wait(timeout=3)
        until(lambda: json.loads(run("status"))["mode"] is None)
        until(lambda: not Path(f"/proc/{marker.read_text()}/exe").exists())
        marker.unlink()
        active = spawn("run", "hints", "--strategy", "contour", "--dry-run")
        until(marker.exists)
        daemon.terminate()
        assert daemon.wait(timeout=3) == 0 and active.wait(timeout=3) != 0
        assert not sock.exists()
        until(lambda: not Path(f"/proc/{marker.read_text()}/exe").exists())
        daemon = spawn("daemon")
        until(running)
        marker.unlink()
        run("toggle", "hints", "--strategy", "contour", "--dry-run")
        until(marker.exists)
        daemon.send_signal(signal.SIGINT)
        assert daemon.wait(timeout=3) == 0
        assert not sock.exists()
        until(lambda: not Path(f"/proc/{marker.read_text()}/exe").exists())
        sock.write_text("keep")
        run("daemon", ok=False)
        assert sock.read_text() == "keep"
        print("Daemon startup, IPC, macros, reload, watch, child cleanup and restart passed.")
    finally:
        for proc in processes:
            if proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=2)
PY
