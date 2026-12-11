#!/usr/bin/env python3
"""Spec 012 phase B E2E with real CEF: shared inspector, layout fill and preferences.

Opens the real desktop window (on the existing display, without taking the focus when
`--monitor` is given) and drives it over stdin (`ui.view`, `ui.settings` test hooks) and
its own daemon socket (agent commands, so Actividad lists real socket commands):

  - layout fill: 1..8 spaces and desktop/mobile mixes tile the workspace with no empty
    cell, no overlap and no gap (panel rects reported by `ui.view`); viewports never change
  - inspector: opens on the selected space, console counts per level match the fixture,
    level/text filters, local "clear view" (other spaces and the engine keep their logs),
    no mixing between spaces, Red (failed fetch + 404), Actividad (socket commands,
    navigation), Detalles
  - preferences: inspector open/tab/level/height and splitter fractions persist in
    desktop.json and come back after a restart
  - window sizes: narrow (1024) and wide (1920) keep the tiling and the inspector bounded
  - spec 014: SEO tab (every `meta` issue, read once per page and never while hidden),
    Rendimiento tab (web.dev ratings on a slow-LCP / layout-shift page, INP unavailable
    with its reason, bounded automatic reads, CrUX idle), preferences panel (keyboard
    focus, ←/→, Tab, Esc, click outside/inside through injected egui input; preferences
    unchanged) and, with `--real`, SEO/Rendimiento on the public sites

Local fixtures only (127.0.0.1), unless `--real` adds the public sites of the spec review.
`--captures DIR` saves window captures (ImageMagick `import`). Never uses Xephyr.

Usage:
  export DISPLAY=${DISPLAY:-:0}
  python3 examples/e2e_s3_redesign.py $PWD/target/debug/nautaz --monitor DP-1 [--captures DIR] [--real]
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
import tempfile
import threading
import time

ERRORS = """<!doctype html><meta charset="utf-8"><title>Errores de prueba</title>
<style>body{font:18px sans-serif;margin:32px}</style><h1>Console fixture</h1>
<script>
console.log('fixture ready');
console.warn('deprecated api used');
console.error('boom: first failure');
console.error('second failure');
console.info('info message');
fetch('/missing.json').catch(()=>{});
fetch('http://127.0.0.1:9/refused').catch(()=>{});
</script>"""

QUIET = """<!doctype html><meta charset="utf-8"><title>Quiet page</title>
<style>body{font:18px sans-serif;margin:32px;background:#eef6f3}</style><h1>Quiet</h1>
<script>console.log('quiet page log');</script>"""

RESPONSIVE = """<!doctype html><meta charset="utf-8"><meta name=viewport content="width=device-width">
<title>Responsive</title><style>body{margin:0;font:20px sans-serif}
.w{padding:24px;background:#236f7a;color:#fff}@media (max-width:600px){.w{background:#b23c35}.w:after{content:' (mobile)'}}
</style><div class=w id=w>Breakpoint</div><p id=vw></p>
<script>function u(){document.getElementById('vw').textContent=innerWidth+'x'+innerHeight+
(matchMedia('(max-width:600px)').matches?' layout-mobile':' layout-desktop')}u();addEventListener('resize',u);</script>"""

# Spec 014: a page with SEO problems (served with `X-Robots-Tag: noarchive`).
SEO = """<!doctype html><html><head><meta charset="utf-8">
<title>Una página de prueba con un título demasiado largo para los resultados de búsqueda</title>
<meta name="robots" content="noindex, nofollow"><link rel="canonical" href="https://otro.example/pagina">
<meta property="og:title" content="Título OG"><meta property="og:image" content="https://cdn.example/og.png">
<meta name="twitter:card" content="summary_large_image">
<link rel="alternate" hreflang="en" href="/en">
<script type="application/ld+json">{"@context":"https://schema.org","@type":"Product","name":"X"}</script>
<script type="application/ld+json">{ "@type": "Roto", </script>
</head><body style="font:16px sans-serif;margin:32px"><h1>Primero</h1><h1>Segundo</h1><h3>Salto de nivel</h3>
<img src="/a.png" width=40 height=40><img src="/b.png" width=40 height=40><img src="/c.png" alt="ok" width=40 height=40></body></html>"""

# Spec 014: a slow LCP (a big heading at ~4.3 s) and a large layout shift (a banner
# inserted above visible content at 0.8 s, no input).
SLOW = """<!doctype html><meta charset="utf-8"><title>LCP lento y CLS</title>
<style>body{margin:0;font:16px sans-serif}</style><p>small</p>
<div id="content" style="height:300px;background:#cde">contenido</div>
<script>
setTimeout(()=>{const b=document.createElement('div');b.style.height='400px';b.style.background='#fdd';
b.textContent='banner';document.body.insertBefore(b,document.body.firstChild)},800);
setTimeout(()=>{const h=document.createElement('h1');
h.style.cssText='position:absolute;top:60px;left:24px;margin:0;font:bold 88px sans-serif';
h.textContent='Contenido principal tardío';document.body.appendChild(h)},4300);
</script>"""

PAGES = {"/errors": ERRORS, "/quiet": QUIET, "/responsive": RESPONSIVE, "/seo": SEO, "/slow": SLOW}

REAL_SITES = [
    ("https://developer.mozilla.org/es/", (1280, 800)),
    ("https://www.rust-lang.org/", (1280, 800)),
    ("https://alisioair.com/", (1280, 800)),
    ("https://alisioair.com/", (390, 844)),
    ("https://tracewright.stanify.app/", (1280, 800)),
]


class Fixture(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        path = self.path.split("?")[0]
        body = PAGES.get(path)
        if body is None:
            self.send_response(404)
            self.send_header("Content-Type", "application/json")
            self.end_headers()
            self.wfile.write(b'{"missing":true}')
            return
        data = body.encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        if path == "/seo":
            self.send_header("X-Robots-Tag", "noarchive")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def log_message(self, *_):
        pass


class Results:
    def __init__(self):
        self.items = []

    def check(self, name, condition, detail=""):
        self.items.append((name, bool(condition)))
        suffix = f"  [{detail}]" if detail and not condition else ""
        print(("PASS " if condition else "FAIL ") + name + suffix, flush=True)
        return bool(condition)


class Window:
    """The desktop window driven over stdin (ui.* hooks) and its socket (agent)."""

    def __init__(self, binary, sock, env, log, monitor):
        args = [str(binary), "--socket", str(sock)]
        if monitor:
            args += ["--monitor", monitor]
        self.sock = sock
        self.process = subprocess.Popen(args, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                        stderr=open(log, "wb"), text=True, bufsize=1, env=env)
        self.replies = queue.Queue()
        self.counter = 0
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self):
        for line in self.process.stdout:
            try:
                self.replies.put(json.loads(line))
            except ValueError:
                pass

    def stdin(self, method, params=None, timeout=60):
        self.counter += 1
        request = {"id": str(self.counter), "method": method}
        if params is not None:
            request["params"] = params
        self.process.stdin.write(json.dumps(request) + "\n")
        self.process.stdin.flush()
        while True:
            reply = self.replies.get(timeout=timeout)
            if reply.get("id") == str(self.counter):
                return reply

    def ui(self, method, params=None):
        reply = self.stdin(method, params)
        assert reply["ok"], (method, params, reply)
        return reply["result"]

    def agent(self, method, params=None, timeout=60):
        request = {"id": "a", "method": method}
        if params is not None:
            request["params"] = params
        with socket.socket(socket.AF_UNIX) as s:
            s.settimeout(timeout)
            s.connect(str(self.sock))
            s.sendall((json.dumps(request) + "\n").encode())
            data = b""
            while not data.endswith(b"\n"):
                chunk = s.recv(1 << 20)
                if not chunk:
                    break
                data += chunk
        return json.loads(data)

    def call(self, method, params=None, timeout=60):
        reply = self.agent(method, params, timeout)
        assert reply["ok"], (method, params, reply)
        return reply["result"]

    def wait_socket(self, timeout=40):
        end = time.monotonic() + timeout
        while time.monotonic() < end:
            try:
                if self.agent("capabilities", timeout=5).get("ok"):
                    return True
            except OSError:
                time.sleep(0.2)
        return False

    def stop(self):
        if self.process.poll() is None:
            try:
                self.stdin("shutdown", timeout=15)
            except Exception:  # noqa: BLE001
                pass
            try:
                self.process.wait(timeout=20)
            except subprocess.TimeoutExpired:
                self.process.kill()
                self.process.wait()


def new_space(window, viewport):
    result = window.call("space.create", {"viewport": {"width": viewport[0], "height": viewport[1]}})
    return result.get("space") or result["id"]


def page_text(window, space):
    return json.dumps(window.call("text", {"space": space}), ensure_ascii=False)


def wait_until(fn, timeout=15.0, interval=0.15):
    end = time.monotonic() + timeout
    value = None
    while time.monotonic() < end:
        value = fn()
        if value:
            return value
        time.sleep(interval)
    return value


# PID of the window under test: other Nautaz windows (the user's) may be open with the
# same title, so captures and resizes find the window by `_NET_WM_PID`.
WINDOW_PID = [None]


def window_id(title="Nautaz Browser"):
    _, w = xwindow()
    if w is not None:
        return hex(w.id)
    out = subprocess.run(["xwininfo", "-root", "-tree"], capture_output=True, text=True).stdout
    for line in out.splitlines():
        if f'"{title}"' in line:
            match = re.search(r"(0x[0-9a-f]+)", line)
            if match:
                return match.group(1)
    return None


def capture(directory, name):
    if not directory:
        return None
    time.sleep(0.6)
    wid = window_id()
    path = pathlib.Path(directory) / f"{name}.png"
    if wid:
        subprocess.run(["import", "-window", wid, str(path)], capture_output=True, check=False)
    return path if path.exists() else None


def xwindow():
    from Xlib import X, display
    d = display.Display()
    pid_atom = d.intern_atom("_NET_WM_PID")
    stack = [d.screen().root]
    while stack:
        w = stack.pop()
        try:
            if w.get_wm_name() == "Nautaz Browser":
                prop = w.get_full_property(pid_atom, X.AnyPropertyType)
                if WINDOW_PID[0] is None or (prop and prop.value and prop.value[0] == WINDOW_PID[0]):
                    return d, w
            stack.extend(w.query_tree().children)
        except Exception:  # noqa: BLE001
            pass
    return d, None


def resize(width, height):
    """Unmaximize (EWMH) and resize the window; the pointer is never touched."""
    from Xlib import X, protocol
    d, w = xwindow()
    if w is None:
        return False
    state = d.intern_atom("_NET_WM_STATE")
    atoms = [d.intern_atom("_NET_WM_STATE_MAXIMIZED_VERT"), d.intern_atom("_NET_WM_STATE_MAXIMIZED_HORZ")]
    event = protocol.event.ClientMessage(window=w, client_type=state, data=(32, [0, atoms[0], atoms[1], 1, 0]))
    d.screen().root.send_event(event, event_mask=X.SubstructureRedirectMask | X.SubstructureNotifyMask)
    d.sync()
    time.sleep(0.3)
    w.configure(width=width, height=height)
    d.sync()
    time.sleep(1.2)
    return True


def tiles(panels, area, gap=8.0, eps=1.0, scrolls=False):
    """Panels cover `area` row by row: no overlap, each row spans the width, rows span the
    height, gaps of `gap`. Returns (ok, reason)."""
    if not panels:
        return False, "no panels"
    left, top, width, height = area
    if scrolls:
        # Local vertical scroll: the content is narrower by the scroll bar and taller.
        width -= 12.0
        height = max(r["rect"][1] + r["rect"][3] for r in panels) - top
    right, bottom = left + width, top + height
    rects = [p["rect"] for p in panels]
    for i, a in enumerate(rects):
        for b in rects[i + 1:]:
            ox = min(a[0] + a[2], b[0] + b[2]) - max(a[0], b[0])
            oy = min(a[1] + a[3], b[1] + b[3]) - max(a[1], b[1])
            if ox > eps and oy > eps:
                return False, f"overlap {a} {b}"
    rows = {}
    for r in rects:
        rows.setdefault(round(r[1]), []).append(r)
    ordered = sorted(rows.items())
    for _, row in ordered:
        row.sort(key=lambda r: r[0])
        if abs(row[0][0] - left) > eps or abs(row[-1][0] + row[-1][2] - right) > eps:
            return False, f"row does not span the width {row} vs {area}"
        for a, b in zip(row, row[1:]):
            if abs(b[0] - (a[0] + a[2]) - gap) > eps:
                return False, f"gap {a} {b}"
    if abs(ordered[0][1][0][1] - top) > eps:
        return False, "top"
    last = ordered[-1][1][0]
    if abs(last[1] + last[3] - bottom) > eps:
        return False, f"bottom {last} vs {area}"
    return True, ""


def mixed_tiles(panels, area, gap=8.0):
    """Mixed layout: split by the column boundary and check each region tiles."""
    xs = sorted({round(p["rect"][0]) for p in panels})
    left = area[0]
    for boundary in xs:
        if boundary <= left + 1:
            continue
        main = [p for p in panels if p["rect"][0] < boundary - 1]
        side = [p for p in panels if p["rect"][0] >= boundary - 1]
        if not main or not side:
            continue
        main_right = max(p["rect"][0] + p["rect"][2] for p in main)
        main_area = (area[0], area[1], main_right - area[0], area[3])
        side_area = (boundary, area[1], area[0] + area[2] - boundary, area[3])
        ok1, _ = tiles(main, main_area, gap)
        ok2, _ = tiles(side, side_area, gap)
        if ok1 and ok2 and abs(boundary - main_right - gap) < 1.5:
            return True, ""
    return tiles(panels, area, gap)


def spec014(window, view, create, base, results, options):
    """SEO tab (all `meta` issues, fetched once per page, never per frame or while hidden),
    Rendimiento tab (web.dev ratings on a slow-LCP / layout-shift page, INP unavailable with
    its reason), preferences panel (open/close, Esc, persistence unchanged)."""
    seo_space = create(base + "/seo")
    slow = create(base + "/slow")

    def seo():
        return view()["inspector"]["seo"]

    view({"select": seo_space, "inspector": {"open": True, "tab": "seo", "height": 400}})
    got = wait_until(lambda: (lambda x: x if x["last"] and x["last"]["data"].get("issues") is not None else None)(seo()), 20)
    results.check("SEO tab reads meta when opened", got is not None, seo())
    first = seo()
    meta = window.call("meta", {"space": seo_space})
    codes = sorted(i["code"] for i in meta["issues"])
    shown = sorted(i["code"] for i in first["last"]["data"]["issues"])
    results.check("SEO tab shows every meta issue (AC-01)", shown == codes and len(codes) >= 6, (shown, codes))
    data = first["last"]["data"]
    results.check("SEO summary: long title, not indexable, canonical, 2 h1, 2 images without alt, 2 JSON-LD",
                  data["titleLength"] and data["titleLength"] > 60 and data["indexable"] is False
                  and data["canonical"] == "https://otro.example/pagina" and data["h1"] == 2
                  and data["imagesWithoutAlt"] == 2 and data["jsonld"] == 2, data)
    severities = {i["severity"] for i in first["last"]["data"]["issues"]}
    results.check("SEO issues keep their severity", severities <= {"error", "warning", "info"} and "warning" in severities, severities)
    time.sleep(0.5)
    capture(options.captures, "15-inspector-seo")
    fetches = seo()["fetches"]
    time.sleep(2.0)
    results.check("SEO not fetched per frame (AC-02)", seo()["fetches"] == fetches, (fetches, seo()["fetches"]))
    view({"inspector": {"tab": "console"}})
    window.call("reload", {"space": seo_space})
    window.agent("wait", {"space": seo_space, "condition": {"kind": "load"}, "timeoutMs": 20000}, timeout=30)
    time.sleep(1.0)
    results.check("SEO not fetched while its tab is hidden", seo()["fetches"] == fetches, seo()["fetches"])
    view({"inspector": {"tab": "seo"}})
    again = wait_until(lambda: (lambda x: x if x["fetches"] == fetches + 1 else None)(seo()), 10)
    results.check("SEO re-read once after a navigation", again is not None and again["last"]["navigationId"] > first["last"]["navigationId"], seo())
    view({"inspector": {"refresh": True}})
    refreshed = wait_until(lambda: (lambda x: x if x["fetches"] == fetches + 2 else None)(seo()), 10)
    results.check("«Actualizar» reads again", refreshed is not None, seo())
    took = (refreshed or seo())["last"]["tookMs"]
    print(f"    meta probe on the UI thread: {took:.1f} ms")

    def perf():
        return view()["inspector"]["performance"]

    view({"select": slow, "inspector": {"tab": "performance"}})

    def settled():
        p = perf()
        vitals = {v["vital"]: v for v in ((p.get("last") or {}).get("data", {}).get("vitals") or [])}
        return vitals if vitals.get("lcp", {}).get("value") and vitals["lcp"]["value"] >= 4000 else None

    started = perf()["fetches"]
    t0 = time.time()
    vitals = wait_until(settled, 25)
    elapsed = time.time() - t0
    results.check("Rendimiento: LCP ≥ 4 s is rated poor (AC-03)", vitals and vitals["lcp"]["rating"] == "poor", perf())
    results.check("Rendimiento: the layout shift is rated needs-improvement or poor",
                  vitals and vitals["cls"]["value"] is not None and vitals["cls"]["rating"] in ("needs-improvement", "poor"),
                  vitals and vitals["cls"])
    results.check("Rendimiento: INP not available with the engine reason (AC-04)",
                  vitals and vitals["inp"]["value"] is None and vitals["inp"]["rating"] is None
                  and vitals["inp"]["reason"] == "no interaction", vitals and vitals["inp"])
    results.check("Rendimiento: local TTFB rated good", vitals and vitals["ttfb"]["rating"] == "good", vitals and vitals["ttfb"])
    metrics = window.call("metrics", {"space": slow, "scope": "page"})
    lab = {m["name"]: m for m in metrics["metrics"]}
    results.check("Rendimiento shows the same LCP as `metrics`", vitals and lab["lcp"]["value"] == vitals["lcp"]["value"],
                  (lab.get("lcp"), vitals and vitals["lcp"]))
    used = perf()["fetches"] - started
    bound = 3  # first read + at most two automatic re-reads per page (MAX_AUTO_READS)
    results.check("Rendimiento reads at a modest cadence (first read + ≤ 2 automatic per page)", used <= bound, (used, elapsed))
    time.sleep(11.0)
    results.check("Rendimiento stops reading by itself after the automatic re-reads",
                  perf()["fetches"] - started <= bound, perf()["fetches"] - started)
    print(f"    metrics probe on the UI thread: {perf()['last']['tookMs']:.1f} ms")
    results.check("CrUX is idle without a request (never automatic)", perf()["field"] == "idle", perf()["field"])
    time.sleep(0.5)
    capture(options.captures, "16-inspector-rendimiento")
    window.ui("ui.settings", {"theme": "dark", "locale": "en"})
    time.sleep(0.6)
    capture(options.captures, "17-rendimiento-oscuro-en")
    view({"select": seo_space, "inspector": {"tab": "seo"}})
    time.sleep(0.8)
    capture(options.captures, "18-seo-oscuro-en")
    window.ui("ui.settings", {"theme": "light", "locale": "es"})

    # Preferences panel: opened as the keyboard does, ←/→ change the focused segmented
    # choice, Tab moves inside the panel, Esc closes it; a click outside closes it too.
    # Input enters through the window's raw-input hook: the OS pointer never moves.
    before = window.ui("ui.settings")
    view({"prefs": {"open": True, "keyboard": True}})
    opened = wait_until(lambda: (lambda x: x if x["prefs"]["open"] and x["prefs"]["rect"] else None)(view()), 5)
    time.sleep(0.3)
    rect = view()["prefs"]["rect"]
    results.check("settings modal opens (≤ 880 px wide, 24 px from the window edges)",
                  opened is not None and 600 <= rect[2] <= 884 and rect[0] >= 23 and rect[1] >= 23, rect)
    focused = wait_until(lambda: view()["prefs"]["focusInPanel"], 5)
    results.check("opened from the keyboard: focus on the first control", focused, view()["prefs"])
    view({"prefs": {"key": "ArrowRight"}})
    dark = wait_until(lambda: window.ui("ui.settings")["theme"] == "dark", 5)
    results.check("→ on the focused theme segment selects the next theme (saved)", dark, window.ui("ui.settings")["theme"])
    view({"prefs": {"key": "ArrowLeft"}})
    light = wait_until(lambda: window.ui("ui.settings")["theme"] == "light", 5)
    results.check("← goes back (saved)", light, window.ui("ui.settings")["theme"])
    view({"prefs": {"key": "Tab"}})
    time.sleep(0.4)
    results.check("Tab keeps the focus inside the panel", view()["prefs"]["focusInPanel"], view()["prefs"])
    capture(options.captures, "19-preferencias-claro-es")
    view({"prefs": {"key": "Escape"}})
    closed = wait_until(lambda: (lambda x: x if not x["prefs"]["open"] else None)(view()), 5)
    results.check("Esc closes the preferences panel", closed is not None, view()["prefs"])
    view({"prefs": {"open": True}})
    wait_until(lambda: view()["prefs"]["open"], 5)
    workspace = view()["workspace"]
    # A point of the workspace outside the modal. On a small window (or with the inspector
    # open) the workspace's bottom-left corner can sit under the modal itself; then use the
    # workspace strip right of the modal, or below it.
    modal = view()["prefs"]["rect"]
    outside = [workspace[0] + 20, workspace[1] + workspace[3] - 20]
    if modal and modal[0] <= outside[0] <= modal[0] + modal[2] and modal[1] <= outside[1] <= modal[1] + modal[3]:
        right, bottom = modal[0] + modal[2], modal[1] + modal[3]
        if workspace[0] + workspace[2] - right >= 16:
            outside = [(right + workspace[0] + workspace[2]) / 2, workspace[1] + workspace[3] / 2]
        else:
            outside = [workspace[0] + 20, (bottom + workspace[1] + workspace[3]) / 2]
    view({"prefs": {"clickAt": outside}})
    closed = wait_until(lambda: (lambda x: x if not x["prefs"]["open"] else None)(view()), 5)
    results.check("a click outside closes the preferences panel", closed is not None,
                  {"prefs": view()["prefs"], "workspace": workspace, "click": outside})
    view({"prefs": {"open": True}})
    wait_until(lambda: view()["prefs"]["open"], 5)
    time.sleep(0.3)  # the panel's first frame is egui's sizing pass: read the settled rect
    rect = view()["prefs"]["rect"]
    inside = rect[0] + 40, rect[1] + 40
    view({"prefs": {"clickAt": [inside[0], inside[1]]}})
    time.sleep(0.5)
    results.check("a click inside keeps it open", view()["prefs"]["open"], view()["prefs"])
    view({"prefs": {"section": "data", "search": "carpeta"}})
    found = view()["prefs"]
    results.check("search filters the sections («carpeta» → recordings, data; selection kept)",
                  found["sections"] == ["recordings", "data"] and found["section"] == "data", found)
    view({"prefs": {"search": "zzz"}})
    results.check("a search without matches leaves the navigation empty", view()["prefs"]["sections"] == [], view()["prefs"])
    view({"prefs": {"search": "", "section": "appearance"}})
    view({"prefs": {"open": False}})
    after = window.ui("ui.settings")
    results.check("the panel leaves the preferences as they were", before == after, (before, after))
    for space in (seo_space, slow):
        window.call("space.close", {"space": space})
    view({"inspector": {"tab": "console", "height": 220}})


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    parser.add_argument("--monitor", default=os.environ.get("NAUTAZ_MONITOR"))
    parser.add_argument("--captures")
    parser.add_argument("--real", action="store_true", help="also open the public review sites")
    options = parser.parse_args()
    if not os.environ.get("DISPLAY"):
        print("GAP needs an X11 display")
        return 2
    binary = pathlib.Path(options.binary).resolve()
    work = pathlib.Path(tempfile.mkdtemp(prefix="nz-rd-", dir=os.environ.get("TMPDIR")))
    os.chmod(work, 0o700)
    if options.captures:
        pathlib.Path(options.captures).mkdir(parents=True, exist_ok=True)
    config = work / "config"
    env = dict(os.environ, NAUTAZ_CONFIG_DIR=str(config), NAUTAZ_ARTIFACTS=str(work / "artifacts"),
               NAUTAZ_LOG="warn", NAUTAZ_THEME="", LD_LIBRARY_PATH=str(binary.parent))
    env.pop("NAUTAZ_THEME")
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Fixture)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    base = f"http://127.0.0.1:{server.server_address[1]}"
    results = Results()
    sock = work / "w.sock"

    window = Window(binary, sock, env, work / "window-1.err", options.monitor)
    WINDOW_PID[0] = window.process.pid
    try:
        results.check("window socket answers", window.wait_socket())
        window.ui("ui.settings", {"theme": "light", "locale": "es"})

        def create(url, viewport=(1280, 800)):
            space = new_space(window, viewport)
            window.call("navigate", {"space": space, "url": url})
            window.agent("wait", {"space": space, "condition": {"kind": "load"}, "timeoutMs": 30000}, timeout=40)
            return space

        def view(params=None):
            return window.ui("ui.view", params or {})

        a = create(base + "/errors")
        v = wait_until(lambda: (lambda r: r if len(r["panels"]) == 1 else None)(view()))
        ok, why = tiles((v or view())["panels"], (v or view())["workspace"])
        results.check("1 space fills the workspace", ok, why)
        b = create(base + "/quiet")
        v = wait_until(lambda: (lambda r: r if len(r["panels"]) == 2 else None)(view()))
        ok, why = tiles((v or view())["panels"], (v or view())["workspace"])
        results.check("2 spaces tile the workspace", ok, why)
        c = create(base + "/responsive")
        time.sleep(1.0)

        # 0. Layout fill: three spaces in the automatic grid leave no empty cell.
        v = wait_until(lambda: (lambda r: r if len(r["panels"]) == 3 else None)(view()))
        ok, why = tiles(v["panels"], v["workspace"])
        results.check("3 spaces tile the workspace (no empty cell)", ok, why)
        capture(options.captures, "01-tres-espacios-sin-hueco")

        # 1. Inspector opens on the selected space and shows its identity.
        view({"select": a, "inspector": {"open": True, "tab": "console", "level": "all"}})
        r = wait_until(lambda: (lambda x: x if x["inspector"]["space"] == a and x["inspector"]["console"]["all"] >= 5 else None)(view()))
        insp = (r or view())["inspector"]
        results.check("inspector follows the selected space", insp["space"] == a, insp)
        results.check("console counts match the fixture (2 errors, 1 warning)",
                      insp["console"]["errors"] == 2 and insp["console"]["warnings"] == 1, insp["console"])
        results.check("console shows every row with 'Todos'", insp["shownRows"] == insp["console"]["all"], insp)
        view({"inspector": {"level": "errors"}})
        r = wait_until(lambda: (lambda x: x if x["inspector"]["shownRows"] == 2 else None)(view()))
        results.check("level chip Errores filters to 2 rows", r is not None, view()["inspector"])
        view({"inspector": {"level": "all", "consoleText": "BOOM"}})
        r = wait_until(lambda: (lambda x: x if x["inspector"]["shownRows"] == 1 else None)(view()))
        results.check("text filter is case-insensitive", r is not None, view()["inspector"])
        view({"inspector": {"consoleText": ""}})
        time.sleep(0.5)
        capture(options.captures, "02-inspector-consola")

        # 2. No mixing: selecting B shows only B's console.
        view({"select": b})
        r = wait_until(lambda: (lambda x: x if x["inspector"]["space"] == b and x["inspector"]["console"]["all"] >= 1 else None)(view()))
        insp = (r or view())["inspector"]
        results.check("switching selection shows only that space's console",
                      insp["space"] == b and insp["console"]["errors"] == 0 and insp["console"]["all"] == 1, insp)
        engine_b = window.call("console", {"space": b})["total"]
        results.check("inspector count equals the engine buffer of B", engine_b == insp["console"]["all"], engine_b)

        # 3. Clear view is local: A's view empties, the engine and B keep their logs.
        view({"select": a})
        wait_until(lambda: view()["inspector"]["space"] == a)
        time.sleep(0.4)
        view({"inspector": {"clearView": True}})
        r = wait_until(lambda: (lambda x: x if x["inspector"]["console"]["all"] == 0 else None)(view()))
        results.check("clear view empties A's local view", r is not None, view()["inspector"])
        results.check("clear view keeps the engine log", window.call("console", {"space": a})["total"] >= 5)
        window.call("reload", {"space": a})
        window.agent("wait", {"space": a, "condition": {"kind": "load"}, "timeoutMs": 20000}, timeout=30)
        r = wait_until(lambda: (lambda x: x if x["inspector"]["console"]["all"] >= 5 else None)(view()))
        results.check("new messages after the clear are shown", r is not None, view()["inspector"])
        view({"inspector": {"restoreView": True}})
        view({"select": b})
        r = wait_until(lambda: (lambda x: x if x["inspector"]["space"] == b else None)(view()))
        results.check("B is not affected by A's clear", (r or view())["inspector"]["console"]["all"] == 1, view()["inspector"])

        # 4. Red: failed requests (404 + refused) from A.
        view({"select": a, "inspector": {"tab": "network", "failedOnly": True}})
        r = wait_until(lambda: (lambda x: x if x["inspector"]["space"] == a and x["inspector"]["network"]["failed"] >= 2 else None)(view()))
        insp = (r or view())["inspector"]
        results.check("Red lists the failed fetch and the 404", insp["network"]["failed"] >= 2, insp["network"])
        results.check("failed-only filter shows only failures", insp["shownRows"] == insp["network"]["failed"], insp)
        capture(options.captures, "03-inspector-red")
        view({"inspector": {"failedOnly": False}})

        # 5. Actividad: socket commands and navigations of A only.
        view({"inspector": {"tab": "activity"}})
        r = wait_until(lambda: (lambda x: x if x["inspector"]["activity"] >= 4 else None)(view()))
        results.check("Actividad lists real commands and navigations", r is not None, view()["inspector"])
        view({"inspector": {"activityText": "reload"}})
        r = wait_until(lambda: (lambda x: x if x["inspector"]["shownRows"] >= 1 else None)(view()))
        results.check("Actividad shows the socket reload of A", r is not None, view()["inspector"])
        view({"inspector": {"activityText": ""}})
        capture(options.captures, "04-inspector-actividad")
        view({"inspector": {"tab": "details"}})
        capture(options.captures, "05-inspector-detalles")

        # 5c. Spec 014: SEO and Rendimiento tabs, preferences panel.
        spec014(window, view, create, base, results, options)

        # 5b. AC-04: resizing panels/inspector never changes the page's responsive layout.
        results.check("responsive page renders its desktop layout", "layout-desktop" in page_text(window, c),
                      page_text(window, c)[:200])
        baseline = {s["id"]: s.get("navigationId") for s in window.call("space.list")}

        # 6. Viewports never change with layout or inspector changes.
        listed = {s["id"]: s for s in window.call("space.list")}
        results.check("viewports unchanged by the inspector",
                      all((listed[x]["viewport"]["width"], listed[x]["viewport"]["height"]) == (1280, 800) for x in (a, b, c)),
                      {k: v.get("viewport") for k, v in listed.items()})

        # 7. Preferences: splitter fractions and inspector state are saved.
        view({"inspector": {"open": False}})
        time.sleep(0.6)
        v = view()
        tops = sorted({round(p["rect"][1]) for p in v["panels"]})
        top_row = sorted((p for p in v["panels"] if round(p["rect"][1]) == tops[0]), key=lambda p: p["rect"][0])
        shape = f"grid:{len(top_row)}x{len(tops)}:c"
        view({"fractions": {shape: [0.3] + [0.7 / (len(top_row) - 1)] * (len(top_row) - 1)},
              "inspector": {"open": True, "tab": "console", "level": "errors", "height": 260}})
        time.sleep(0.6)
        saved = window.ui("ui.settings")
        results.check(f"splitter fractions saved ({shape})", shape in saved["splits"] and abs(saved["splits"][shape][0] - 0.3) < 1e-3, saved["splits"])
        results.check("inspector prefs saved",
                      saved["inspector"]["open"] and saved["inspector"]["tab"] == "console"
                      and saved["inspector"]["consoleLevel"] == "errors" and saved["inspector"]["height"] == 260,
                      saved["inspector"])
        view({"inspector": {"open": False}})
        time.sleep(0.6)
        panels = view()["panels"]
        row = sorted((p["rect"] for p in panels if round(p["rect"][1]) == tops[0]), key=lambda r: r[0])
        share = row[0][2] / (sum(r[2] for r in row))
        results.check("saved fraction applies to the grid", abs(share - 0.3) < 0.02, row)
        view({"inspector": {"open": True}})

        # 8. Dark/EN captures with the inspector.
        view({"inspector": {"level": "all"}})
        window.ui("ui.settings", {"theme": "dark", "locale": "en"})
        capture(options.captures, "06-oscuro-en-consola")
        window.ui("ui.settings", {"theme": "light", "locale": "es"})

        # 9. 1..8 spaces and mobile mixes tile the workspace.
        view({"inspector": {"open": False}})
        ids = [a, b, c]
        for count in range(4, 9):
            ids.append(new_space(window, (1280, 800)))
            v = wait_until(lambda: (lambda r: r if len(r["panels"]) == len(ids) else None)(view()))
            v = v or view()
            ok, why = tiles(v["panels"], v["workspace"])
            results.check(f"{count} spaces tile the workspace", ok, why)
            if count == 5:
                capture(options.captures, "07-cinco-espacios")
        for extra in ids[3:]:
            window.call("space.close", {"space": extra})
        ids = ids[:3]
        results.check("panel/window changes kept the desktop layout (AC-04)", "layout-desktop" in page_text(window, c))
        window.call("viewport", {"space": c, "viewport": {"width": 390, "height": 844}})
        time.sleep(1.0)
        results.check("changing the browser viewport does switch the page to mobile (AC-05)",
                      wait_until(lambda: "layout-mobile" in page_text(window, c), 10), page_text(window, c)[:200])
        v = view()
        ok, why = mixed_tiles(v["panels"], v["workspace"])
        results.check("mixed (2 desktop + 1 mobile) tiles both regions", ok, why)
        mob = new_space(window, (390, 844))
        window.call("navigate", {"space": mob, "url": base + "/responsive"})
        time.sleep(1.5)
        v = view()
        ok, why = mixed_tiles(v["panels"], v["workspace"])
        results.check("mixed (2 desktop + 2 mobile) tiles both regions", ok, why)
        capture(options.captures, "08-mixta-movil")
        window.call("space.close", {"space": mob})
        window.call("viewport", {"space": c, "viewport": {"width": 1280, "height": 800}})

        # 10. Window sizes: narrow 1024 and wide 1920, inspector open.
        view({"inspector": {"open": True, "tab": "console"}, "select": a})
        for width, height, name in ((1024, 768, "09-estrecha-1024"), (1280, 800, "10a-1280"), (1440, 900, "10-1440"),
                                    (1920, 1040, "11-ancha-1920")):
            if not resize(width, height):
                results.check(f"resize to {width}", False, "window not found")
                continue
            v = view()
            ok, why = tiles(v["panels"], v["workspace"], scrolls=v["scrolls"])
            results.check(f"{width}px: panels tile the workspace" + (" (local scroll)" if v["scrolls"] else ""), ok, why)
            ws = v["workspace"]
            insp_h = v["inspector"]["height"]
            results.check(f"{width}px: workspace keeps at least 40 % with the inspector",
                          ws[3] >= 0.39 * (ws[3] + min(insp_h, 640) + 8), (ws, insp_h))
            capture(options.captures, name)
        listed = {s["id"]: s for s in window.call("space.list")}
        results.check("viewports unchanged by window resizes",
                      all((listed[x]["viewport"]["width"], listed[x]["viewport"]["height"]) == (1280, 800) for x in ids))
        # AC-18: theme switches, resizes, focus and the inspector never recreate browsers.
        window.ui("ui.settings", {"theme": "dark"})
        window.ui("ui.layout", {"action": "maximize", "space": a})
        time.sleep(0.5)
        window.ui("ui.layout", {"action": "restore"})
        window.ui("ui.settings", {"theme": "light"})
        after = {s["id"]: s.get("navigationId") for s in window.call("space.list")}
        results.check("same browsers and navigations after theme/resize/focus (AC-18)",
                      all(after.get(x) == baseline.get(x) for x in (a, b)) and set(ids) <= set(after),
                      (baseline, after))

        # 11. Real public sites (optional, network).
        if options.real:
            for x in ids:
                window.call("space.close", {"space": x})
            real = []
            for url, vp in REAL_SITES:
                try:
                    space = create(url, vp)
                    real.append(space)
                except AssertionError as error:
                    print("real site failed:", url, error)
            time.sleep(4.0)
            resize(1600, 1000)
            view({"select": real[0] if real else None, "inspector": {"open": True, "tab": "console"}})
            time.sleep(2.0)
            v = view()
            ok, why = mixed_tiles(v["panels"], v["workspace"])
            results.check("real sites: desktop + mobile tile the workspace", ok, why)
            capture(options.captures, "12-sitios-reales-consola")
            view({"inspector": {"tab": "network"}})
            time.sleep(1.0)
            capture(options.captures, "13-sitios-reales-red")
            # Spec 014 on real sites: SEO and Rendimiento read on demand for each space.
            for index, space in enumerate(real):
                view({"select": space, "inspector": {"tab": "seo"}})
                got = wait_until(lambda: (lambda x: x if x["last"] else None)(view()["inspector"]["seo"]), 25)
                results.check(f"real site {index}: SEO tab read", got is not None and "error" not in got["last"]["data"],
                              got and got["last"])
                if index == 0:
                    capture(options.captures, "20-sitios-reales-seo")
                view({"inspector": {"tab": "performance"}})
                got = wait_until(lambda: (lambda x: x if x["last"] else None)(view()["inspector"]["performance"]), 25)
                vitals = {v["vital"]: v for v in ((got or {}).get("last") or {}).get("data", {}).get("vitals") or []}
                results.check(f"real site {index}: Rendimiento read (LCP and FCP measured, INP unavailable)",
                              vitals.get("lcp", {}).get("value") and vitals.get("fcp", {}).get("value")
                              and vitals.get("inp", {}).get("value") is None, vitals)
                if index == 0:
                    time.sleep(0.5)
                    capture(options.captures, "21-sitios-reales-rendimiento")
            window.ui("ui.settings", {"theme": "dark", "locale": "en"})
            view({"inspector": {"tab": "details"}})
            time.sleep(1.0)
            capture(options.captures, "14-sitios-reales-oscuro-detalles")
            window.ui("ui.settings", {"theme": "light", "locale": "es"})
        view({"inspector": {"open": True, "tab": "console", "level": "errors", "height": 260}})
        time.sleep(0.3)
    finally:
        window.stop()

    # 12. Restart: preferences come back (inspector open, tab, level, height, splits).
    window = Window(binary, work / "w2.sock", env, work / "window-2.err", options.monitor)
    WINDOW_PID[0] = window.process.pid
    try:
        results.check("second window starts", window.wait_socket())
        v = window.ui("ui.view")
        saved = window.ui("ui.settings")
        results.check("inspector restored open after restart", v["inspector"]["open"], v["inspector"])
        results.check("inspector level and height restored",
                      v["inspector"]["level"] == "errors" and v["inspector"]["height"] == 260, v["inspector"])
        results.check("splits restored after restart", shape in saved["splits"] and abs(saved["splits"][shape][0] - 0.3) < 1e-3, saved["splits"])
    finally:
        window.stop()

    failed = [name for name, ok in results.items if not ok]
    print(f"\n{len(results.items) - len(failed)} PASS / {len(failed)} FAIL")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
