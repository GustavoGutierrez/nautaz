#!/usr/bin/env python3
"""Desktop mosaic maximize/restore E2E with real CEF (`layout` command).

Opens the real desktop window (brief, on the existing display) with three spaces:
  A: visible counter + CSS animation    B: setInterval DOM counter + active `record`
  C: a page with a button
Then `layout maximize A` and checks, while A is maximized, that the hidden spaces keep
running at full speed: B's counter rate (3 s before vs 3 s during), B's frameGeneration,
a fresh screenshot of B, `wait`/`act` on C and B's recording counters. Captures the window
(ImageMagick `import -window`) in grid and maximized modes, covers the human path
(`ui.layout`, source:user, last action wins), F38 evidence logging, `fitViewport:true`
(lease-gated, viewport fitted and restored) and the no-desktop no-op in `--service` stdin
and headless `serve`.

Needs a binary built with `--features desktop,recording`. Never pass --xephyr.

Usage:
  export DISPLAY=${DISPLAY:-:0}
  python3 examples/e2e_s3_layout.py $PWD/target/debug/nautaz
"""
import argparse
import http.server
import json
import os
import pathlib
import queue
import re
import socket
import subprocess
import sys
import threading
import time

PAGE_A = """<!doctype html><meta charset="utf-8"><title>a=0</title>
<style>body{margin:0;font:64px sans-serif;background:#eef6f3}
#n{position:absolute;left:40px;top:40px}
#spin{position:absolute;left:40px;top:220px;width:160px;height:160px;background:#236f7a;
 animation:spin 1.2s linear infinite}@keyframes spin{to{transform:rotate(360deg)}}</style>
<div id="n">A 0</div><div id="spin"></div>
<script>let n=0;setInterval(()=>{n++;document.getElementById('n').textContent='A '+n;
document.title='a='+n},100);</script>"""

PAGE_B = """<!doctype html><meta charset="utf-8"><title>b=0</title>
<style>body{margin:0;font:120px monospace;background:#fff8e6}#n{position:absolute;left:40px;top:40px}</style>
<div id="n">0</div>
<script>let n=0;setInterval(()=>{n++;document.getElementById('n').textContent=String(n);
document.title='b='+n},50);</script>"""

PAGE_C = """<!doctype html><meta charset="utf-8"><title>c</title>
<style>body{font:24px sans-serif}button{font-size:32px;padding:16px}</style>
<h1>Space C</h1><button id="go" onclick="document.title='clicked';
document.body.insertAdjacentHTML('beforeend','<p id=done>done</p>')">Go</button>"""


class Fixture(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        body = {"/a": PAGE_A, "/b": PAGE_B}.get(self.path, PAGE_C).encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_):
        pass


def wait_until(fn, timeout=20.0, interval=0.1):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        value = fn()
        if value:
            return value
        time.sleep(interval)
    return None


class Results:
    def __init__(self):
        self.items = []

    def check(self, name, condition, detail=""):
        self.items.append((name, bool(condition)))
        suffix = f"  [{detail}]" if detail and not condition else ""
        print(("PASS " if condition else "FAIL ") + name + suffix, flush=True)


class Stdin:
    """One nautaz process driven over stdin/stdout JSON lines."""

    def __init__(self, args, env, log):
        self.process = subprocess.Popen(
            args, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=open(log, "wb"),
            text=True, bufsize=1, env=env,
        )
        self.replies = queue.Queue()
        self.counter = 0
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self):
        for line in self.process.stdout:
            try:
                self.replies.put(json.loads(line))
            except ValueError:
                print("non-JSON stdout:", line, file=sys.stderr)

    def raw(self, method, params=None, timeout=60):
        self.counter += 1
        request = {"id": str(self.counter), "method": method}
        if params is not None:
            request["params"] = params
        self.process.stdin.write(json.dumps(request) + "\n")
        self.process.stdin.flush()
        reply = self.replies.get(timeout=timeout)
        assert reply["id"] == str(self.counter), reply
        return reply

    def call(self, method, params=None):
        reply = self.raw(method, params)
        assert reply["ok"], (method, params, reply)
        return reply["result"]

    def stop(self):
        if self.process.poll() is None:
            try:
                self.raw("shutdown", timeout=10)
            except Exception:  # noqa: BLE001 - best effort
                pass
            try:
                self.process.wait(timeout=15)
            except subprocess.TimeoutExpired:
                self.process.kill()
                self.process.wait()


