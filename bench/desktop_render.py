#!/usr/bin/env python3
"""Spec 010: render fluidity of the desktop window while it is resized (real CEF, real window).

Opens the real desktop window on the existing X11 display with `NAUTAZ_PERF=1`, drives it
over its own socket (spec 009) and measures three phases:

  idle    -> the 4 spaces paint (local fixtures: CSS animation / canvas rAF / static pages)
  resize  -> the window width oscillates programmatically (X11 ConfigureWindow, ~60 Hz),
             crossing the 1/2 column threshold like a horizontal drag
  after   -> idle again

Per phase it reports the window's own `NAUTAZ_PERF` lines (frame interval, update, CEF
pump, texture uploads, longest gap between pumps, browser CPU), the CPU of the whole
process tree (browser + GPU + renderers) and the round trip of a socket request
(`space.list`), which is answered on the UI thread and therefore shows UI stalls.

No internet: fixtures are served on 127.0.0.1. Never uses Xephyr; the window stays open
only for the run (about 40 s). Needs python-xlib (resize) and a display.

Usage:
  export DISPLAY=${DISPLAY:-:0}
  python3 bench/desktop_render.py target/debug/nautaz --animated 1 --json out.json
"""
import argparse
import http.server
import json
import os
import pathlib
import socket
import statistics
import subprocess
import sys
import tempfile
import threading
import time

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "bench"))
from perf import CLK, checkout_relative, tree  # noqa: E402

ANIM = """<!doctype html><meta charset="utf-8"><title>anim</title>
<style>body{margin:0;height:100vh;overflow:hidden;background:linear-gradient(120deg,#0d2b33,#236f7a);font:24px sans-serif;color:#fff}
.b{position:absolute;width:160px;height:160px;border-radius:24px;background:#f3b33d;animation:m 2s linear infinite alternate}
.b:nth-child(2){top:300px;animation-duration:1.3s;background:#e5533d}.b:nth-child(3){top:520px;animation-duration:.9s;background:#8fd3c7}
@keyframes m{from{transform:translateX(0) rotate(0)}to{transform:translateX(1000px) rotate(360deg)}}</style>
<div class=b></div><div class=b></div><div class=b></div><p style="position:absolute;bottom:20px;left:20px">CSS animation</p>"""

CANVAS = """<!doctype html><meta charset="utf-8"><title>canvas</title>
<style>body{margin:0;overflow:hidden}</style><canvas id=c></canvas><script>
const c=document.getElementById('c'),x=c.getContext('2d');c.width=innerWidth;c.height=innerHeight;
function f(t){x.fillStyle='hsl('+(t/20%360)+',50%,20%)';x.fillRect(0,0,c.width,c.height);
for(let i=0;i<60;i++){x.fillStyle='hsl('+(i*6)+',70%,60%)';x.beginPath();
x.arc((Math.sin(t/700+i)*.45+.5)*c.width,(Math.cos(t/900+i*1.7)*.45+.5)*c.height,20+i%5*8,0,7);x.fill();}
requestAnimationFrame(f)}requestAnimationFrame(f);</script>"""

STATIC_DOC = "<!doctype html><meta charset='utf-8'><title>doc</title><style>body{font:16px/1.6 serif;max-width:900px;margin:40px auto;padding:0 24px}h1{font:700 36px sans-serif}code{background:#eee}</style><h1>Static document</h1>" + "".join(
    f"<h2>Section {i}</h2><p>Lorem ipsum dolor sit amet, <code>consectetur</code> adipiscing elit. "
    "Sed do eiusmod tempor incididunt ut labore et dolore magna aliqua. Ut enim ad minim veniam, "
    "quis nostrud exercitation ullamco laboris nisi ut aliquip ex ea commodo consequat.</p>"
    for i in range(1, 30))

STATIC_GRID = "<!doctype html><meta charset='utf-8'><title>grid</title><style>body{margin:0;font:14px sans-serif;background:#f6f8f7}nav{height:64px;background:#0d2b33;color:#fff;display:flex;align-items:center;padding:0 24px;font-size:22px}main{display:grid;grid-template-columns:repeat(4,1fr);gap:16px;padding:24px}.c{background:#fff;border-radius:12px;box-shadow:0 2px 8px #0002;padding:16px;height:140px}</style><nav>Static grid</nav><main>" + "".join(
    f"<div class=c><b>Card {i}</b><p>Static content block number {i}.</p></div>" for i in range(1, 25)) + "</main>"

PAGES = {"/anim": ANIM, "/canvas": CANVAS, "/doc": STATIC_DOC, "/grid": STATIC_GRID}


class Fixture(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        body = PAGES.get(self.path, "not found").encode()
        self.send_response(200 if self.path in PAGES else 404)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_):
        pass


def raw_request(path, method, params=None, timeout=30):
    """One request per connection, one JSON line each way (the daemon transport)."""
    request = {"id": "bench", "method": method}
    if params is not None:
        request["params"] = params
    with socket.socket(socket.AF_UNIX) as s:
        s.settimeout(timeout)
        s.connect(str(path))
        s.sendall((json.dumps(request) + "\n").encode())
        data = b""
        while not data.endswith(b"\n"):
            chunk = s.recv(65536)
            if not chunk:
                break
            data += chunk
    return json.loads(data)


