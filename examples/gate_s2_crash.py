#!/usr/bin/env python3
"""Gate: renderer crash recovery.

1. `navigate chrome://crash` is attempted first; the protocol only allows HTTP(S), so
   a typed rejection is expected (recorded, not a failure).
2. The renderer is crashed from outside with SIGKILL on the renderer processes forked
   by this gate's own `nautaz serve` zygote (never any other process on the machine).
   Expected: `status` reports the crash (phase `failed` or a crash marker), probes fail
   with a typed error instead of hanging, and the space is usable again after
   `navigate` (or `reload`).

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug DISPLAY=${DISPLAY:-:1}
  python3 examples/gate_s2_crash.py $PWD/target/debug/nautaz
"""
import json
import os
import pathlib
import signal
import time

from gate_common import Daemon, Fixture, run_gate, wait_until

PAGE = "<!doctype html><meta charset='utf-8'><title>Alive</title><p id='ok'>alive</p><button>Go</button>"


def _tree():
    children, cmd = {}, {}
    for entry in pathlib.Path("/proc").iterdir():
        if not entry.name.isdigit():
            continue
        try:
            stat = (entry / "stat").read_text()
            ppid = int(stat.rsplit(")", 1)[1].split()[1])
            argv = (entry / "cmdline").read_bytes().split(b"\0")
        except (OSError, ValueError, IndexError):
            continue
        children.setdefault(ppid, []).append(int(entry.name))
        cmd[int(entry.name)] = argv
    return children, cmd


def renderers(root_pid):
    """Renderers are forked by the sandboxed zygote and keep its argv (`--type=zygote`),
    so they are found by position: serve -> zygote -> zygote(sandboxed) -> renderer."""
    children, cmd = _tree()
    found = []
    for zygote in children.get(root_pid, []):
        argv = cmd.get(zygote, [])
        if b"--type=zygote" not in argv or b"--no-zygote-sandbox" in argv:
            continue
        for sandboxed in children.get(zygote, []):
            for pid in children.get(sandboxed, []):
                if b"--type=zygote" in cmd.get(pid, []):
                    found.append(pid)
    return found


def body(session, r):
    fx = Fixture({"/a": PAGE, "/b": PAGE.replace("Alive", "Again")})
    d = Daemon(session)
    assert d.ready(), d.stderr_path.read_text()
    space = d.create_space(600, 400)
    try:
        d.goto(space, fx.base + "/a")
        ok, res = d.try_call("navigate", {"space": space, "url": "chrome://crash"})
        r.check("chrome://crash is rejected by URL policy with a typed error", not ok and res.get("code"), res)
        print(f"info: chrome://crash -> {res}")
        before = d.status(space)

        pids = renderers(d.process.pid)
        r.check("found renderer process(es) under this daemon", bool(pids), pids)
        print(f"info: killing renderer pids {pids}")
        for pid in pids:
            os.kill(pid, signal.SIGKILL)
        time.sleep(1.0)

        status = d.status(space)
        crash_marker = status["phase"] == "failed" or any(
            k in json.dumps(status).lower() for k in ("crash", "terminated", "renderer_gone", "rendererGone".lower())
        )
        print(f"info: status after kill phase={status['phase']} keys={sorted(status.keys())}")
        if crash_marker:
            r.check("status reports the renderer crash", True)
        else:
            r.check("status reports the renderer crash (phase failed / crash marker)", False,
                    {"phase": status["phase"], "before": before["phase"], "url": status["url"]})
        t0 = time.monotonic()
        probe = d.try_call("snapshot", {"space": space}, timeout=30)
        elapsed = time.monotonic() - t0
        r.check("probe on crashed renderer returns a typed error (no hang: <= probe timeout 5 s + 1.5 s)",
                not probe[0] and probe[1].get("code") and elapsed < 6.5, {"reply": probe, "s": round(elapsed, 2)})
        r.check("probe on crashed renderer fails fast (< 1 s) with RENDERER_CRASHED",
                not probe[0] and probe[1].get("code") == "RENDERER_CRASHED" and elapsed < 1.0,
                {"reply": probe, "s": round(elapsed, 2)})
        print(f"info: snapshot after crash ok={probe[0]} code={None if probe[0] else probe[1].get('code')} in {elapsed:.2f}s")
        w = d.try_call("wait", {"space": space, "condition": {"kind": "text", "text": "alive"}, "timeoutMs": 2000}, timeout=30)
        r.check("wait on crashed renderer does not report a false match", not (w[0] and w[1].get("matched")), w)
        print(f"info: wait after crash -> {w}")

        # Recovery
        nav = d.try_call("navigate", {"space": space, "url": fx.base + "/b"})
        r.check("navigate accepted after the crash", nav[0], nav)
        recovered = wait_until(lambda: (lambda s: s if s["phase"] in ("loaded", "failed") and "/b" in s["url"] else None)(d.status(space)), 15)
        r.check("space loads a new page after the crash", recovered and recovered["phase"] == "loaded" and recovered["title"] == "Again",
                recovered)
        snap = d.try_call("snapshot", {"space": space})
        r.check("snapshot works after recovery", snap[0] and snap[1]["count"] > 0, snap)
        waited = d.try_call("wait", {"space": space, "condition": {"kind": "text", "text": "alive"}, "timeoutMs": 3000})
        r.check("wait works after recovery", waited[0] and waited[1]["matched"], waited)
        r.check("new renderer process exists", bool(renderers(d.process.pid)))
        other = d.create_space(400, 300)
        d.goto(other, fx.base + "/a")
        r.check("daemon still creates and loads new spaces", d.status(other)["phase"] == "loaded")
        r.check("daemon process survived the renderer crash", d.process.poll() is None)
    finally:
        d.shutdown()
        fx.close()


if __name__ == "__main__":
    run_gate("renderer-crash", body)
