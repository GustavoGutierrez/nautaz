#!/usr/bin/env python3
"""Spec 015 E2E: Canopy design tools (real CEF).

Default: `nautaz serve --headless` on local fixtures (127.0.0.1, no internet) and checks
  K1  capabilities (`commands` lists `canopy`; `capabilities.canopy`).
  K2  inspect: rect, box model, selector, colors and WCAG contrast of known fixture values.
  K3  measure: gap/edges/centers/relation between two buttons 24 px apart (selectors and refs).
  K4  color: the REAL painted pixel of a swatch from the OSR frame, overlays hidden for it.
  K5  font: declared stack, webfont @font-face URL and the font Chromium rendered (DevTools).
  K6  X-Ray summary (overflowing element), find (selector/text/role, same-origin iframe), cssGrid,
      breakpoints, viewport, page (palette + technologies).
  K7  overlays: grid + rulers + drawings + highlights coexist; disabling one never wipes another;
      they are visible in `screenshot` and gone with `hideOverlays:true`.
  K8  exclusions: overlay nodes/labels never reach snapshot/text/html/meta/wait; clicks through an
      overlay reach the page; a strict `revision` ref survives enabling Canopy.
  K9  navigation: tool layers and persisted rulers/shapes come back on the next document; the rest
      is dropped.
  K10 strict CSP + Trusted Types page: overlays still render, no CSP/TT violation is logged.
  K11 lease gating, plan steps, evidence re-execution, `record` (WebM with ffprobe), activity, MCP,
      typed errors (cross-origin ref, bad selector, unknown shape id).
`--real`: the same tools on real public sites (network), with screenshots.
`--window`: the desktop window with its own `--socket` (existing display, never Xephyr, never
  stealing focus): panel chip, "…" menu Canopy section, `ui.canopy` source `ui`, About modal
  (ES/EN, light/dark), and `--shots DIR` window captures.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s3_canopy.py $PWD/target/debug/nautaz
  env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s3_canopy.py $PWD/target/debug/nautaz --real --shots /tmp/c
  DISPLAY=:0 python3 examples/e2e_s3_canopy.py $PWD/target/debug/nautaz --window --monitor DP-1 --shots /tmp/c
"""
import argparse
import http.server
import json
import os
import pathlib
import queue
import shutil
import socket
import struct
import subprocess
import tempfile
import threading
import time
import zlib

# Spec 059: no E2E looks for updates by itself.
os.environ.setdefault("NAUTAZ_NO_UPDATE_CHECK", "1")

ROOT = pathlib.Path(__file__).resolve().parent.parent
FONT = ROOT / "docs/manual-marca/assets/Manrope-Bold.ttf"
NOTE = "NOTE-OVERLAY-7Q"
LABEL = "LABEL-OVERLAY-9Z"

STYLE = """
@font-face{font-family:'TestFont';src:url('/font.ttf') format('truetype');font-weight:700}
body{margin:0;font:16px/1.5 sans-serif;background:#ffffff;color:#172a30}
h1{font-family:'TestFont',serif;font-weight:700;font-size:32px;margin:20px 40px}
.btn{position:absolute;top:100px;width:120px;height:40px;border:0;background:#236f7a;color:#ffffff;font-size:16px}
#a{left:40px} #b{left:184px}
#box{position:absolute;top:200px;left:40px;width:200px;margin:16px;padding:10px 20px;border:2px solid #b23c35}
#swatch{position:absolute;top:200px;left:400px;width:60px;height:60px;background:#d6ae60}
#grid{position:absolute;top:320px;left:40px;width:600px;display:grid;grid-template-columns:100px 1fr 2fr;gap:12px}
#grid div{background:#e7eef0;height:30px}
#over{position:absolute;top:200px;left:600px;width:100px;height:40px}
#over span{display:block;width:300px}
#fr{position:absolute;top:400px;left:40px;width:300px;height:120px;border:0}
#spacer{height:3000px}
@media (min-width:640px){h1{color:#172a30}}
@media (min-width:1024px){h1{letter-spacing:0}}
@media (max-width:767.98px){h1{font-size:28px}}
"""
BODY = """
<h1 id="title">Canopy fixture</h1>
<button class="btn" id="a">Uno</button><button class="btn" id="b">Dos</button>
<div id="box">Caja</div><div id="swatch"></div>
<div id="grid"><div></div><div></div><div></div><div></div></div>
<div id="over"><span>overflowing content wider than its box</span></div>
<iframe id="fr" src="/frame"></iframe>
<div id="spacer"></div>
"""
PAGE = ("<!doctype html><html lang=\"es\"><meta charset=\"utf-8\"><title>Canopy fixture</title>"
        "<meta name=\"generator\" content=\"Hugo 0.120\"><style>" + STYLE + "</style>" + BODY +
        "<script>for(const b of document.querySelectorAll('.btn'))b.onclick=()=>{document.title='clicked '+b.id}</script>")
