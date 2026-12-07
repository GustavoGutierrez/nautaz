#!/usr/bin/env python3
"""Spec 016: UI fluidity of the desktop window WHILE agents run commands (real CEF, real window).

Opens the real desktop window on the existing X11 display with `NAUTAZ_PERF=1`, four spaces
in the mosaic (an always-animated CSS + canvas page, a landing page with calls to action, a
long document and a card grid) and replays the command mix of the guided tour
(`docs/demos/demo_paseo_nautaz.py`) over the window's own socket: agent-cursor glides,
`snapshot`, `hover`/`click`/`act` by ref, the Canopy tools (find, inspect, measure, color,
font, xray, highlight, draw, laser), screenshots (viewport/fullPage/hideOverlays), `metrics`,
`text`, `wait`, `scrollBy` and `pdf`. A second client moves the agent cursor over the animated
space in parallel (like the tour's ambient threads).

Measured:
  * per command: socket round trip (`rttMs`) by method;
  * the window's own `NAUTAZ_PERF` lines: frame interval (max = longest UI frame gap),
    time in `update`, and (spec 016 builds) `commandSliceMs` (UI time spent in command
    work per frame) and `commandBlockMs` (longest single slice of each command);
  * an ffmpeg x11grab of the window by id (30 fps; its own contents, not the screen) + `freezedetect`: since one space animates
    continuously, any frozen stretch of the whole window is a UI stall. Freezes are reported
    as a distribution (count, p50, max, total) at d=0.1 s.

No internet. Never uses Xephyr; the window stays open only for the run. Needs python-xlib,
ffmpeg and a display. The window keeps its placement (the person may watch it).

Usage:
  export DISPLAY=${DISPLAY:-:0}
  python3 bench/desktop_commands.py target/release/nautaz --rounds 4 --json out.json --video out.mp4
  python3 bench/desktop_commands.py /usr/bin/nautaz --label installed-0.1.4   # baseline
"""
import argparse
import http.server
import json
import math
import os
import pathlib
import re
import shutil
import socket
import statistics
import subprocess
import sys
import tempfile
import threading
import time

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "bench"))
from desktop_render import raw_request, unmaximize, tree_ticks  # noqa: E402
from perf import CLK, checkout_relative  # noqa: E402

ANIM = """<!doctype html><meta charset="utf-8"><title>anim</title><style>
body{margin:0;height:100vh;overflow:hidden;background:#0d2b33;color:#fff;font:600 28px sans-serif}
canvas{position:fixed;inset:0}.b{position:absolute;width:120px;height:120px;border-radius:28px;opacity:.85;
animation:m 2.6s ease-in-out infinite alternate}.b:nth-of-type(1){top:120px;background:#f3b33d}
.b:nth-of-type(2){top:340px;animation-duration:1.7s;background:#e5533d}.b:nth-of-type(3){top:560px;animation-duration:1.1s;background:#8fd3c7}
@keyframes m{from{transform:translateX(40px) rotate(0)}to{transform:translateX(1080px) rotate(360deg)}}</style>
<canvas id=c></canvas><div class=b></div><div class=b></div><div class=b></div><script>
const c=document.getElementById('c'),x=c.getContext('2d');c.width=innerWidth;c.height=innerHeight;
function f(t){x.fillStyle='rgba(13,43,51,.25)';x.fillRect(0,0,c.width,c.height);
for(let i=0;i<48;i++){x.fillStyle='hsl('+(i*7+t/30)%360+',70%,60%)';x.beginPath();
x.arc((Math.sin(t/900+i)*.45+.5)*c.width,(Math.cos(t/1100+i*1.7)*.45+.5)*c.height,8+i%5*6,0,7);x.fill();}
requestAnimationFrame(f)}requestAnimationFrame(f);</script>"""