def find_window(name="Nautaz Browser", timeout=30):
    from Xlib import X, display
    d = display.Display()
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        stack = [d.screen().root]
        while stack:
            w = stack.pop()
            try:
                if w.get_wm_name() == name:
                    return d, w
                stack.extend(w.query_tree().children)
            except Exception:
                pass
        time.sleep(0.2)
    raise SystemExit("window not found")


def unmaximize(d, w):
    """GNOME maximizes a window that nearly fills the monitor at map time and then ignores
    ConfigureWindow; drop _NET_WM_STATE_MAXIMIZED_{VERT,HORZ} first (EWMH client message)."""
    from Xlib import X, protocol
    state = d.intern_atom("_NET_WM_STATE")
    atoms = [d.intern_atom("_NET_WM_STATE_MAXIMIZED_VERT"), d.intern_atom("_NET_WM_STATE_MAXIMIZED_HORZ")]
    event = protocol.event.ClientMessage(window=w, client_type=state, data=(32, [0, atoms[0], atoms[1], 1, 0]))
    d.screen().root.send_event(event, event_mask=X.SubstructureRedirectMask | X.SubstructureNotifyMask)
    d.sync()


def tree_ticks(root):
    total = 0
    for pid in tree(root):
        try:
            fields = pathlib.Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
        except OSError:
            continue
        total += int(fields[11]) + int(fields[12])
        if pid == root:
            total += int(fields[13]) + int(fields[14])
    return total


class Prober(threading.Thread):
    """`space.list` every 100 ms: answered on the UI thread, so it shows UI stalls."""

    def __init__(self, sock):
        super().__init__(daemon=True)
        self.sock = sock
        self.stop = threading.Event()
        self.samples = []  # (t, rtt_ms)

    def run(self):
        while not self.stop.is_set():
            t = time.monotonic()
            try:
                raw_request(self.sock, "space.list", timeout=10)
                self.samples.append((t, (time.monotonic() - t) * 1000))
            except Exception:
                self.samples.append((t, 10000.0))
            self.stop.wait(0.1)