PAGE2 = "<!doctype html><html><meta charset=utf-8><title>Second</title><style>body{margin:0}h1{margin:40px}</style><h1>Second page</h1><div style='height:2000px'></div>"
FRAME = "<!doctype html><body style='margin:0'><button id='inner' style='margin:10px;width:80px;height:30px'>Dentro</button>"
CSP_PAGE = ("<!doctype html><html><meta charset=utf-8><title>Strict CSP</title>"
            "<link rel=stylesheet href=/csp.css><h1 id=t>Strict CSP and Trusted Types</h1>"
            "<button id=c class=btn>Botón</button><div style='height:2000px'></div>")
CSP_CSS = "body{margin:0;font:16px sans-serif}h1{margin:30px}.btn{position:absolute;top:120px;left:30px;width:140px;height:40px;background:#103e48;color:#fff;border:0}"
CSP = ("default-src 'self'; script-src 'none'; style-src 'self'; img-src 'self'; "
       "require-trusted-types-for 'script'; trusted-types 'none'")
REAL_SITES = ["https://developer.mozilla.org/es/", "https://www.rust-lang.org/",
              "https://alisioair.com/", "https://tracewright.stanify.app/"]


class Results:
    def __init__(self):
        self.passed = self.failed = 0

    def check(self, name, condition, detail=""):
        if condition:
            self.passed += 1
        else:
            self.failed += 1
        suffix = f"  [{str(detail)[:700]}]" if detail and not condition else ""
        print(("PASS " if condition else "FAIL ") + name + suffix, flush=True)
        return bool(condition)