LANDING = """<!doctype html><html lang="en"><meta charset="utf-8"><title>landing</title><style>
body{margin:0;font:18px/1.5 sans-serif;color:#10242a;background:#f6f8f7}
nav{display:flex;gap:28px;padding:18px 40px;background:#0d2b33}nav a{color:#fff;text-decoration:none}
header{padding:80px 40px}h1{font:700 54px/1.1 Georgia,serif;margin:0 0 24px}
.cta{display:inline-block;padding:16px 28px;margin-right:24px;border-radius:12px;background:#e5533d;color:#fff;border:0;font-size:18px}
.cta.alt{background:#236f7a}section{padding:24px 40px;max-width:900px}#out{font-weight:700}</style>
<nav><a href="#a">Product</a><a href="#b">Pricing</a><a href="#c">Docs</a><a href="#d">Blog</a></nav>
<header><h1>Ship calmer interfaces</h1><button class=cta id=start onclick="document.getElementById('out').textContent='started '+Date.now()">Start now</button>
<button class="cta alt" id=more onclick="document.getElementById('out').textContent='more '+Date.now()">Learn more</button>
<p id=out>idle</p></header>""" + "".join(
    f"<section><h2>Section {i}</h2><p>Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod "
    "tempor incididunt ut labore et dolore magna aliqua. Ut enim ad minim veniam, quis nostrud exercitation.</p></section>"
    for i in range(1, 25)) + "</html>"

DOC = "<!doctype html><meta charset='utf-8'><title>doc</title><style>body{font:16px/1.6 serif;max-width:900px;margin:40px auto;padding:0 24px}h1{font:700 36px sans-serif}</style><h1>Static document</h1>" + "".join(
    f"<h2>Section {i}</h2><p>Lorem ipsum dolor sit amet, consectetur adipiscing elit. Sed do eiusmod tempor incididunt "
    "ut labore et dolore magna aliqua. Ut enim ad minim veniam, quis nostrud exercitation ullamco laboris.</p>"
    for i in range(1, 40))

GRID = "<!doctype html><meta charset='utf-8'><title>grid</title><style>body{margin:0;font:14px sans-serif;background:#f6f8f7}main{display:grid;grid-template-columns:repeat(4,1fr);gap:16px;padding:24px}.c{background:#fff;border-radius:12px;box-shadow:0 2px 8px #0002;padding:16px;height:140px}</style><main>" + "".join(
    f"<div class=c><b>Card {i}</b><p>Static content block number {i}.</p></div>" for i in range(1, 25)) + "</main>"

PAGES = {"/anim": ANIM, "/landing": LANDING, "/doc": DOC, "/grid": GRID}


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


def pct(values, p):
    if not values:
        return None
    values = sorted(values)
    return round(values[max(0, min(len(values), math.ceil(p * len(values))) - 1)], 2)


def dist(values):
    return {"n": len(values), "p50": pct(values, 0.5), "p95": pct(values, 0.95), "max": pct(values, 1.0)}


def find_window_by_pid(pid, timeout=40):
    from Xlib import display
    d = display.Display()
    atom = d.intern_atom("_NET_WM_PID")
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        stack = [d.screen().root]
        while stack:
            w = stack.pop()
            try:
                prop = w.get_full_property(atom, 0)
                if prop and prop.value and prop.value[0] == pid and w.get_wm_name() == "Nautaz Browser":
                    return d, w
                stack.extend(w.query_tree().children)
            except Exception:
                pass
        time.sleep(0.3)
    raise SystemExit("window not found")


def geometry(d, w):
    g = w.get_geometry()
    pos = w.translate_coords(d.screen().root, 0, 0)
    return -pos.x, -pos.y, g.width, g.height


def freezes(video, noise="0.001", min_s=0.1):
    out = subprocess.run(["ffmpeg", "-hide_banner", "-i", video, "-vf", f"freezedetect=n={noise}:d={min_s}",
                          "-map", "0:v:0", "-f", "null", "-"], capture_output=True, text=True).stderr
    durations = [float(v) for v in re.findall(r"freeze_duration: ([0-9.]+)", out)]
    starts = [float(v) for v in re.findall(r"freeze_start: ([0-9.]+)", out)]
    return durations, starts


