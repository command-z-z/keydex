#!/usr/bin/env bash
# Isolated runtime, no compositor, desktop session, user config or service needed.
set -euo pipefail
cd "$(dirname "$0")/.."
exe=$(realpath "${1:-target/debug/keydex}")
test -x "$exe"
timeout 25s python3 - "$exe" <<'PY'
from contextlib import ExitStack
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
import json
print(json.dumps({
    "monitors": [{"name":"TEST-1","x":-1200,"y":0,"width":1200,"height":800,"focused":True,"transform":0,"scale":1}],
    "activewindow": {"pid":17, "address":"0xacf1", "class":"test.app", "at":[-900,45], "size":[600,380], "title":"secret-title"},
    "cursorpos": {"x":-123,"y":567},
}[sys.argv[-1]]))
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
        assert json.loads(run("query","app")) == {"app_id":"test.app"}
        assert json.loads(run("query","cursor")) == {"x":-123,"y":567}
        run("query","window","--dry-run",ok=False)
        daemon = spawn("daemon")
        until(sock.is_socket)
        assert running() and sock.stat().st_mode & 0o077 == 0
        assert json.loads(run("query","cursor")) == {"x":-123,"y":567}
        assert json.loads(run("query","app")) == {"app_id":"test.app"}
        assert json.loads(run("query","window")) == {"window":{"pid":17, "x":-900,"y":45,"width":600,"height":380}}
        run("daemon", ok=False)
        run("run", "stop", ok=False)
        run("run", "macro", "loop", ok=False)
        run("watch", "extra", ok=False)
        filtered = spawn("watch", "--event", "failed", "--mode", "mode")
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
        # An unexpected FIFO must be rejected before waiting for a writer.
        backup = config.with_suffix(".old")
        config.rename(backup)
        os.mkfifo(config, 0o600)
        try:
            reload = spawn("reload")
            assert reload.wait(timeout=1) != 0
            assert json.loads(run("status"))["macros"] == ["inspect"]
        finally:
            # Let an old build finish its blocking open on assertion failure.
            os.close(os.open(config, os.O_RDWR | os.O_NONBLOCK))
            config.unlink()
            backup.rename(config)
        run("query", "hints", "--targets", "broken", ok=False)
        run("toggle", "hints", "--strategy", "contour", "--dry-run")
        until(marker.exists)
        assert json.loads(run("status"))["mode"] == "hints"
        run("run", "grid", "--dump", ok=False)
        # A noninteractive query must not seize or end the interactive slot.
        pid = marker.read_text()
        assert json.loads(run("query", "monitors"))["monitors"][0]["name"] == "TEST-1"
        assert json.loads(run("status"))["mode"] == "hints"
        assert Path(f"/proc/{pid}/exe").exists()
        # Switching options within the same mode replaces the old worker.
        changed = ("hints", "--strategy", "contour", "--repeat", "--dry-run")
        assert json.loads(run("toggle", *changed))["mode"] == "hints"
        until(lambda: marker.read_text() != pid)
        until(lambda: not Path(f"/proc/{pid}/exe").exists())
        assert json.loads(run("toggle", *changed))["mode"] is None
        assert json.loads(run("status"))["mode"] is None
        until(lambda: not Path(f"/proc/{marker.read_text()}/exe").exists())
        marker.unlink()
        active = spawn("run", "hints", "--strategy", "contour", "--dry-run")
        until(marker.exists)
        run("cancel")
        assert active.wait(timeout=3) != 0
        until(lambda: not Path(f"/proc/{marker.read_text()}/exe").exists())
        # A slow query must not prevent starting or cancelling another mode.
        marker.unlink()
        probe = spawn("query", "hints", "--strategy", "contour")
        until(marker.exists)
        probe_pid = marker.read_text()
        assert json.loads(run("status"))["mode"] is None
        assert json.loads(run("toggle", "hints", "--strategy", "contour", "--dry-run"))["mode"] == "hints"
        until(lambda: marker.read_text() != probe_pid)
        run("cancel")
        assert probe.poll() is None
        probe.terminate()
        probe.wait(timeout=2)
        until(lambda: not Path(f"/proc/{probe_pid}/exe").exists())
        # A partial request must not hold up cancellation or be parsed as a
        # different command. Deliberately split a request across two writes.
        marker.unlink()
        run("toggle", "hints", "--strategy", "contour", "--dry-run")
        until(marker.exists)
        with ExitStack() as clients:
            waiting = []
            for _ in range(32):
                partial = clients.enter_context(socket.socket(socket.AF_UNIX))
                partial.connect(str(sock))
                partial.sendall(b'["stat')
                waiting.append(partial)
            run("cancel")
            assert json.loads(run("status"))["mode"] is None
            for partial in waiting:
                partial.sendall(b'us"]\n')
                event = json.loads(partial.makefile().readline())["Event"]
                assert event["mode"] is None
        until(lambda: not Path(f"/proc/{marker.read_text()}/exe").exists())

        # Simulate a worker crash during a capture. The daemon still owns
        # the step's helpers even though their immediate parent has exited.
        marker.unlink()
        crashed = spawn("run", "hints", "--strategy", "contour", "--dry-run")
        until(marker.exists)
        helper_pid = int(marker.read_text())
        worker_pid = os.getpgid(helper_pid)
        assert str(worker_pid) in Path(f"/proc/{daemon.pid}/task/{daemon.pid}/children").read_text().split()
        os.kill(worker_pid, signal.SIGKILL)
        assert crashed.wait(timeout=2) != 0
        until(lambda: not Path(f"/proc/{helper_pid}/exe").exists())
        state = json.loads(run("status"))
        assert state["mode"] is None and state["last_error"], state
        assert json.loads(run("query","cursor")) == {"x":-123,"y":567}
        # Failed hotkeys have no CLI waiting for stderr. Keep diagnostics but
        # never leak user config, OCR results, clipboard contents or arguments.
        run("toggle", "mode", "private-secret-name")
        until(lambda: json.loads(run("status"))["mode"] is None)
        failure = json.loads(run("status"))["last_error"]
        assert "custom mode" in failure and "private-secret-name" not in failure, failure
        run("stop")
        assert daemon.wait(timeout=3) == 0
        records = [json.loads(line) for line in watcher.communicate(timeout=3)[0].splitlines()]
        assert any(r.get("error") and r.get("mode") == "hints" and r["event"] == "failed" for r in records)
        assert any(r.get("error") == failure for r in records)
        assert "private-secret-name" not in str(records)
        assert "secret-title" not in str(records)
        filtered_events = [json.loads(line) for line in filtered.communicate(timeout=3)[0].splitlines()]
        assert len(filtered_events)==1 and filtered_events[0]["error"]==failure, filtered_events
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
        # Hooks run as static argv outside the request loop, and retain the
        # configuration of the in-flight job after a successful reload.
        hooks_log = root / "hooklog"
        helper("record-hook", r'''import json, os, subprocess, sys, time
from pathlib import Path
assert "KEYDEX_WORKER" not in os.environ
assert "PRIVATE_ENV" not in os.environ
entry = [*sys.argv[1:], os.environ["KEYDEX_EVENT"], os.environ["KEYDEX_MODE"], os.environ["KEYDEX_RESULT"]]
with (Path.home() / "hooklog").open("a") as out:
    print(json.dumps(entry),file=out)
if entry[0] == "recursive":
    cmd = subprocess.run([str(Path.home() / "keydex-bin"), "reload"],capture_output=True)
    (Path.home() / "recursion").write_text(str(cmd.returncode))
if entry[0] == "slow":
    (Path.home() / "slowpid").write_text(str(os.getpid()))
    time.sleep(15)
''')
        (root/"keydex-bin").symlink_to(sys.argv[1])
        env["PRIVATE_ENV"] = "private-env-text"
        def hooks(label):
            return "[hooks]\n" + "".join(f'{event} = ["record-hook", "{label}", "a b", "$HOME"]\n' for event in
                ("on_mode_enter", "on_mode_exit", "on_failure", "on_config_reload"))
        def logged():
            return [json.loads(line) for line in hooks_log.read_text().splitlines()] if hooks_log.exists() else []
        config.write_text(hooks("old"))
        run("config","check")
        daemon = spawn("daemon")
        until(running)
        run("query","monitors")
        run("run","grid","--dump")
        run("run","mode","secret-mode-name","--dry-run",ok=False)
        assert not logged()
        marker.unlink()
        run("toggle","hints","--strategy","contour")
        until(marker.exists)
        config.write_text(hooks("new"))
        run("reload")
        run("cancel")
        run("run","mode","secret-mode-name",ok=False)
        until(lambda: len(logged()) >= 6)
        entries = logged()
        assert [(x[0],x[3],x[4]) for x in entries] == [
            ("old","on_mode_enter","hints"),
            ("new","on_config_reload",""),
            ("old","on_mode_exit","hints"),
            ("new","on_mode_enter","mode"),
            ("new","on_mode_exit","mode"),
            ("new","on_failure","mode"),
        ], entries
        assert all(x[1:3]==["a b","$HOME"] for x in entries)
        assert "secret-mode-name" not in str(entries) and "private-env-text" not in str(entries)
        config.write_text(hooks("recursive"))
        run("reload")
        until(lambda: (root / "recursion").is_file())
        assert int((root / "recursion").read_text()) != 0
        config.write_text(hooks("slow"))
        run("reload")
        until(lambda: (root / "slowpid").is_file())
        t0 = time.monotonic()
        assert running() and time.monotonic() - t0 < 1
        with socket.socket(socket.AF_UNIX) as idle:
            idle.settimeout(3)
            idle.connect(str(sock))
            idle.sendall(b'["watch"')
            until(lambda: not Path(f"/proc/{(root/'slowpid').read_text()}/exe").exists())
            assert "Error" in json.loads(idle.makefile().readline())
        assert running()
        run("stop")
        assert daemon.wait(timeout=3) == 0
        sock.write_text("keep")
        run("daemon", ok=False)
        assert sock.read_text() == "keep"
        print("Daemon startup, mode switching, concurrent queries, safe error reporting, macros, reload, watch, cleanup and restart passed.")
    finally:
        for proc in processes:
            if proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=2)
PY