def pct(values, p):
    if not values:
        return None
    values = sorted(values)
    return round(values[max(0, min(len(values), int(-(-p * len(values) // 1))) - 1)], 2)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    parser.add_argument("--animated", type=int, default=1, help="animated spaces (0-4); the rest are static")
    parser.add_argument("--idle", type=float, default=6.0)
    parser.add_argument("--resize", type=float, default=10.0)
    parser.add_argument("--after", type=float, default=4.0)
    parser.add_argument("--position", default="0,1100", help="window x,y on the root window")
    parser.add_argument("--label", default="")
    parser.add_argument("--json")
    parser.add_argument("--env", action="append", default=[], help="extra KEY=VALUE for the window")
    parser.add_argument("--canopy", action="store_true",
                        help="spec 015: grid + page rulers + a ruler + drawings on every space")
    options = parser.parse_args()
    binary = os.path.abspath(options.binary)
    if not os.environ.get("DISPLAY"):
        print("GAP needs an X11 display")
        return 2
    work = pathlib.Path(tempfile.mkdtemp(prefix="nz-dr-"))
    os.chmod(work, 0o700)
    sock = work / "w.sock"
    env = dict(os.environ, NAUTAZ_ARTIFACTS=str(work / "artifacts"), NAUTAZ_CONFIG_DIR=str(work / "config"),
               NAUTAZ_PERF="1", NAUTAZ_PERF_WINDOW_MS="1000", NAUTAZ_LOG="warn")
    for item in options.env:
        key, _, value = item.partition("=")
        env[key] = value
    libdir = os.path.dirname(binary)
    if os.path.exists(os.path.join(libdir, "libcef.so")):
        env["LD_LIBRARY_PATH"] = libdir + os.pathsep + env.get("LD_LIBRARY_PATH", "")
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Fixture)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    base = f"http://127.0.0.1:{server.server_address[1]}"
    animated = ["/anim", "/canvas", "/anim", "/canvas"][: options.animated]
    pages = animated + ["/doc", "/grid", "/doc", "/grid"][: 4 - len(animated)]

    log = open(work / "window.err", "wb")
    process = subprocess.Popen([binary, "--socket", str(sock)], stdin=subprocess.PIPE, stdout=subprocess.DEVNULL,
                               stderr=log, env=env)
    result = {"label": options.label, "binary": checkout_relative(binary), "pages": pages, "env": options.env,
              "canopy": options.canopy}
    try:
        end = time.monotonic() + 30
        while time.monotonic() < end:
            try:
                if raw_request(sock, "capabilities", timeout=5).get("ok"):
                    break
            except OSError:
                time.sleep(0.2)
        for page in pages:
            created = raw_request(sock, "space.create", {"viewport": {"width": 1280, "height": 800}})
            space = created["result"]["space"] if isinstance(created.get("result"), dict) and "space" in created["result"] else created["result"]["id"]
            raw_request(sock, "navigate", {"space": space, "url": base + page})
            raw_request(sock, "wait", {"space": space, "condition": {"kind": "load"}, "timeoutMs": 20000})
            if options.canopy:
                for params in ({"action": "grid", "size": 8}, {"action": "pageRulers"},
                               {"action": "ruler", "from": {"x": 40, "y": 200}, "to": {"x": 640, "y": 200}},
                               {"action": "draw", "shape": "rect", "x": 60, "y": 260, "width": 400, "height": 160},
                               {"action": "draw", "shape": "arrow", "from": {"x": 700, "y": 120}, "to": {"x": 470, "y": 300}},
                               {"action": "draw", "shape": "text", "x": 700, "y": 80, "text": "Canopy"}):
                    reply = raw_request(sock, "canopy", {"space": space, **params})
                    assert reply.get("ok"), reply
        d, w = find_window()
        x, y = (int(v) for v in options.position.split(","))
        unmaximize(d, w)
        time.sleep(0.5)
        w.configure(x=x, y=y, width=1400, height=900)
        d.sync()
        time.sleep(2.0)
        prober = Prober(sock)
        prober.start()
        phases = []

        def phase(name, seconds, action=None):
            start_t, start_wall, ticks = time.monotonic(), time.time(), tree_ticks(process.pid)
            if action:
                action(seconds)
            else:
                time.sleep(seconds)
            elapsed = time.monotonic() - start_t
            phases.append({"name": name, "t0": start_t, "t1": time.monotonic(), "wall0": start_wall,
                           "wall1": time.time(),
                           "treeCpuPct": round((tree_ticks(process.pid) - ticks) / CLK / elapsed * 100, 1)})

        def resize(seconds):
            end = time.monotonic() + seconds
            width, step = 1400, -20
            unmaximize(d, w)
            while time.monotonic() < end:
                width += step
                if width <= 800 or width >= 1400:
                    step = -step
                w.configure(width=width, height=900)
                d.sync()
                time.sleep(1 / 60)
            w.configure(width=1400, height=900)
            d.sync()

        phase("idle", options.idle)
        phase("resize", options.resize, resize)
        phase("after", options.after)
        prober.stop.set()
        prober.join()
        raw_request(sock, "shutdown")
        process.wait(timeout=20)
    finally:
        if process.poll() is None:
            process.terminate()
            try:
                process.wait(timeout=10)
            except subprocess.TimeoutExpired:
                process.kill()
        server.shutdown()
        log.close()

    lines = []
    for line in (work / "window.err").read_text(errors="replace").splitlines():
        if line.startswith('{"') and '"perf":"desktop"' in line:
            lines.append(json.loads(line))
    out = []
    for p in phases:
        # Windows that ended inside the phase (each line's `t` is its end, epoch ms).
        inside = [l for l in lines if p["wall0"] * 1000 + l["windowMs"] <= l["t"] <= p["wall1"] * 1000 + 200]
        rtts = [rtt for t, rtt in prober.samples if p["t0"] <= t <= p["t1"]]

        def agg(key, field, how):
            values = [l[key][field] for l in inside]
            return round(how(values), 2) if values else None

        out.append({
            "phase": p["name"],
            "windows": len(inside),
            "fps": round(statistics.mean(l["fps"] for l in inside), 1) if inside else None,
            "intervalMs": {"p50": agg("intervalMs", "p50", statistics.median),
                           "p95": agg("intervalMs", "p95", max), "max": agg("intervalMs", "max", max)},
            "updateMs": {"p50": agg("updateMs", "p50", statistics.median),
                         "p95": agg("updateMs", "p95", max), "max": agg("updateMs", "max", max)},
            "pumpMs": {"p50": agg("pumpMs", "p50", statistics.median), "max": agg("pumpMs", "max", max)},
            "uploadMsPerFrame": {"p50": agg("uploadMs", "p50", statistics.median),
                                 "p95": agg("uploadMs", "p95", max), "max": agg("uploadMs", "max", max)},
            "uploadsPerSec": round(statistics.mean(l["uploadsPerSec"] for l in inside), 1) if inside else None,
            "uploadMBPerSec": round(statistics.mean(l["uploadMBPerSec"] for l in inside), 1) if inside else None,
            "pumpGapMaxMs": max((l["pumpGapMaxMs"] for l in inside), default=None),
            "browserCpuPct": round(statistics.mean(l["cpuPct"] for l in inside if l["cpuPct"] is not None), 1) if inside else None,
            "treeCpuPct": p["treeCpuPct"],
            "widths": sorted({l["size"][0] for l in inside}),
            "rttMs": {"n": len(rtts), "p50": pct(rtts, 0.5), "p95": pct(rtts, 0.95), "max": pct(rtts, 1.0)},
        })
    result["phases"] = out
    text = json.dumps(result, indent=1)
    print(text)
    if options.json:
        pathlib.Path(options.json).write_text(text + "\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