class Client:
    def __init__(self, sock):
        self.sock = sock
        self.samples = []  # (method, rtt_ms, ok)
        self.lock = threading.Lock()

    def call(self, method, params=None, timeout=60):
        t = time.monotonic()
        reply = raw_request(self.sock, method, params, timeout=timeout)
        rtt = (time.monotonic() - t) * 1000
        with self.lock:
            self.samples.append((method if method != "canopy" else f"canopy.{(params or {}).get('action')}",
                                 rtt, bool(reply.get("ok"))))
        return reply


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    parser.add_argument("--rounds", type=int, default=4)
    parser.add_argument("--label", default="")
    parser.add_argument("--json")
    parser.add_argument("--video", help="keep the x11grab MP4 here (default: a temp dir)")
    parser.add_argument("--no-ambient", action="store_true", help="no parallel agent-cursor client")
    parser.add_argument("--env", action="append", default=[], help="extra KEY=VALUE for the window")
    options = parser.parse_args()
    binary = os.path.abspath(options.binary)
    if not os.environ.get("DISPLAY") or not shutil.which("ffmpeg"):
        print("GAP needs an X11 display and ffmpeg")
        return 2
    work = pathlib.Path(tempfile.mkdtemp(prefix="nz-dc-"))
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
    video = options.video or str(work / "window.mp4")
    log = open(work / "window.err", "wb")
    process = subprocess.Popen([binary, "--socket", str(sock)], stdin=subprocess.PIPE, stdout=subprocess.DEVNULL,
                               stderr=log, env=env, start_new_session=True)
    client = Client(sock)
    result = {"label": options.label, "binary": checkout_relative(binary), "env": options.env, "rounds": options.rounds}
    rec = None
    try:
        end = time.monotonic() + 40
        while time.monotonic() < end:
            try:
                if raw_request(sock, "capabilities", timeout=5).get("ok"):
                    break
            except OSError:
                time.sleep(0.2)
        spaces = {}
        for key in ("anim", "landing", "doc", "grid"):
            created = raw_request(sock, "space.create", {"viewport": {"width": 1280, "height": 800}})
            r = created["result"]
            spaces[key] = r.get("space") or r.get("id")
            raw_request(sock, "navigate", {"space": spaces[key], "url": f"{base}/{key}"})
            raw_request(sock, "wait", {"space": spaces[key], "condition": {"kind": "load"}, "timeoutMs": 20000})
        d, w = find_window_by_pid(process.pid)
        unmaximize(d, w)
        time.sleep(0.5)
        w.configure(width=1600, height=1000)
        d.sync()
        time.sleep(2.0)
        x, y, gw, gh = geometry(d, w)
        gw, gh = gw - gw % 2, gh - gh % 2
        result["window"] = {"x": x, "y": y, "w": gw, "h": gh}
        # -window_id: the window's own (composited) contents, never what overlaps it.
        rec = subprocess.Popen(["ffmpeg", "-v", "error", "-y", "-f", "x11grab", "-draw_mouse", "0", "-window_id", str(w.id),
                                "-framerate", "30", "-video_size", f"{gw}x{gh}", "-i", os.environ["DISPLAY"],
                                "-c:v", "libx264", "-preset", "veryfast", "-crf", "20", "-pix_fmt", "yuv420p", video],
                               stdin=subprocess.PIPE)
        time.sleep(2.0)

        def sp(key, method, params=None, **kw):
            p = dict(params or {})
            p["space"] = spaces[key]
            return client.call(method, p, **kw)

        stop = threading.Event()
        ambient_n = [0]

        def ambient():
            k = 0
            while not stop.is_set():
                t = k * 0.12
                try:
                    sp("anim", "mouseMove", {"x": int(640 + 460 * math.sin(t * 1.3)),
                                             "y": int(400 + 260 * math.sin(t * 2.1))})
                    ambient_n[0] += 1
                except Exception:
                    pass
                k += 1
                stop.wait(0.08)

        amb = None
        if not options.no_ambient:
            amb = threading.Thread(target=ambient, daemon=True)
            amb.start()
        ticks0, t0, wall0 = tree_ticks(process.pid), time.monotonic(), time.time()
        failures = []

        def ok(reply, what):
            if not reply.get("ok"):
                failures.append({"what": what, "error": reply.get("error")})
            return reply.get("result") or {}

        cursor = [640, 400]

        def glide(key, tx, ty, steps=12):
            sx, sy = cursor
            for i in range(1, steps + 1):
                e = 0.5 - 0.5 * math.cos(math.pi * i / steps)
                sp(key, "mouseMove", {"x": int(sx + (tx - sx) * e), "y": int(sy + (ty - sy) * e)})
                time.sleep(0.03)
            cursor[:] = [tx, ty]

        for round_no in range(options.rounds):
            ok(sp("landing", "scrollTo", {"edge": "top"}), "scrollTo")
            ok(sp("landing", "canopy", {"action": "enable", "tools": ["grid", "pageRulers"]}), "canopy.enable")
            found = ok(sp("landing", "canopy", {"action": "find", "role": "button", "limit": 10}), "canopy.find")
            buttons = found.get("matches", [])
            ok(sp("landing", "snapshot", {"limit": 80}), "snapshot")
            if len(buttons) >= 2:
                a, b = buttons[0], buttons[1]
                v = a["viewport"]
                glide("landing", v["x"] + v["width"] / 2, v["y"] + v["height"] / 2)
                ok(sp("landing", "hover", {"ref": a["ref"]}), "hover")
                ok(sp("landing", "canopy", {"action": "inspect", "ref": a["ref"], "highlight": True}), "canopy.inspect")
                ok(sp("landing", "canopy", {"action": "measure", "from": {"ref": a["ref"]}, "to": {"ref": b["ref"]},
                                            "draw": True}), "canopy.measure")
                ok(sp("landing", "canopy", {"action": "color", "ref": a["ref"]}), "canopy.color")
                ok(sp("landing", "canopy", {"action": "font", "selector": "h1"}), "canopy.font")
                ok(sp("landing", "canopy", {"action": "xray"}), "canopy.xray")
                ok(sp("landing", "canopy", {"action": "disable", "tools": ["xray"]}), "canopy.disable")
                ok(sp("landing", "canopy", {"action": "highlight", "ref": a["ref"], "step": 1, "label": "Main"}),
                   "canopy.highlight")
                ok(sp("landing", "canopy", {"action": "draw", "shape": "arrow", "from": {"x": 700, "y": 400},
                                            "to": {"x": v["x"] + 30, "y": v["y"] + 26}, "anchor": "viewport"}),
                   "canopy.draw")
                ok(sp("landing", "canopy", {"action": "laser", "x": v["x"], "y": v["y"], "durationMs": 1500}),
                   "canopy.laser")
                ok(sp("landing", "click", {"ref": a["ref"]}), "click")
                ok(sp("landing", "act", {"action": {"kind": "click", "ref": b["ref"]},
                                         "wait": {"kind": "text", "text": "more"}, "timeoutMs": 5000}), "act")
            ok(sp("landing", "screenshot", {}), "screenshot")
            ok(sp("landing", "screenshot", {"hideOverlays": True}), "screenshot.clean")
            ok(sp("landing", "canopy", {"action": "draw", "verb": "clear"}), "canopy.clear")
            ok(sp("landing", "canopy", {"action": "disable", "tools": ["grid", "pageRulers"]}), "canopy.disable")
            ok(sp("anim", "metrics", {"scope": "page"}), "metrics")
            ok(sp("doc", "text", {}), "text")
            ok(sp("doc", "wait", {"condition": {"kind": "selector", "selector": "h2"}, "timeoutMs": 5000}), "wait")
            for _ in range(4):
                ok(sp("doc", "scrollBy", {"dy": 160}), "scrollBy")
                time.sleep(0.05)
            ok(sp("doc", "scrollTo", {"edge": "top"}), "scrollTo")
            ok(sp("grid", "screenshot", {"mode": "fullPage"}), "screenshot.fullPage")
            ok(sp("doc", "pdf", {}), "pdf")
            for _ in range(5):
                client.call("space.list")
                time.sleep(0.1)
        elapsed = time.monotonic() - t0
        wall1 = time.time()
        result["treeCpuPct"] = round((tree_ticks(process.pid) - ticks0) / CLK / elapsed * 100, 1)
        result["mixSeconds"] = round(elapsed, 1)
        result["failures"] = failures
        result["ambientMoves"] = ambient_n[0]
        stop.set()
        if amb:
            amb.join(timeout=5)
        time.sleep(1.0)
        rec.stdin.write(b"q")
        rec.stdin.flush()
        rec.wait(timeout=60)
        rec = None
        raw_request(sock, "shutdown")
        process.wait(timeout=20)
    finally:
        if rec and rec.poll() is None:
            rec.kill()
        if process.poll() is None:
            process.terminate()
            try:
                process.wait(timeout=10)
            except subprocess.TimeoutExpired:
                process.kill()
        server.shutdown()
        log.close()

    lines = [json.loads(l) for l in (work / "window.err").read_text(errors="replace").splitlines()
             if l.startswith('{"') and '"perf":"desktop"' in l]
    inside = [l for l in lines if wall0 * 1000 + l["windowMs"] <= l["t"] <= wall1 * 1000 + 200]

    def worst(key, field="max"):
        values = [l[key][field] for l in inside if isinstance(l.get(key), dict)]
        return round(max(values), 2) if values else None

    def median(key, field="p50"):
        values = [l[key][field] for l in inside if isinstance(l.get(key), dict)]
        return round(statistics.median(values), 2) if values else None

    result["perf"] = {
        "windows": len(inside),
        "fps": round(statistics.mean(l["fps"] for l in inside), 1) if inside else None,
        "frameGapMs": {"p50": median("intervalMs"), "p95": worst("intervalMs", "p95"), "max": worst("intervalMs")},
        "updateMs": {"p50": median("updateMs"), "p95": worst("updateMs", "p95"), "max": worst("updateMs")},
        "commandSliceMs": {"p50": median("commandSliceMs"), "p95": worst("commandSliceMs", "p95"),
                           "max": worst("commandSliceMs")},
        "commandBlockMs": {"p50": median("commandBlockMs"), "p95": worst("commandBlockMs", "p95"),
                           "max": worst("commandBlockMs")},
        "framesOver50ms": sum(l.get("framesOver50ms", 0) for l in inside) if inside and "framesOver50ms" in inside[0] else None,
        "browserCpuPct": round(statistics.mean(l["cpuPct"] for l in inside if l.get("cpuPct") is not None), 1) if inside else None,
    }
    by = {}
    for method, rtt, _ in client.samples:
        by.setdefault(method, []).append(rtt)
    result["rttMs"] = {m: dist(v) for m, v in sorted(by.items())}
    result["rttMs"]["all"] = dist([r for _, r, _ in client.samples])
    durations, starts = freezes(video)
    result["freezes"] = {"d": 0.1, "n": "0.001", "count": len(durations), "p50": pct(durations, 0.5),
                         "max": pct(durations, 1.0), "totalS": round(sum(durations), 2),
                         "over250ms": sum(1 for v in durations if v > 0.25),
                         "over400ms": sum(1 for v in durations if v > 0.4),
                         "list": [[round(s, 2), round(v, 2)] for s, v in zip(starts, durations)]}
    result["video"] = video
    text = json.dumps(result, indent=1)
    print(text)
    if options.json:
        pathlib.Path(options.json).write_text(text + "\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