def window_id(title="Nautaz Browser"):
    out = subprocess.run(["xwininfo", "-root", "-tree"], capture_output=True, text=True).stdout
    for line in out.splitlines():
        if f'"{title}"' in line:
            match = re.search(r"(0x[0-9a-f]+)", line)
            if match:
                return match.group(1)
    return None


def capture(path):
    wid = window_id()
    if not wid:
        return False
    subprocess.run(["import", "-window", wid, str(path)], capture_output=True, check=False)
    return path.exists() and path.stat().st_size > 0


def counter(title, prefix):
    try:
        return int(title.split("=", 1)[1]) if title.startswith(prefix) else None
    except (IndexError, ValueError):
        return None


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    args = parser.parse_args()
    binary = pathlib.Path(args.binary).resolve()
    display = os.environ.get("DISPLAY")
    if not display:
        raise SystemExit("no display: export DISPLAY (desktop mode opens a real window)")
    session = pathlib.Path(f"/tmp/nautaz-e2e-layout-{os.getpid()}")
    session.mkdir(mode=0o700)
    for sub in ("home", "tmp", "artifacts", "config", "sockets"):
        (session / sub).mkdir(mode=0o700)
    (session / "sockets").chmod(0o700)
    print(f"session: {session}", flush=True)
    env = os.environ.copy()
    env.update({
        "LD_LIBRARY_PATH": str(binary.parent),
        "HOME": str(session / "home"),
        "TMPDIR": str(session / "tmp"),
        "XDG_CONFIG_HOME": str(session / "home" / ".config"),
        "XDG_CACHE_HOME": str(session / "home" / ".cache"),
        "NAUTAZ_ARTIFACTS": str(session / "artifacts"),
        "NAUTAZ_CONFIG_DIR": str(session / "config"),
    })
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Fixture)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    base = f"http://127.0.0.1:{server.server_port}"
    r = Results()
    metrics = {}

    app = Stdin([str(binary)], env, session / "desktop.log")
    try:
        caps = app.call("capabilities")
        layout_caps = caps.get("layout", {})
        r.check("capabilities lists layout and reports desktop:true",
                "layout" in caps.get("commands", []) and layout_caps.get("desktop") is True, layout_caps)
        r.check("capabilities.layout: presentation default, fitViewport opt-in lease-gated, background running",
                layout_caps.get("defaultPolicy") == "presentation"
                and layout_caps.get("fitViewport", {}).get("leaseGated") is True
                and layout_caps.get("hiddenSpacesThrottled") is False, layout_caps)

        spaces = {}
        for name in "abc":
            spaces[name] = app.call("space.create", {"viewport": {"width": 1280, "height": 800}})["space"]
            app.call("navigate", {"space": spaces[name], "url": f"{base}/{name}"})
        a, b, c = spaces["a"], spaces["b"], spaces["c"]
        for name, space in spaces.items():
            app.call("wait", {"space": space, "condition": {"kind": "load"}, "timeoutMs": 15000})
        r.check("window 'Nautaz Browser' is mapped", wait_until(window_id, 20), "")
        record = app.call("record", {"space": b, "action": "start", "fps": 10, "maxDurationMs": 60000})
        r.check("record started on B", record.get("recording", {}).get("state") == "recording", record)
        evidence = app.call("evidence", {"space": a, "action": "start"})
        r.check("F38 evidence started on A", evidence.get("active") is True, evidence)

        status = app.call("layout", {"action": "status"})
        r.check("layout status starts in grid", status.get("mode") == "grid" and status.get("fitViewport") is False, status)
        time.sleep(1.5)
        grid_png = session / "grid.png"
        r.check("window capture in grid mode", capture(grid_png), grid_png)

        def sample(seconds=3.0):
            first_b = app.call("status", {"space": b})
            first_a = app.call("status", {"space": a})
            rec0 = app.call("record", {"space": b, "action": "status"})
            t0 = time.monotonic()
            time.sleep(seconds)
            last_b = app.call("status", {"space": b})
            last_a = app.call("status", {"space": a})
            rec1 = app.call("record", {"space": b, "action": "status"})
            elapsed = time.monotonic() - t0
            rate = lambda s0, s1, p: (counter(s1["title"], p) - counter(s0["title"], p)) / elapsed
            return {
                "bRate": rate(first_b, last_b, "b="),
                "aRate": rate(first_a, last_a, "a="),
                "bFrames": (last_b["frameGeneration"] - first_b["frameGeneration"]) / elapsed,
                "bEncoded": rec_count(rec1) - rec_count(rec0),
                "bEncodedTotal": rec_count(rec1),
            }

        def rec_count(value):
            rec = value.get("recording", value)
            return int(rec.get("encoded", rec.get("captured", 0)) or 0)

        before = sample()
        metrics["grid"] = before
        print(f"info: grid {json.dumps(before)}", flush=True)

        maximized = app.call("layout", {"action": "maximize", "space": a})
        r.check("agent maximize A applies (presentation only, no viewport change)",
                maximized.get("applied") is True and maximized.get("mode") == "maximized"
                and maximized.get("space") == a and maximized.get("viewportChanges") == []
                and maximized.get("by") == "agent", maximized)
        status_a = app.call("status", {"space": a})
        status_b = app.call("status", {"space": b})
        r.check("status.layout marks A maximized and B not",
                status_a.get("layout", {}).get("maximized") is True
                and status_b.get("layout", {}).get("maximized") is False, (status_a.get("layout"), status_b.get("layout")))
        r.check("A viewport untouched by presentation maximize",
                status_a["viewport"] == {"width": 1280, "height": 800}, status_a["viewport"])
        time.sleep(1.0)
        max_png = session / "maximized.png"
        r.check("window capture in maximized mode", capture(max_png), max_png)

        during = sample()
        metrics["maximized"] = during
        print(f"info: maximized {json.dumps(during)}", flush=True)
        ratio = during["bRate"] / before["bRate"] if before["bRate"] else 0
        metrics["bRateRatio"] = ratio
        r.check("hidden B counter keeps its rate while A is maximized (>= 80 % of grid)",
                ratio >= 0.8 and during["bRate"] > 10, f"before={before['bRate']:.2f}/s during={during['bRate']:.2f}/s")
        r.check("hidden B frameGeneration keeps rising", during["bFrames"] > 5, during["bFrames"])
        r.check("hidden B recording keeps encoding frames", during["bEncoded"] > 10, during)
        r.check("maximized A keeps running", during["aRate"] > 5, during["aRate"])

        gen = app.call("status", {"space": b})["frameGeneration"]
        shot1 = app.call("screenshot", {"space": b, "minGeneration": gen})
        time.sleep(0.5)
        shot2 = app.call("screenshot", {"space": b, "minGeneration": gen + 1})
        same = pathlib.Path(shot1["path"]).read_bytes() == pathlib.Path(shot2["path"]).read_bytes()
        r.check("screenshot of hidden B works and the counter changed between captures",
                pathlib.Path(shot2["path"]).exists() and not same, (shot1.get("path"), shot2.get("path")))
        metrics["bScreenshot"] = shot2["path"]

        waited = app.call("wait", {"space": c, "condition": {"kind": "selector", "selector": "#go"}, "timeoutMs": 5000})
        snap = app.call("snapshot", {"space": c, "role": "button"})
        button = next(n for n in snap["nodes"] if n.get("role") == "button")
        acted = app.call("act", {"space": c, "action": {"kind": "click", "ref": button["ref"]},
                                 "wait": {"kind": "selector", "selector": "#done"}, "timeoutMs": 5000})
        r.check("wait + act on hidden C work while A is maximized",
                waited.get("matched") is True and acted.get("wait", {}).get("matched", True) is not False
                and app.call("status", {"space": c})["title"] == "clicked", (waited, acted.get("wait")))

        # Human path (same engine call as the tile button / Esc / strip): last action wins.
        user = app.call("ui.layout", {"action": "maximize", "space": b})
        r.check("user switches the maximized space to B (source:user)",
                user.get("space") == b and user.get("by") == "user" and user.get("source") == "user", user)
        agent = app.call("layout", {"action": "maximize", "space": a})
        r.check("agent action after the user wins (A maximized, source:agent)",
                agent.get("space") == a and agent.get("source") == "agent", agent)
        time.sleep(0.6)
        max_b_png = session / "maximized-switched.png"
        app.call("ui.layout", {"action": "maximize", "space": c})
        time.sleep(0.8)
        capture(max_b_png)
        app.call("layout", {"action": "maximize", "space": a})

        restored = app.call("layout", {"action": "restore"})
        r.check("layout restore returns to grid", restored.get("mode") == "grid" and restored.get("changed") is True, restored)
        time.sleep(1.0)
        restored_png = session / "restored.png"
        r.check("window capture after restore", capture(restored_png), restored_png)

        app.call("evidence", {"space": a, "action": "stop"})
        exported = app.call("evidence", {"space": a, "action": "export"})
        timeline = pathlib.Path(exported["timeline"]).read_text()
        ops = [e.get("op") for e in json.loads(timeline).get("entries", []) if isinstance(e, dict)]
        r.check("F38 evidence of A logs the layout commands (maximize + restore)",
                ops.count("layout") >= 2, ops[-12:])

        # fitViewport: lease-gated, fits the viewport and restores it.
        lease = app.call("space.claim", {"space": a, "owner": "e2e", "ttlMs": 60000})["lease"]
        denied = app.raw("layout", {"action": "maximize", "space": a, "fitViewport": True})
        r.check("fitViewport without the lease is rejected (LEASE_REQUIRED)",
                not denied["ok"] and denied["error"]["code"] == "LEASE_REQUIRED", denied)
        plain = app.call("layout", {"action": "maximize", "space": a})
        r.check("presentation maximize needs no lease even with a lease active", plain.get("applied") is True, plain)
        fit = app.call("layout", {"action": "maximize", "space": a, "fitViewport": True, "lease": lease})
        fitted = fit.get("fittedViewport")
        status_fit = app.call("status", {"space": a})
        r.check("fitViewport resizes A to the maximized area",
                fit.get("fitViewport") is True and fitted and status_fit["viewport"] == fitted
                and fitted != {"width": 1280, "height": 800}, (fit, status_fit["viewport"]))
        metrics["fittedViewport"] = fitted
        app.call("wait", {"space": a, "condition": {"kind": "load"}, "timeoutMs": 3000})
        time.sleep(1.0)
        fit_png = session / "maximized-fit.png"
        capture(fit_png)
        shot = app.call("screenshot", {"space": a})
        r.check("screenshot after fit has the fitted size", shot.get("width") == fitted["width"]
                and shot.get("height") == fitted["height"], shot)
        back = app.call("layout", {"action": "restore"})
        status_back = app.call("status", {"space": a})
        r.check("restore puts the previous viewport back",
                status_back["viewport"] == {"width": 1280, "height": 800}
                and back.get("viewportChanges", [{}])[0].get("reason") == "restore", (back, status_back["viewport"]))
        app.call("space.release", {"space": a, "lease": lease})

        # Closing the maximized space falls back to the grid.
        app.call("layout", {"action": "maximize", "space": c})
        app.call("space.close", {"space": c})
        after_close = app.call("layout", {"action": "status"})
        r.check("closing the maximized space returns to grid", after_close.get("mode") == "grid", after_close)
        rec_stop = app.call("record", {"space": b, "action": "stop"}).get("recording", {})
        metrics["bRecordingStop"] = {k: rec_stop.get(k) for k in ("encoded", "captured", "dropped", "durationMs", "path")}
        r.check("B recording stops cleanly with frames", (rec_stop.get("encoded") or 0) > 30, rec_stop)
    finally:
        app.stop()

    # No desktop: stdin --service and headless serve answer an explicit no-op.
    service = Stdin([str(binary), "--service"], env, session / "service.log")
    try:
        space = service.call("space.create", {})["space"]
        noop = service.call("layout", {"action": "maximize", "space": space})
        r.check("--service: layout maximize is a no-op (applied:false, NO_DESKTOP)",
                noop.get("applied") is False and noop.get("reason") == "NO_DESKTOP", noop)
        caps = service.call("capabilities")
        r.check("--service: capabilities.layout.desktop=false", caps.get("layout", {}).get("desktop") is False, caps.get("layout"))
        st = service.call("status", {"space": space})
        r.check("--service: status.layout reports grid without desktop",
                st.get("layout", {}).get("desktop") is False and st["layout"]["mode"] == "grid", st.get("layout"))
        plan = service.call("plan", {"space": space, "steps": [
            {"op": "layout", "action": "maximize"}, {"op": "layout", "action": "status", "as": "l"},
            {"op": "layout", "action": "restore"}]})
        r.check("--service: plan layout steps succeed as no-ops",
                plan.get("ok", True) is not False and all(s.get("ok") for s in plan.get("steps", [])), plan)
    finally:
        service.stop()

    headless_env = {k: v for k, v in env.items() if k not in ("DISPLAY", "WAYLAND_DISPLAY")}
    sock = session / "sockets" / "headless.sock"
    serve = subprocess.Popen([str(binary), "serve", "--headless", "--socket", str(sock)],
                             stdin=subprocess.DEVNULL, stdout=open(session / "serve.out", "wb"),
                             stderr=open(session / "serve.err", "wb"), env=headless_env)
    try:
        wait_until(sock.exists, 25)
        cli = subprocess.run([str(binary), "cli", "layout", '{"action":"maximize","space":"x","fitViewport":true}',
                              "--socket", str(sock)], capture_output=True, text=True, env=headless_env, timeout=30)
        reply = json.loads(cli.stdout or "{}")
        result = reply.get("result", reply)
        r.check("headless serve: cli layout is a no-op (applied:false, NO_DESKTOP), exit 0",
                cli.returncode == 0 and result.get("applied") is False and result.get("reason") == "NO_DESKTOP",
                (cli.returncode, cli.stdout, cli.stderr))
        subprocess.run([str(binary), "cli", "shutdown", "--socket", str(sock)], capture_output=True,
                       env=headless_env, timeout=30)
        serve.wait(timeout=15)
    finally:
        if serve.poll() is None:
            serve.kill()
            serve.wait()
    server.shutdown()

    (session / "metrics.json").write_text(json.dumps(metrics, indent=2))
    passed = sum(1 for _, ok in r.items if ok)
    print(f"metrics: {json.dumps(metrics)}")
    print(f"screenshots: {session}/grid.png {session}/maximized.png {session}/maximized-switched.png "
          f"{session}/maximized-fit.png {session}/restored.png")
    print(f"RESULT {passed}/{len(r.items)}")
    sys.exit(0 if passed == len(r.items) else 1)


if __name__ == "__main__":
    main()