def serve():
    class Handler(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            path = self.path.split("?")[0]
            headers = {}
            if path == "/font.ttf":
                body, kind = FONT.read_bytes(), "font/ttf"
            elif path == "/frame":
                body, kind = FRAME.encode(), "text/html; charset=utf-8"
            elif path == "/page2":
                body, kind = PAGE2.encode(), "text/html; charset=utf-8"
            elif path == "/csp":
                body, kind = CSP_PAGE.encode(), "text/html; charset=utf-8"
                headers["Content-Security-Policy"] = CSP
            elif path == "/csp.css":
                body, kind = CSP_CSS.encode(), "text/css"
            elif path == "/page":
                body, kind = PAGE.encode(), "text/html; charset=utf-8"
            else:
                self.send_response(404)
                self.end_headers()
                return
            self.send_response(200)
            self.send_header("Content-Type", kind)
            self.send_header("Content-Length", str(len(body)))
            for key, value in headers.items():
                self.send_header(key, value)
            self.end_headers()
            self.wfile.write(body)

        def log_message(self, *_):
            pass

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server


def png_rgba(path):
    """Decode the PNGs written by Nautaz (8-bit RGBA, non-interlaced)."""
    data = pathlib.Path(path).read_bytes()
    offset, width, height, payload = 8, None, None, bytearray()
    while offset < len(data):
        length = struct.unpack(">I", data[offset:offset + 4])[0]
        kind = data[offset + 4:offset + 8]
        chunk = data[offset + 8:offset + 8 + length]
        offset += 12 + length
        if kind == b"IHDR":
            width, height = struct.unpack(">II", chunk[:8])
        elif kind == b"IDAT":
            payload.extend(chunk)
        elif kind == b"IEND":
            break
    raw = zlib.decompress(payload)
    stride, rows, previous, pos = width * 4, [], bytearray(width * 4), 0
    for _ in range(height):
        kind = raw[pos]
        pos += 1
        row = bytearray(raw[pos:pos + stride])
        pos += stride
        for i in range(stride):
            left = row[i - 4] if i >= 4 else 0
            up = previous[i]
            if kind == 1:
                row[i] = (row[i] + left) & 0xFF
            elif kind == 2:
                row[i] = (row[i] + up) & 0xFF
            elif kind == 3:
                row[i] = (row[i] + (left + up) // 2) & 0xFF
            elif kind == 4:
                up_left = previous[i - 4] if i >= 4 else 0
                p = left + up - up_left
                pa, pb, pc = abs(p - left), abs(p - up), abs(p - up_left)
                row[i] = (row[i] + (left if pa <= pb and pa <= pc else (up if pb <= pc else up_left))) & 0xFF
        rows.append(bytes(row))
        previous = row
    return width, height, rows


def pixel(image, x, y):
    _, _, rows = image
    return tuple(rows[y][x * 4:x * 4 + 3])


def differing(a, b, box):
    x0, y0, x1, y1 = box
    return sum(1 for y in range(y0, y1) for x in range(x0, x1) if pixel(a, x, y) != pixel(b, x, y))


class App:
    """`serve --headless` or the desktop window, reached over its socket (and stdin)."""

    def __init__(self, binary, work, env, window=False, monitor=None):
        self.sock = work / "c.sock"
        self.binary = binary
        self.env = env
        if window:
            args = [binary, "--socket", str(self.sock)] + (["--monitor", monitor] if monitor else [])
        else:
            args = [binary, "serve", "--headless", "--socket", str(self.sock)]
        self.process = subprocess.Popen(args, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                        stderr=open(work / "nautaz.err", "wb"), text=True, bufsize=1, env=env,
                                        cwd=work)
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
        request = {"id": str(self.counter), "method": method, "params": params or {}}
        self.process.stdin.write(json.dumps(request) + "\n")
        self.process.stdin.flush()
        while True:
            reply = self.replies.get(timeout=timeout)
            if reply.get("id") == str(self.counter):
                return reply

    def raw(self, method, params=None, timeout=60):
        request = {"id": "c", "method": method}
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
        reply = self.raw(method, params, timeout)
        assert reply["ok"], (method, params, reply)
        return reply["result"]

    def canopy(self, space, **params):
        return self.raw("canopy", dict(space=space, **params))

    def wait_ready(self, timeout=40):
        end = time.monotonic() + timeout
        while time.monotonic() < end:
            if self.process.poll() is not None:
                return False
            try:
                if self.raw("capabilities", timeout=5).get("ok"):
                    return True
            except OSError:
                pass
            time.sleep(0.2)
        return False

    def stop(self):
        if self.process.poll() is None:
            try:
                self.raw("shutdown", timeout=15)
            except Exception:  # noqa: BLE001
                pass
            try:
                self.process.wait(timeout=20)
            except subprocess.TimeoutExpired:
                self.process.kill()


def ok(reply):
    return reply.get("ok") is True


def result(reply):
    return reply.get("result") or {}


def code(reply):
    return (reply.get("error") or {}).get("code")


def open_page(app, url, viewport=(1280, 800)):
    space = app.call("space.create", {"viewport": {"width": viewport[0], "height": viewport[1]}})["space"]
    navigate(app, space, url)
    return space


def navigate(app, space, url):
    app.call("navigate", {"space": space, "url": url})
    app.call("wait", {"space": space, "condition": {"kind": "load"}, "timeoutMs": 30000}, timeout=40)
    time.sleep(0.4)


def shot(app, space, **extra):
    path = app.call("screenshot", {"space": space, **extra})["path"]
    return path, png_rgba(path)


def mcp_call(binary, sock, env, tool, arguments):
    process = subprocess.Popen([binary, "mcp", "--socket", str(sock)], stdin=subprocess.PIPE,
                               stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, env=env)
    messages = [
        {"jsonrpc": "2.0", "id": 1, "method": "initialize",
         "params": {"protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": {"name": "e2e", "version": "1"}}},
        {"jsonrpc": "2.0", "method": "notifications/initialized"},
        {"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": tool, "arguments": arguments}},
    ]
    out, _ = process.communicate("\n".join(json.dumps(m) for m in messages) + "\n", timeout=60)
    for line in out.splitlines():
        reply = json.loads(line)
        if reply.get("id") == 2:
            # A mapping refusal is a JSON-RPC error; a daemon error is `isError` content.
            return reply.get("result") or {"isError": True, "error": reply.get("error")}
    return None


def headless(app, base, r, work, options):
    caps = app.call("capabilities")
    r.check("K1 capabilities lists canopy and describes it",
            "canopy" in caps["commands"] and "inspect" in caps["canopy"]["actions"]
            and caps["canopy"]["overlay"]["pointerEvents"] == "none", caps.get("canopy"))
    space = open_page(app, f"{base}/page")

    # --- K2 inspect ----------------------------------------------------------------------
    el = result(app.canopy(space, action="inspect", selector="#a"))["element"]
    r.check("K2 inspect rect, selector and tag",
            el["rect"]["document"] == {"x": 40, "y": 100, "width": 120, "height": 40} and el["selector"] == "#a"
            and el["tag"] == "button" and el["ref"].startswith("r"), el.get("rect"))
    r.check("K2 colors and WCAG contrast (white on #236f7a = 5.79, AA)",
            el["colors"]["background"]["hex"] == "#236f7a" and el["colors"]["text"]["hex"] == "#ffffff"
            and el["contrast"]["ratio"] == 5.79 and el["contrast"]["aa"] is True and el["contrast"]["aaa"] is False,
            (el.get("colors"), el.get("contrast")))
    box = result(app.canopy(space, action="inspect", selector="#box"))["element"]
    r.check("K2 box model of #box (margin 16, padding 10/20, border 2)",
            box["box"]["margin"]["top"] == 16 and box["box"]["padding"] == {"top": 10, "right": 20, "bottom": 10, "left": 20}
            and box["box"]["border"]["left"] == 2 and box["rect"]["document"]["x"] == 56, box.get("box"))
    r.check("K2 nothing drawn by a read (no active layer)", result(app.canopy(space, action="status"))["active"] == [])

    # --- K3 measure ----------------------------------------------------------------------
    m = result(app.canopy(space, action="measure", **{"from": {"selector": "#a"}, "to": {"selector": "#b"}}))["measure"]
    r.check("K3 gap 24 px, left-of, centers 144",
            m["gap"]["horizontal"] == 24 and m["relation"] == "left-of" and m["centers"]["dx"] == 144
            and m["edges"]["top"] == 0 and m["segments"][0]["label"] == "24px", m)
    refs = {n["path"]: n["ref"] for n in app.call("snapshot", {"space": space, "limit": 50})["nodes"]}
    m2 = result(app.canopy(space, action="measure", **{"from": {"ref": refs["button#a"]}, "to": {"ref": refs["button#b"]}}))
    r.check("K3 measure by snapshot refs gives the same gap", m2.get("measure", {}).get("gap", {}).get("horizontal") == 24, m2)
    inside = result(app.canopy(space, action="measure", **{"from": {"selector": "#grid"}, "to": {"selector": "#grid > div"}}))["measure"]
    r.check("K3 container vs child: contains with insets", inside["relation"] == "contains" and inside["insets"]["top"] == 0, inside)

    # --- K4 color ------------------------------------------------------------------------
    c = result(app.canopy(space, action="color", selector="#swatch"))["color"]
    r.check("K4 real painted pixel of the swatch is #d6ae60", c["rendered"]["hex"] == "#d6ae60" and c["css"]["backgroundColor"] == "rgb(214, 174, 96)", c)
    p = result(app.canopy(space, action="color", x=430, y=230))["color"]
    r.check("K4 color by point (device pixel, frame generation)", p["rendered"]["hex"] == "#d6ae60" and p["devicePixel"] == {"x": 430, "y": 230}
            and p["frameGeneration"] > 0, p)

    # --- K5 font -------------------------------------------------------------------------
    f = result(app.canopy(space, action="font", selector="#title"))["font"]
    rendered = f.get("rendered") or []
    r.check("K5 declared stack and computed metrics", f["families"][0] == "TestFont" and f["size"] == "32px" and f["weight"] == "700", f)
    r.check("K5 @font-face URL discovered", any(u.endswith("/font.ttf") for face in f["fontFaces"] for u in face["urls"]), f.get("fontFaces"))
    r.check("K5 rendered font from Chromium (DevTools): the webfont file",
            any(x.get("postScriptName") == "Manrope-Bold" and x.get("isCustomFont") for x in rendered), (rendered, f.get("renderedError")))
    fb = result(app.canopy(space, action="font", selector="#a"))["font"]
    r.check("K5 a system fallback is reported as non-custom", all(not x.get("isCustomFont") for x in fb.get("rendered") or [{}]) and fb.get("rendered"), fb.get("rendered"))

    # --- K6 xray/find/cssGrid/breakpoints/viewport/page ------------------------------------
    xr = result(app.canopy(space, action="xray"))
    summary = xr.get("summary", {})
    r.check("K6 X-Ray summary counts and finds the overflowing #over",
            summary.get("elements", 0) >= 10 and any(o["selector"] == "#over" for o in summary.get("overflowing", [])), summary)
    app.canopy(space, action="xray", on=False)
    fs = result(app.canopy(space, action="find", selector="button", frames=True))
    r.check("K6 find selector across the same-origin iframe", fs["total"] == 3 and any(x.get("inFrame") for x in fs["matches"]), fs)
    ft = result(app.canopy(space, action="find", text="dentro", frames=True))
    r.check("K6 find text (case-insensitive)", ft["total"] == 1 and ft["matches"][0]["tag"] == "button", ft)
    fr = result(app.canopy(space, action="find", role="button", name="Dos"))
    r.check("K6 find role+name", fr["total"] == 1 and fr["matches"][0]["selector"] == "#b", fr)
    g = result(app.canopy(space, action="cssGrid", selector="#grid"))["cssGrid"]
    r.check("K6 cssGrid tracks and gaps", g["grid"] and g["columns"][0] == "100px" and len(g["columns"]) == 3 and g["columnGap"] == "12px", g)
    bp = result(app.canopy(space, action="breakpoints"))["breakpoints"]
    r.check("K6 breakpoints 640/767.98/1024 and current range",
            [b["px"] for b in bp["breakpoints"]] == [640, 767.98, 1024] and bp["current"]["above"] == 1024, bp)
    vp = result(app.canopy(space, action="viewport"))["viewport"]
    r.check("K6 viewport info", vp["viewport"] == {"width": 1280, "height": 800} and vp["devicePixelRatio"] == 1
            and vp["orientation"].startswith("landscape") and vp["breakpointCount"] == 3, vp)
    pg = result(app.canopy(space, action="page", limit=6))
    r.check("K6 page palette ranks painted colors", pg["palette"]["colors"][0]["hex"] == "#ffffff"
            and any(x["hex"] == "#236f7a" for x in pg["palette"]["colors"]), pg.get("palette"))
    r.check("K6 page technologies (meta generator)", any(t["name"] == "Hugo" and t.get("version") == "0.120" for t in pg["technologies"]), pg.get("technologies"))

    # --- K7 overlays coexist ------------------------------------------------------------
    _, clean = shot(app, space)
    for params in [dict(action="grid", size=10), dict(action="ruler", **{"from": {"x": 40, "y": 160}, "to": {"x": 304, "y": 160}}),
                   dict(action="draw", shape="text", x=700, y=320, text=NOTE),
                   dict(action="highlight", selector="#box", label=LABEL, step=1),
                   dict(action="draw", shape="arrow", **{"from": {"x": 600, "y": 120}, "to": {"x": 320, "y": 120}}, label="Mira")]:
        reply = app.canopy(space, **params)
        r.check(f"K7 {params['action']} accepted", ok(reply), reply)
    st = result(app.canopy(space, action="status"))
    r.check("K7 layers coexist", st["active"] == ["grid", "rulers", "drawings"] and st["layers"]["drawings"]["count"] == 3, st)
    _, drawn = shot(app, space)
    r.check("K7 overlays visible in screenshot (grid area changes)", differing(clean, drawn, (700, 500, 900, 600)) > 200)
    path_hidden, hidden = shot(app, space, hideOverlays=True)
    r.check("K7 hideOverlays capture equals the page without overlays", differing(clean, hidden, (0, 0, 1280, 800)) == 0,
            differing(clean, hidden, (0, 0, 1280, 800)))
    app.canopy(space, action="disable", tools=["grid"])
    st = result(app.canopy(space, action="status"))
    r.check("K7 disabling grid keeps rulers and drawings", st["active"] == ["rulers", "drawings"] and st["layers"]["rulers"]["count"] == 1, st)
    _, nogrid = shot(app, space)
    r.check("K7 grid gone from the frame, drawings still there", differing(clean, nogrid, (700, 500, 900, 600)) == 0
            and differing(clean, nogrid, (690, 310, 900, 360)) > 50)
    undo = result(app.canopy(space, action="draw", verb="undo"))
    r.check("K7 undo removes the last shape only", undo.get("removed") == "d3" and undo.get("count") == 2, undo)
    app.canopy(space, action="enable", tools=["grid"])

    # --- K8 exclusions ---------------------------------------------------------------------
    snap = app.call("snapshot", {"space": space, "scope": "html", "limit": 200})
    names = json.dumps(snap)
    r.check("K8 snapshot (scope html) never shows overlay nodes", "nautaz-canopy" not in names and NOTE not in names and LABEL not in names)
    text = app.call("text", {"space": space, "scope": "html", "frames": True})["text"]
    r.check("K8 text never contains overlay labels", NOTE not in text and LABEL not in text and "Canopy fixture" in text)
    html = json.dumps(app.call("html", {"space": space, "selector": "html", "maxChars": 100000}))
    r.check("K8 html of <html> never serializes the overlay host", "nautaz-canopy" not in html and NOTE not in html)
    meta = json.dumps(app.call("meta", {"space": space}))
    r.check("K8 meta unaffected", NOTE not in meta and "nautaz-canopy" not in meta)
    wt = app.raw("wait", {"space": space, "condition": {"kind": "text", "text": NOTE}, "timeoutMs": 800})
    ws = app.raw("wait", {"space": space, "condition": {"kind": "selector", "selector": "nautaz-canopy"}, "timeoutMs": 800})
    r.check("K8 wait text/selector never match the overlay", code(wt) == "WAIT_TIMEOUT" and code(ws) == "WAIT_TIMEOUT", (wt, ws))
    app.canopy(space, action="highlight", selector="#b", label="cover")
    clicked = app.raw("click", {"space": space, "x": 244, "y": 120})
    title = wait_for(lambda: app.call("status", {"space": space})["title"] == "clicked b", 5)
    r.check("K8 a click through a highlight reaches the button (pointer-events none)",
            ok(clicked) and title and result(clicked).get("target", {}).get("tag") == "button", clicked)
    strict = [n for n in app.call("snapshot", {"space": space, "limit": 50})["nodes"] if n["path"] == "button#a"][0]
    revision = app.call("snapshot", {"space": space, "limit": 1}).get("revision")
    app.canopy(space, action="reset")
    app.canopy(space, action="grid")
    app.canopy(space, action="highlight", selector="#a")
    sc = app.raw("click", {"space": space, "ref": strict["ref"], "revision": revision})
    r.check("K8 strict ref revision survives Canopy host insertion and redraws", ok(sc), sc)

    # --- K9 navigation ---------------------------------------------------------------------
    app.canopy(space, action="reset")
    app.canopy(space, action="grid", size=20)
    app.canopy(space, action="ruler", persist=True, **{"from": {"x": 10, "y": 300}, "to": {"x": 210, "y": 300}})
    app.canopy(space, action="ruler", **{"from": {"x": 10, "y": 320}, "to": {"x": 110, "y": 320}})
    app.canopy(space, action="highlight", selector="h1", persist=True, label="Título")
    app.canopy(space, action="highlight", selector="#a")
    navigate(app, space, f"{base}/page2")
    st = wait_for(lambda: (lambda s: s if s["layers"]["rulers"]["count"] == 1 else None)(result(app.canopy(space, action="status"))), 5)
    r.check("K9 after navigation: grid on, persisted ruler/highlight kept, the rest dropped",
            st and st["layers"]["grid"]["on"] and st["layers"]["drawings"]["count"] == 1 and st["persisted"]["rulers"] == 1, st)
    _, after = shot(app, space)
    _, after_clean = shot(app, space, hideOverlays=True)
    r.check("K9 replayed overlays painted on the new document", differing(after, after_clean, (0, 0, 1280, 800)) > 500)
    r.check("K9 persisted selector highlight resolves on the new page (h1 exists)",
            "unresolvedShapes" not in result(app.canopy(space, action="draw", verb="list")))

    # --- K10 strict CSP + Trusted Types ---------------------------------------------------
    csp = open_page(app, f"{base}/csp")
    app.call("console", {"space": csp, "clear": True})
    replies = [app.canopy(csp, action="grid", columns=4, gutter=24, maxWidth=900),
               app.canopy(csp, action="highlight", selector="#c", label="CSP", step=2),
               app.canopy(csp, action="draw", shape="text", x=300, y=200, text="TT ok"),
               app.canopy(csp, action="pageRulers"),
               app.canopy(csp, action="inspect", selector="#c", highlight=True)]
    r.check("K10 every tool works under script-src 'none' + require-trusted-types-for", all(ok(x) for x in replies), [x for x in replies if not ok(x)])
    path_csp, csp_img = shot(app, csp)
    _, csp_clean = shot(app, csp, hideOverlays=True)
    r.check("K10 overlays painted on the strict page", differing(csp_img, csp_clean, (0, 0, 1280, 800)) > 1000)
    errors = app.call("console", {"space": csp, "level": "error"})
    r.check("K10 no CSP/Trusted Types violation logged", not any("Trusted" in json.dumps(e) or "Content Security" in json.dumps(e)
                                                                 for e in errors.get("messages", [])), errors)
    if options.shots:
        shutil.copy(path_csp, pathlib.Path(options.shots) / "s015-csp-overlays.png")

    # --- K11 lease, plan, evidence, record, activity, MCP, errors -----------------------
    lease = app.call("space.claim", {"space": space, "owner": "e2e"})["lease"]
    denied = app.canopy(space, action="grid", on=False)
    read = app.canopy(space, action="viewport")
    allowed = app.canopy(space, action="grid", on=False, lease=lease)
    r.check("K11 overlay changes are lease-gated, reads are not", code(denied) == "LEASE_REQUIRED" and ok(read) and ok(allowed), (denied, allowed))
    plan = app.raw("plan", {"space": space, "lease": lease, "steps": [
        {"op": "canopy", "action": "highlight", "selector": "h1", "step": 1, "label": "Paso 1"},
        {"op": "canopy", "action": "inspect", "selector": "h1", "as": "h"},
        {"op": "canopy", "action": "draw", "verb": "list"}]})
    r.check("K11 plan runs canopy steps", ok(plan) and all(s["ok"] for s in result(plan)["steps"]), plan)
    app.call("evidence", {"space": space, "action": "start", "lease": lease})
    app.canopy(space, action="highlight", selector="h1", label="Ev", lease=lease)
    app.canopy(space, action="find", selector="h1")
    exported = app.call("evidence", {"space": space, "action": "export", "lease": lease})
    timeline = json.loads(pathlib.Path(exported["path"]).joinpath("timeline.json").read_text()) if pathlib.Path(exported.get("path", "/nonexistent")).is_dir() else json.loads(pathlib.Path(exported["timeline"]).read_text())
    steps = timeline["reexecution"]["plan"]["steps"]
    r.check("K11 evidence replays the highlight, not the find (read)",
            any(s.get("op") == "canopy" and s.get("action") == "highlight" for s in steps)
            and not any(s.get("action") == "find" for s in steps) and "lease" not in json.dumps(steps), steps)
    app.call("evidence", {"space": space, "action": "stop", "lease": lease})
    app.call("space.release", {"space": space, "lease": lease})
    rec = app.raw("record", {"space": space, "action": "start", "fps": 10, "maxDurationMs": 20000})
    if ok(rec):
        app.canopy(space, action="reset")
        for step, selector in enumerate(["h1"], start=1):
            app.canopy(space, action="highlight", selector=selector, step=step, label=f"Paso {step}")
            time.sleep(0.8)
        app.canopy(space, action="laser", x=200, y=100, durationMs=800)
        time.sleep(1.0)
        stopped = app.call("record", {"space": space, "action": "stop"})["recording"]
        probe = subprocess.run(["ffprobe", "-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0", stopped["path"]],
                               capture_output=True, text=True) if shutil.which("ffprobe") else None
        r.check("K11 a guided recording with highlights is a valid WebM", stopped["bytes"] > 0 and (probe is None or probe.returncode == 0), stopped)
        if options.shots:
            shutil.copy(stopped["path"], pathlib.Path(options.shots) / "s015-guided.webm")
    else:
        r.check("K11 record available (build with --features recording)", False, rec)
    acts = app.call("activity", {"space": space, "kinds": ["command"], "limit": 500})["entries"]
    r.check("K11 activity records canopy (source socket, no parameters)",
            any(e["method"] == "canopy" and e["source"] == "socket" for e in acts) and LABEL not in json.dumps(acts))
    mcp = mcp_call(app.binary, app.sock, app.env, "inspect", {"action": "canopy", "space": space, "canopy": {"action": "viewport"}})
    r.check("K11 MCP inspect canopy", mcp and not mcp.get("isError") and "viewport" in mcp["content"][0]["text"], mcp)
    mcp_bad = mcp_call(app.binary, app.sock, app.env, "inspect", {"action": "canopy", "space": space, "canopy": {"action": "grid"}})
    r.check("K11 MCP refuses an overlay change through inspect", mcp_bad and mcp_bad.get("isError"), mcp_bad)
    r.check("K11 cross-origin frame ref -> UNSUPPORTED_FRAME", code(app.canopy(space, action="inspect", ref="f1:r1")) == "UNSUPPORTED_FRAME")
    r.check("K11 bad selector -> INVALID_SELECTOR", code(app.canopy(space, action="inspect", selector="a[")) == "INVALID_SELECTOR")
    r.check("K11 no match -> NO_MATCH", code(app.canopy(space, action="inspect", selector="#nope")) == "NO_MATCH")
    r.check("K11 unknown shape id -> CANOPY_NOT_FOUND", code(app.canopy(space, action="draw", verb="remove", id="d999")) == "CANOPY_NOT_FOUND")
    r.check("K11 invalid params -> INVALID_ARGUMENT", code(app.canopy(space, action="grid", size=1)) == "INVALID_ARGUMENT")
    if options.shots:
        app.canopy(space, action="reset")
        navigate(app, space, f"{base}/page")
        for params in [dict(action="grid", size=8), dict(action="pageRulers"),
                       dict(action="measure", draw=True, **{"from": {"selector": "#a"}, "to": {"selector": "#b"}}),
                       dict(action="inspect", selector="#box", highlight=True),
                       dict(action="highlight", selector="#swatch", step=1, label="Color real"),
                       dict(action="draw", shape="arrow", **{"from": {"x": 700, "y": 150}, "to": {"x": 470, "y": 220}}),
                       dict(action="draw", shape="text", x=700, y=130, text="Nota de Canopy")]:
            app.canopy(space, **params)
        path, _ = shot(app, space)
        shutil.copy(path, pathlib.Path(options.shots) / "s015-fixture-overlays.png")


def wait_for(predicate, timeout=10.0):
    end = time.monotonic() + timeout
    value = None
    while time.monotonic() < end:
        value = predicate()
        if value:
            return value
        time.sleep(0.2)
    return value


def real_sites(app, r, options):
    for index, url in enumerate(REAL_SITES):
        space = app.call("space.create", {"viewport": {"width": 1366, "height": 860}})["space"]
        try:
            app.call("navigate", {"space": space, "url": url})
            app.raw("wait", {"space": space, "condition": {"kind": "load"}, "timeoutMs": 45000}, timeout=60)
            time.sleep(2.0)
            host = url.split("/")[2]
            replies = {
                "inspect": app.canopy(space, action="inspect", selector="h1, h2, a"),
                "find": app.canopy(space, action="find", role="link", limit=5),
                "font": app.canopy(space, action="font", selector="body"),
                "page": app.canopy(space, action="page", limit=8),
                "xray": app.canopy(space, action="xray", maxElements=1500),
                "breakpoints": app.canopy(space, action="breakpoints", draw=True),
                "grid": app.canopy(space, action="grid", columns=12, gutter=24, maxWidth=1200),
                "rulers": app.canopy(space, action="pageRulers"),
            }
            failing = {k: v.get("error") for k, v in replies.items() if not ok(v)}
            r.check(f"R{index + 1} {host}: inspect/find/font/page/xray/breakpoints/grid", not failing, failing)
            el = result(replies["inspect"]).get("element") or {}
            if el:
                app.canopy(space, action="highlight", ref=el["ref"], label=el["tag"], step=1)
            links = result(replies["find"]).get("matches", [])
            if len(links) >= 2:
                mr = app.canopy(space, action="measure", draw=True, **{"from": {"ref": links[0]["ref"]}, "to": {"ref": links[1]["ref"]}})
                r.check(f"R{index + 1} {host}: measure between two links", ok(mr), mr)
            fonts = result(replies["font"]).get("font", {})
            techs = [t["name"] for t in result(replies["page"]).get("technologies", [])]
            print(f"     {host}: rendered font {[(x.get('familyName'), x.get('isCustomFont')) for x in fonts.get('rendered') or []]}"
                  f" techs {techs} xray {result(replies['xray']).get('summary', {}).get('elements')}"
                  f" breakpoints {len(result(replies['breakpoints']).get('breakpoints', {}).get('breakpoints', []))}", flush=True)
            snapshot = json.dumps(app.call("snapshot", {"space": space, "limit": 100}))
            r.check(f"R{index + 1} {host}: snapshot unaffected by overlays", "nautaz-canopy" not in snapshot)
            path, image = shot(app, space)
            _, clean = shot(app, space, hideOverlays=True)
            r.check(f"R{index + 1} {host}: overlays visible, hideOverlays clean", differing(image, clean, (0, 0, 1366, 860)) > 1000)
            if options.shots:
                shutil.copy(path, pathlib.Path(options.shots) / f"s015-real-{host.replace('.', '-')}.png")
        except Exception as error:  # noqa: BLE001
            r.check(f"R{index + 1} {url}", False, repr(error))
        finally:
            app.raw("space.close", {"space": space})


def own_window(pid):
    """The window of OUR process (other Nautaz windows of the user share the title)."""
    import re
    tree = subprocess.run(["xwininfo", "-root", "-tree"], capture_output=True, text=True).stdout
    for line in tree.splitlines():
        if '"Nautaz Browser"' not in line:
            continue
        match = re.search(r"(0x[0-9a-f]+)", line)
        if not match:
            continue
        prop = subprocess.run(["xprop", "-id", match.group(1), "_NET_WM_PID"], capture_output=True, text=True).stdout
        if prop.strip().endswith(f"= {pid}"):
            return match.group(1)
    return None


def window_checks(app, base, r, options):
    space = open_page(app, f"{base}/page", viewport=(1100, 700))
    on = app.stdin("ui.canopy", {"space": space, "tool": "grid", "on": True})
    r.check("W1 ui.canopy toggles the grid through the menu path", on.get("ok"), on)
    app.stdin("ui.canopy", {"space": space, "tool": "pageRulers", "on": True})
    app.canopy(space, action="highlight", selector="#box", label="Caja", step=1)
    app.canopy(space, action="measure", draw=True, **{"from": {"selector": "#a"}, "to": {"selector": "#b"}})
    sources = {(e["method"], e["source"]) for e in app.call("activity", {"space": space, "kinds": ["command"], "limit": 500})["entries"]}
    r.check("W2 activity records the window toggle with source ui", ("canopy", "ui") in sources, sources)
    view = wait_for(lambda: (lambda v: v if v.get("canopy") else None)(app.stdin("ui.view")["result"]), 5)
    r.check("W3 panel chip reports the active layers", view and any("grid" in json.dumps(x) for x in [view.get("canopy")]), view and view.get("canopy"))
    wid = own_window(app.process.pid) if options.shots else None

    def capture(name):
        if wid and options.shots:
            time.sleep(1.0)
            subprocess.run(["import", "-window", wid, str(pathlib.Path(options.shots) / name)], check=False)
            print("shot:", name, flush=True)

    capture("s015-window-overlays.png")
    app.stdin("ui.view", {"menu": {"space": space, "open": True}})
    menu = wait_for(lambda: (lambda v: v if (v.get("menu") or {}).get("space") == space else None)(app.stdin("ui.view")["result"]), 5)
    r.check("W4 panel menu opens with the Canopy section", menu, menu)
    capture("s015-window-menu-es.png")
    app.stdin("ui.view", {"menu": {"space": space, "open": False}})
    for theme, locale in [("light", "es"), ("dark", "es"), ("light", "en"), ("dark", "en")]:
        app.stdin("ui.settings", {"theme": theme, "locale": locale})
        opened = app.stdin("ui.view", {"about": {"open": True}})
        r.check(f"W5 About modal opens ({theme}, {locale})", opened.get("ok") and opened["result"]["about"]["open"], opened)
        capture(f"s015-about-{locale}-{theme}.png")
        closed = app.stdin("ui.view", {"about": {"open": False}})
        r.check(f"W5 About modal closes ({theme}, {locale})", closed.get("ok") and not closed["result"]["about"]["open"], closed)
    app.stdin("ui.settings", {"theme": "light", "locale": "en"})
    app.stdin("ui.view", {"menu": {"space": space, "open": True}})
    capture("s015-window-menu-en.png")
    app.stdin("ui.view", {"menu": {"space": space, "open": False}})
    app.stdin("ui.settings", {"theme": "light", "locale": "es"})
    cleared = app.stdin("ui.canopy", {"space": space, "clear": True})
    r.check("W6 clear from the window resets every layer", cleared.get("ok") and result(app.canopy(space, action="status"))["active"] == [], cleared)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    parser.add_argument("--real", action="store_true")
    parser.add_argument("--window", action="store_true")
    parser.add_argument("--monitor")
    parser.add_argument("--shots")
    options = parser.parse_args()
    if options.shots:
        pathlib.Path(options.shots).mkdir(parents=True, exist_ok=True)
    binary = str(pathlib.Path(options.binary).resolve())
    work = pathlib.Path(tempfile.mkdtemp(prefix="nautaz-e2e-canopy-", dir=os.environ.get("TMPDIR")))
    env = dict(os.environ, LD_LIBRARY_PATH=str(pathlib.Path(binary).parent), NAUTAZ_ARTIFACTS=str(work / "artifacts"),
               NAUTAZ_CONFIG_DIR=str(work / "config"))
    server = serve()
    base = f"http://127.0.0.1:{server.server_address[1]}"
    r = Results()
    app = App(binary, work, env, window=options.window, monitor=options.monitor)
    try:
        if not r.check("K0 nautaz ready", app.wait_ready()):
            return 1
        if options.window:
            window_checks(app, base, r, options)
        elif options.real:
            real_sites(app, r, options)
        else:
            headless(app, base, r, work, options)
    finally:
        app.stop()
        server.shutdown()
    print(f"\n{r.passed} PASS / {r.failed} FAIL", flush=True)
    return 0 if r.failed == 0 else 1


if __name__ == "__main__":
    raise SystemExit(main())
