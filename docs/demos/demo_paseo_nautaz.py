#!/usr/bin/env python3
"""Nautaz demo: "paseo por Nautaz", a guided, visual tour of the desktop window.

The script launches the installed `nautaz` window itself, keeping a stdin pipe ONLY for the
desktop test/demo hooks `ui.view` (select a space, drive the shared inspector). Everything else
goes through `nautaz cli METHOD PARAMS` over the window's daemon socket (spec 009); both
channels work at the same time. No OS input is faked: the agent cursor, clicks, typing,
scrolling and touch gestures are protocol commands rendered inside each space.

Five spaces work in parallel in the mosaic: Alisio (desktop, animated site, measured with
Canopy and recorded to WebM), Alisio 390x844 (touch reading), MDN (search, SEO, PDF), a local
"errors" lab page (real console messages and failing requests every few seconds) and a local
animation lab (CSS + canvas) that later visits Tracewright and Rust while evidence is on.
Elements are found at run time with `snapshot` / `canopy find`; no refs are hardcoded.

Usage:
    NAUTAZ_ARTIFACTS=~/nautaz-tour python3 docs/demos/demo_paseo_nautaz.py --keep
    python3 docs/demos/demo_paseo_nautaz.py --pace 0                 # fast verification run
    python3 docs/demos/demo_paseo_nautaz.py --keep --screen-record /tmp/paseo.mp4

Options: --bin, --socket, --pace, --lang es|en, --keep, --shutdown, --attach, --screen-record.
See docs/demos/demo-paseo-nautaz.md.
"""
import argparse
import http.server
import json
import math
import os
import random
import shutil
import socket
import subprocess
import sys
import threading
import time

MOBILE = {"width": 390, "height": 844}
# web.dev thresholds (good, poor)
CWV = {"lcp": (2500, 4000), "cls": (0.1, 0.25), "fcp": (1800, 3000), "ttfb": (800, 1800)}

ANIM = """<!doctype html><html lang="es"><meta charset="utf-8"><title>Nautaz Lab · animación</title>
<meta name="viewport" content="width=device-width"><style>
body{margin:0;height:100vh;overflow:hidden;font:600 28px system-ui,sans-serif;color:#fff;background:#0d2b33}
canvas{position:fixed;inset:0}.b{position:absolute;width:120px;height:120px;border-radius:28px;opacity:.85;
animation:m 2.6s ease-in-out infinite alternate}.b:nth-of-type(1){top:120px;background:#f3b33d}
.b:nth-of-type(2){top:340px;animation-duration:1.7s;background:#e5533d}.b:nth-of-type(3){top:560px;animation-duration:1.1s;background:#8fd3c7}
@keyframes m{from{transform:translateX(40px) rotate(0)}to{transform:translateX(1080px) rotate(360deg)}}
h1{position:absolute;left:40px;bottom:24px;margin:0;font-size:30px}</style>
<canvas id=c></canvas><div class=b></div><div class=b></div><div class=b></div><h1>Nautaz Lab · CSS + canvas</h1><script>
const c=document.getElementById('c'),x=c.getContext('2d');c.width=innerWidth;c.height=innerHeight;
function f(t){x.fillStyle='rgba(13,43,51,.25)';x.fillRect(0,0,c.width,c.height);
for(let i=0;i<48;i++){x.fillStyle='hsl('+(i*7+t/30)%360+',70%,60%)';x.beginPath();
x.arc((Math.sin(t/900+i)*.45+.5)*c.width,(Math.cos(t/1100+i*1.7)*.45+.5)*c.height,8+i%5*6,0,7);x.fill();}
requestAnimationFrame(f)}requestAnimationFrame(f);</script></html>"""

ERRORS = """<!doctype html><html lang="es"><meta charset="utf-8"><title>Nautaz Lab · errores</title>
<style>body{margin:0;font:15px/1.5 ui-monospace,monospace;background:#101418;color:#d8dee4}
header{padding:18px 28px;background:#1d252c;font:600 22px system-ui,sans-serif;display:flex;gap:14px;align-items:center}
.dot{width:14px;height:14px;border-radius:50%;background:#e5533d;animation:p 1s infinite alternate}
@keyframes p{to{opacity:.2;transform:scale(1.6)}}ol{margin:0;padding:16px 28px 16px 60px}li{padding:2px 0}
.info{color:#8fd3c7}.warn{color:#f3b33d}.error{color:#ff7b6b}</style>
<header><span class=dot></span>Nautaz Lab · consola y red que fallan</header><ol id=log></ol><script>
let n=0;const log=document.getElementById('log');
function line(k,t){const li=document.createElement('li');li.className=k;li.textContent=new Date().toLocaleTimeString()+'  '+k.toUpperCase()+'  '+t;
log.prepend(li);while(log.children.length>40)log.lastChild.remove();}
function tick(){n++;console.info('lab tick '+n);line('info','tick '+n);
console.warn('lab: respuesta lenta simulada #'+n);line('warn','respuesta lenta #'+n);
console.error('lab: fallo de validación #'+n);line('error','fallo de validación #'+n);
fetch('/api/missing?n='+n).then(r=>line(r.ok?'info':'error','GET /api/missing -> '+r.status));
fetch('/api/flaky').then(r=>line(r.ok?'info':'error','GET /api/flaky -> '+r.status));
if(n%2==0)setTimeout(()=>{throw new Error('lab: excepción no capturada #'+n)},10);}
tick();setInterval(tick,3000);</script></html>"""


class Fixture(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        path = self.path.split("?")[0]
        pages = {"/anim": ANIM, "/errors": ERRORS}
        status, body = (200, pages[path]) if path in pages else ((500, "flaky") if path == "/api/flaky" else (404, "missing"))
        data = body.encode()
        self.send_response(status)
        self.send_header("Content-Type", "text/html; charset=utf-8" if status == 200 else "text/plain")
        self.send_header("Content-Length", str(len(data)))
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        self.wfile.write(data)

    def log_message(self, *_):
        pass


class NautazError(Exception):
    def __init__(self, method, error):
        self.code = (error or {}).get("code", "UNKNOWN")
        super().__init__(f"{method}: {self.code} {str((error or {}).get('message', ''))[:160]}")


class Tour:
    def __init__(self, args):
        self.args, self.es = args, args.lang == "es"
        self.spaces, self.labels, self.cursor = {}, {}, {}
        self.artifacts, self.results, self.report = [], [], {}
        self.artifacts_dir = None
        self.window = None
        self.ui_out = None
        self.ui_seq = 0
        self.ambient = {}
        self.ambient_errors = 0
        self.ambient_stats = {}  # key -> [moves, rtts_ms]
        self.ambient_lock = threading.Lock()
        self.ambient_cursor = {}
        self.base = None

    # ---------- channels ----------
    def cli(self, method, params=None, timeout=25):
        cmd = [self.args.bin, "cli", method]
        if params is not None:
            cmd.append(json.dumps(params, ensure_ascii=False))
        if self.args.socket:
            cmd += ["--socket", self.args.socket]
        try:
            p = subprocess.run(cmd, capture_output=True, text=True, timeout=timeout)
        except subprocess.TimeoutExpired:
            raise NautazError(method, {"code": "CLIENT_TIMEOUT", "message": f"> {timeout}s"})
        line = next((l for l in p.stdout.splitlines() if l.startswith("{")), "")
        if not line:
            raise NautazError(method, {"code": "NO_RESPONSE", "message": (p.stderr or p.stdout).strip()})
        msg = json.loads(line)
        if not msg.get("ok"):
            raise NautazError(method, msg.get("error"))
        return msg.get("result") or {}

    def socket_path(self):
        if self.args.socket:
            return self.args.socket
        run = os.environ.get("XDG_RUNTIME_DIR")
        return os.path.join(run, "nautaz", "nautaz.sock") if run else None

    def raw(self, method, params=None, timeout=10):
        """One request straight over the daemon socket (what `nautaz cli` does, without a process
        per call): the concurrent agent cursors send 15-30 moves/s each. Falls back to `cli`."""
        path = self.socket_path()
        if not path or not hasattr(socket, "AF_UNIX"):
            return self.cli(method, params, timeout=timeout)
        req = {"id": "tour-ambient", "method": method}
        if params is not None:
            req["params"] = params
        with socket.socket(socket.AF_UNIX) as s:
            s.settimeout(timeout)
            s.connect(path)
            s.sendall((json.dumps(req) + "\n").encode())
            data = b""
            while not data.endswith(b"\n"):
                chunk = s.recv(65536)
                if not chunk:
                    break
                data += chunk
        msg = json.loads(data or b"{}")
        if not msg.get("ok"):
            raise NautazError(method, msg.get("error"))
        return msg.get("result") or {}

    def sp(self, key, method, params=None, **kw):
        p = dict(params or {})
        p["space"] = self.spaces[key]
        return self.cli(method, p, **kw)

    def ui(self, params):
        """Desktop-only stdin hook `ui.view` (test/demo hook, not protocol). Needs our own window."""
        if not self.window or self.window.poll() is not None:
            return None
        self.ui_seq += 1
        rid = f"tour-ui-{self.ui_seq}"
        self.window.stdin.write(json.dumps({"id": rid, "method": "ui.view", "params": params}) + "\n")
        self.window.stdin.flush()
        deadline = time.time() + 5
        while time.time() < deadline:
            with open(self.ui_out, encoding="utf-8", errors="replace") as fh:
                for line in fh:
                    if rid in line:
                        msg = json.loads(line)
                        if not msg.get("ok"):
                            raise NautazError("ui.view", msg.get("error"))
                        return msg.get("result")
            time.sleep(0.1)
        raise NautazError("ui.view", {"code": "NO_RESPONSE", "message": rid})

    # ---------- narration ----------
    def say(self, es, en):
        print(f"   {es if self.es else en}", flush=True)

    def show(self, data, limit=240):
        s = json.dumps(data, ensure_ascii=False, separators=(",", ":"))
        print(f"   -> {s[:limit]}{'...' if len(s) > limit else ''}", flush=True)

    def beat(self, factor=1.0):
        if self.args.pace > 0:
            time.sleep(self.args.pace * factor)

    def keep(self, kind, path, **extra):
        if path:
            self.artifacts.append(dict(kind=kind, path=path, **{k: v for k, v in extra.items() if v is not None}))

    # ---------- agent gestures (all protocol commands) ----------
    def glide(self, key, tx, ty, steps=12, delay=0.03):
        vw, vh = self.viewport(key)
        tx, ty = max(4, min(int(tx), vw - 4)), max(4, min(int(ty), vh - 4))
        sx, sy = self.cursor.get(key, (vw // 2, vh // 2))
        for i in range(1, steps + 1):
            e = 0.5 - 0.5 * math.cos(math.pi * i / steps)
            self.sp(key, "mouseMove", {"x": int(sx + (tx - sx) * e), "y": int(sy + (ty - sy) * e)})
            time.sleep(delay)
        self.cursor[key] = (tx, ty)

    def viewport(self, key):
        return (MOBILE["width"], MOBILE["height"]) if key == "mobile" else (1280, 800)

    def aim(self, key, match, hover=True):
        v = match["viewport"]
        self.glide(key, v["x"] + min(v["width"], 240) / 2, v["y"] + min(v["height"], 40) / 2)
        if hover:
            try:
                self.sp(key, "hover", {"ref": match["ref"]})
            except NautazError as e:  # a sticky header or overlay covers it: the glide already showed intent
                if e.code not in ("TARGET_OBSCURED", "OUT_OF_VIEWPORT", "STALE_REFERENCE"):
                    raise

    def smooth_scroll(self, key, total, step=160, delay=0.05):
        for _ in range(max(1, abs(total) // step)):
            self.sp(key, "scrollBy", {"dy": step if total > 0 else -step})
            time.sleep(delay)

    def wait_load(self, key, ms=15000):
        """Polls `status` until the page is loaded and painted. A `wait load` would hold the engine
        for the whole load (commands run one at a time, spec 016 D1) and freeze the other cursors."""
        deadline = time.time() + ms / 1000
        while time.time() < deadline:
            st = self.sp(key, "status")
            if st.get("phase") in ("loaded", "failed") and (st.get("frameGeneration") or 0) > 0:
                return {"matched": st.get("phase") == "loaded", "title": st.get("title")}
            time.sleep(0.2)
        return {"matched": False}

    def find(self, key, **query):
        return self.sp(key, "canopy", dict(action="find", limit=query.pop("limit", 20), **query)).get("matches", [])

    def find_cta(self, key, names):
        cands = [m for m in self.find(key, role="link", limit=80) + self.find(key, role="button", limit=40)
                 if m.get("visible", True) and m.get("inViewport") and m["viewport"]["height"] >= 24 and m["viewport"]["y"] > 90]
        for wanted in names:
            for m in cands:
                if wanted.lower() in (m.get("name") or "").lower():
                    return m
        return max(cands, key=lambda m: m["viewport"]["width"] * m["viewport"]["height"], default=None)

    # ---------- ambient activity (background threads) ----------
    def start_ambient(self, key, fn):
        stop = threading.Event()

        def run():
            k = 0
            while not stop.is_set():
                try:
                    fn(k, stop)
                except Exception:
                    self.ambient_errors += 1
                    stop.wait(1.0)
                k += 1

        th = threading.Thread(target=run, daemon=True)
        self.ambient[key] = (stop, th)
        th.start()

    def stop_ambient(self, key):
        stop, th = self.ambient.pop(key, (None, None))
        if stop:
            stop.set()
            th.join(timeout=5)

    def ambient_move(self, k, x, y):
        t0 = time.time()
        self.raw("mouseMove", {"space": self.spaces[k], "x": int(x), "y": int(y)})
        with self.ambient_lock:
            st = self.ambient_stats.setdefault(k, [0, []])
            st[0] += 1
            st[1].append((time.time() - t0) * 1000)
        self.ambient_cursor[k] = (int(x), int(y))

    def ambient_glide(self, k, tx, ty, stop, seconds=0.9, rate=25):
        """Eased path (cosine) at `rate` moves/s from the space's last cursor point."""
        vw, vh = self.viewport(k)
        tx, ty = max(4, min(tx, vw - 4)), max(4, min(ty, vh - 4))
        sx, sy = self.ambient_cursor.get(k, (vw // 2, vh // 2))
        steps = max(2, int(seconds * rate))
        for i in range(1, steps + 1):
            if stop.is_set():
                return
            e = 0.5 - 0.5 * math.cos(math.pi * i / steps)
            self.ambient_move(k, sx + (tx - sx) * e, sy + (ty - sy) * e)
            stop.wait(1 / rate)

    def ambient_lissajous(self, k, stop):
        """Agent cursor drawing a smooth curve over the animation lab (~25 moves/s)."""
        t = k * 0.05
        self.ambient_move("anim", 640 + 460 * math.sin(t * 1.3), 400 + 260 * math.sin(t * 2.1))
        stop.wait(0.04)

    def ambient_errors_reader(self, k, stop):
        """Errors lab: the cursor reads the log line by line, clicks the header (a safe, inert
        element) now and then and scrolls the list a little. Moves, clicks and scrolls are
        page-local input: they never wait for another space's command (spec 016 D1b)."""
        # One read now and then: a snapshot is an engine command and waits its turn (spec 016).
        rows = self.raw("snapshot", {"space": self.spaces["errors"], "role": "listitem", "limit": 12}).get("nodes", []) if k % 40 == 0 else None
        if rows is not None:
            self.ambient_rows = rows
        rows = getattr(self, "ambient_rows", [])
        if rows:
            r = rows[k % len(rows)]["rect"]
            self.ambient_glide("errors", r["x"] + 60 + random.randint(0, 260), r["y"] + r["height"] / 2, stop, seconds=0.8)
        else:
            self.ambient_glide("errors", random.randint(80, 1100), random.randint(90, 700), stop, seconds=0.8)
        if k % 5 == 4:
            self.ambient_glide("errors", 300, 30, stop, seconds=0.6)
            self.raw("click", {"space": self.spaces["errors"], "x": 300, "y": 30})
        if k % 7 == 6:
            for dy in (120, 120, -120, -120):
                self.raw("scrollBy", {"space": self.spaces["errors"], "dy": dy})
                stop.wait(0.12)
        stop.wait(0.15)

    def ambient_touch_reading(self, k, stop):
        """Mobile reader: a touch swipe down/up the page, then the cursor glides to the next spot."""
        down = (k // 4) % 2 == 0
        a, b = ({"x": 195, "y": 650}, {"x": 195, "y": 260}) if down else ({"x": 195, "y": 260}, {"x": 195, "y": 650})
        self.raw("touch", {"space": self.spaces["mobile"], "gesture": {"kind": "swipe", "from": a, "to": b, "durationMs": 450, "steps": 12}})
        self.ambient_glide("mobile", random.randint(60, 330), random.randint(140, 700), stop, seconds=1.0)

    def ambient_report(self):
        out = {}
        for key, (moves, rtts) in self.ambient_stats.items():
            rtts = sorted(rtts)
            pick = lambda q: round(rtts[max(0, math.ceil(q * len(rtts)) - 1)], 1) if rtts else None
            out[key] = {"moves": moves, "rttMsP50": pick(0.5), "rttMsP95": pick(0.95), "rttMsMax": pick(1.0)}
        return out

    # ---------- scenes ----------
    def run_scene(self, n, total, es, en, fn):
        print(f"\n[{n}/{total}] {es if self.es else en}", flush=True)
        t0 = time.time()
        try:
            fn()
            self.results.append({"scene": n, "ok": True, "s": round(time.time() - t0, 1)})
        except Exception as e:  # report and continue
            print(f"   ! {'falló' if self.es else 'failed'}: {e}", flush=True)
            self.results.append({"scene": n, "ok": False, "s": round(time.time() - t0, 1), "error": str(e)[:200]})
        self.beat(0.5)

    def s_capabilities(self):
        c = self.cli("capabilities")
        w = c.get("window") or {}
        self.artifacts_dir = (c.get("artifacts") or {}).get("dir")
        mem = self.cli("memory", {}).get("app", {})
        self.report["capabilities"] = {
            "engine": c.get("engine"), "window": w.get("present"), "socket": (w.get("socket") or {}).get("status"),
            "monitors": len(w.get("monitors", [])), "appMiB": round(mem.get("bytes", 0) / 2**20) if mem.get("available") else None,
            "canopyTools": len((c.get("canopy") or {}).get("actions", [])), "recording": (c.get("recording") or {}).get("available"),
        }
        self.say("Ventana abierta y socket escuchando: todo lo que sigue lo hace un agente por el protocolo.",
                 "Window open and socket listening: everything that follows is an agent using the protocol.")
        self.show(self.report["capabilities"])

    def s_spaces(self):
        plan = [("alisio", "Alisio", "https://alisioair.com/"), ("mobile", "Alisio 390x844", "https://alisioair.com/"),
                ("mdn", "MDN", "https://developer.mozilla.org/es/"), ("errors", "Lab errores", f"{self.base}/errors"),
                ("anim", "Lab animación", f"{self.base}/anim")]
        for key, label, _ in plan:
            self.spaces[key] = self.cli("space.create", {"viewport": MOBILE} if key == "mobile" else {})["space"]
            self.labels[key] = label
        for key, _, url in plan:
            self.sp(key, "navigate", {"url": url})
        self.cli("layout", {"action": "restore"})
        self.say("Cinco espacios a la vez en el mosaico; cada cabecera muestra favicon, candado y RAM.",
                 "Five spaces at once in the mosaic; each header shows favicon, padlock and RAM.")
        loads = {self.labels[k]: (self.wait_load(k).get("title") or "timeout")[:30] for k, _, _ in plan}
        self.start_ambient("anim", self.ambient_lissajous)
        self.start_ambient("errors", self.ambient_errors_reader)
        self.start_ambient("mobile", self.ambient_touch_reading)
        self.say("Tres cursores de agente a la vez: dibuja sobre el Lab animado, lee el log del Lab de errores "
                 "y desliza el móvil con gestos táctiles reales, mientras el paseo sigue.",
                 "Three agent cursors at once: drawing over the animation lab, reading the errors lab log and "
                 "swiping the mobile space with real touch gestures, while the tour goes on.")
        self.show(loads)
        self.beat(1.0)

    def s_mdn_search(self):
        k = "mdn"
        buttons = self.sp(k, "snapshot", {"role": "button", "limit": 60}).get("nodes", [])
        btn = next((n for n in buttons if any(w in (n.get("name") or "").lower() for w in ("buscar en", "search the site"))), None) \
            or next((n for n in buttons if "buscar" in (n.get("name") or "").lower() or "search" in (n.get("name") or "").lower()), None)
        focus = None
        if btn:
            r = btn["rect"]
            self.glide(k, r["x"] + r["width"] / 2, r["y"] + r["height"] / 2)
            self.sp(k, "hover", {"ref": btn["ref"]})
            self.beat(0.2)
            focus = self.sp(k, "click", {"ref": btn["ref"]}).get("focus", {}).get("after")
        if not (focus or {}).get("editable"):
            fields = [n for role in ("searchbox", "combobox", "textbox") for n in self.sp(k, "snapshot", {"role": role, "limit": 5}).get("nodes", [])]
            if not fields:
                raise NautazError("snapshot", {"code": "NO_SEARCH", "message": "no search control found"})
            focus = self.sp(k, "click", {"ref": fields[0]["ref"]}).get("focus", {}).get("after")
        for chunk in ("ca", "nv", "as"):
            self.sp(k, "type", {"text": chunk})
            time.sleep(0.18)
        try:
            self.sp(k, "wait", {"condition": {"kind": "role", "role": "option"}, "timeoutMs": 6000}, timeout=15)
        except NautazError:
            pass
        opts = self.sp(k, "snapshot", {"role": "option", "limit": 5}).get("nodes", [])
        if opts:
            r = opts[0]["rect"]
            self.glide(k, r["x"] + 120, r["y"] + r["height"] / 2)
        self.say("MDN: el agente encuentra «Buscar» por snapshot, hace clic, escribe «canvas» y pulsa Enter.",
                 "MDN: the agent finds the search button by snapshot, clicks it, types «canvas» and presses Enter.")
        self.beat(0.5)
        before = self.sp(k, "status")
        self.sp(k, "press", {"key": "Enter"})
        after = self.wait_navigation(k, before.get("navigationId"))
        if after is None and opts:  # Enter did not navigate: open the first suggestion instead
            self.sp(k, "click", {"ref": opts[0]["ref"]})
            after = self.wait_navigation(k, before.get("navigationId"))
        if after is None:
            raise NautazError("press Enter", {"code": "NO_NAVIGATION", "message": "the search did not navigate"})
        self.wait_load(k)
        st = self.sp(k, "status")
        self.glide(k, 420, 300)
        self.smooth_scroll(k, 640)
        shot = self.sp(k, "screenshot", {"cursor": True})
        self.keep("screenshot-mdn-result", shot.get("path"))
        self.report["mdnSearch"] = {"field": (focus or {}).get("role"), "suggestions": [(o.get("name") or "")[:45] for o in opts[:3]],
                                    "submitted": "Enter", "url": st.get("url"), "title": st.get("title")}
        self.say(f"Resultado: «{st.get('title')}».", f"Result: «{st.get('title')}».")
        self.show(self.report["mdnSearch"], 360)
        self.beat(0.5)
        self.sp(k, "scrollTo", {"edge": "top"})

    def wait_navigation(self, key, nav_id, seconds=12):
        """Polls status until navigationId moves past nav_id; None on timeout."""
        deadline = time.time() + seconds
        while time.time() < deadline:
            st = self.sp(key, "status")
            if (st.get("navigationId") or 0) > (nav_id or 0):
                return st
            time.sleep(0.25)
        return None

    def s_canopy(self):
        k = "alisio"
        self.sp(k, "scrollTo", {"edge": "top"})
        self.sp(k, "canopy", {"action": "enable", "tools": ["grid", "pageRulers"]})
        self.say("Canopy sobre Alisio: rejilla y reglas de página.", "Canopy on Alisio: grid and page rulers.")
        self.beat(0.6)
        cta = self.find_cta(k, ["Download", "Descargar", "Get", "Start"])
        cta2 = self.find_cta(k, ["See how", "Cómo funciona", "Learn", "More"])
        if not cta:
            raise NautazError("canopy find", {"code": "NO_CTA", "message": "no visible call to action"})
        if cta2 and cta2["ref"] == cta["ref"]:
            cta2 = None
        self.aim(k, cta)
        el = self.sp(k, "canopy", {"action": "inspect", "ref": cta["ref"], "highlight": True}).get("element", {})
        out = {"cta": cta.get("name"), "contrast": (el.get("contrast") or {}).get("ratio")}
        self.beat(0.6)
        if cta2:
            self.aim(k, cta2)
            m = self.sp(k, "canopy", {"action": "measure", "from": {"ref": cta["ref"]}, "to": {"ref": cta2["ref"]}, "draw": True}).get("measure", {})
            out["gapPx"] = (m.get("gap") or {}).get("horizontal")
            self.say(f"Medida entre los dos botones: {out['gapPx']} px.", f"Gap between the two buttons: {out['gapPx']} px.")
            self.beat(0.6)
        col = self.sp(k, "canopy", {"action": "color", "ref": cta["ref"]}).get("color", {})
        out["color"] = (col.get("rendered") or {}).get("hex")
        h1 = self.find(k, selector="h1", limit=1)
        f = self.sp(k, "canopy", dict(action="font", **({"ref": h1[0]["ref"]} if h1 else {"selector": "h1"}))).get("font", {})
        out["h1Font"] = [r.get("familyName") for r in (f.get("rendered") or [])][:2] or str(f.get("declared"))[:40]
        x = self.sp(k, "canopy", {"action": "xray"}).get("summary", {})
        out["xray"] = {"elements": x.get("elements"), "overflowing": len(x.get("overflowing") or []),
                       "outsideDocumentWidth": len(x.get("outsideDocumentWidth") or []), "documentOverflowX": x.get("documentOverflowX")}
        self.sp(k, "canopy", {"action": "disable", "tools": ["xray"]})
        guided = [(h1[0] if h1 else None, "Propuesta de valor" if self.es else "Value proposition"),
                  (cta, "Acción principal" if self.es else "Main action"), (cta2, "Acción secundaria" if self.es else "Secondary action")]
        for i, (node, label) in enumerate(guided, 1):
            if node:
                self.sp(k, "canopy", {"action": "highlight", "ref": node["ref"], "step": i, "label": label})
                self.beat(0.3)
        v = cta["viewport"]
        tx, ty = v["x"] + v["width"] / 2, v["y"] + v["height"] / 2
        self.sp(k, "canopy", {"action": "draw", "shape": "arrow", "from": {"x": tx + 360, "y": ty + 150},
                              "to": {"x": tx + 30, "y": ty + 26}, "anchor": "viewport"})
        self.sp(k, "canopy", {"action": "draw", "shape": "text", "x": tx + 370, "y": ty + 160, "anchor": "viewport",
                              "text": "Empieza aquí" if self.es else "Start here"})
        self.sp(k, "canopy", {"action": "laser", "x": tx, "y": ty, "durationMs": 2500})
        self.say("Inspección, color pintado, fuente real, rayos X y anotaciones guiadas 1-2-3.",
                 "Inspect, painted color, real font, X-ray and guided 1-2-3 annotations.")
        self.show(out, 320)
        self.report["canopy"] = out
        self.beat(0.5)
        with_ov = self.sp(k, "screenshot", {})
        clean = self.sp(k, "screenshot", {"hideOverlays": True})
        self.keep("screenshot-canopy-overlays", with_ov.get("path"))
        self.keep("screenshot-canopy-clean", clean.get("path"))

    def s_focus_record(self):
        k = "alisio"
        g0 = self.sp("anim", "status").get("frameGeneration")
        self.cli("layout", {"action": "maximize", "space": self.spaces[k]})
        self.say("Foco en Alisio (maximizado). Los otros cuatro siguen trabajando ocultos.",
                 "Focus on Alisio (maximized). The other four keep working while hidden.")
        self.beat(0.8)
        self.sp(k, "record", {"action": "start", "fps": 15, "cursor": True, "maxDurationMs": 60000})
        self.sp(k, "canopy", {"action": "draw", "verb": "clear"})
        time.sleep(0.6)
        h1 = self.find(k, selector="h1", limit=1)
        cta = self.find_cta(k, ["Download", "Descargar", "Get", "Start"])
        nav = [m for m in self.find(k, role="link", limit=12) if m.get("inViewport") and m["viewport"]["y"] < 70 and m["viewport"]["width"] > 50]
        for i, node in enumerate([h1[0] if h1 else None, cta, nav[1] if len(nav) > 1 else None], 1):
            if node:
                self.aim(k, node, hover=False)
                self.sp(k, "canopy", {"action": "highlight", "ref": node["ref"], "step": i, "label": (node.get("name") or "")[:28]})
                time.sleep(max(1.2, self.args.pace * 0.5))
        self.smooth_scroll(k, 960)
        time.sleep(0.8)
        self.smooth_scroll(k, -960)
        r = self.sp(k, "record", {"action": "stop"})
        r = r.get("recording", r)
        g1 = self.sp("anim", "status").get("frameGeneration")
        self.cli("layout", {"action": "restore"})
        self.keep("recording-webm", r.get("path"), durationMs=r.get("durationMs"), sha256=r.get("sha256"))
        self.report["record"] = {key: r.get(key) for key in ("path", "durationMs", "encoded", "droppedQueue", "bytes", "sha256", "stopReason")}
        self.report["hiddenFrameGeneration"] = [g0, g1]
        self.say("WebM del espacio listo; de vuelta al mosaico.", "Space WebM ready; back to the mosaic.")
        self.show({"durationMs": r.get("durationMs"), "encoded": r.get("encoded"), "sha256": (r.get("sha256") or "")[:16],
                   "labFramesWhileHidden": [g0, g1]})

    def s_inspector(self):
        out = {}
        if not self.window:
            self.say("Sin ventana propia (--attach): el inspector solo se maneja con ui.view por stdin; se omite.",
                     "No own window (--attach): the inspector is driven by ui.view over stdin only; skipped.")
        tabs = [("errors", "console", {"level": "all"}, "Consola: info, avisos y errores reales del lab.", "Console: real info, warnings and errors from the lab."),
                ("errors", "network", {"failedOnly": True}, "Red: solo peticiones fallidas (404/500).", "Network: failed requests only (404/500)."),
                ("errors", "activity", {}, "Actividad: lo que hizo el agente y la página.", "Activity: what the agent and the page did."),
                ("mdn", "seo", {"refresh": True}, "SEO de MDN.", "MDN SEO."),
                ("mdn", "performance", {"refresh": True}, "Rendimiento de MDN (laboratorio).", "MDN performance (lab)."),
                ("mdn", "details", {}, "Detalles del espacio.", "Space details.")]
        # the same data, read by the agent over the socket
        for key in ("errors", "mdn"):
            res = self.sp(key, "resources", {"limit": 300})
            failed = [r for r in res.get("records", []) if r.get("error") or (r.get("status") or 0) >= 400]
            meta = self.sp(key, "meta", {"sections": ["basic"]})
            out[self.labels[key]] = {
                "consoleErrors": self.sp(key, "console", {"level": "error", "limit": 50}).get("total"),
                "requests": (res.get("summary") or {}).get("total"), "failed": len(failed),
                "activity": [e.get("method") or e.get("kind") for e in self.sp(key, "activity", {"limit": 4}).get("entries", [])],
                "seoIssues": [i.get("code") for i in meta.get("issues", [])][:4], "cwv": self.cwv(key)}
        ui_seen = {}
        for key, tab, extra, es, en in tabs:
            self.say(es, en)
            if self.window:
                self.ui({"select": self.spaces[key], "inspector": dict(open=True, tab=tab, **extra)})
                time.sleep(max(1.2, self.args.pace * 0.9))  # the inspector refreshes the visible tab's copy
                state = (self.ui({}) or {}).get("inspector", {})
                if tab in ("console", "network", "activity"):
                    ui_seen[tab] = state.get(tab)
            else:
                self.beat(0.9)
        if self.window:
            out["inspectorUi"] = ui_seen
            self.ui({"select": None, "inspector": {"open": False}})
        self.report["inspector"] = out
        for label, row in out.items():
            print(f"   {label}:", end="")
            self.show(row, 300)

    def cwv(self, key):
        ms = {m["name"]: m for m in self.sp(key, "metrics", {"scope": "page"}).get("metrics", [])}
        out = {}
        for name, (good, poor) in CWV.items():
            m = ms.get(name) or {}
            if not (m.get("available") and m.get("valid") and m.get("value") is not None):
                out[name] = "n/a"
                continue
            v = m["value"]
            out[name] = f"{round(v, 3) if name == 'cls' else round(v)} " + ("good" if v <= good else "needs-improvement" if v <= poor else "poor")
        return out

    def s_memory_pdf(self):
        mem = self.cli("memory", {})
        per = {s["space"]: s.get("memory", {}) for s in mem.get("spaces", [])}
        rows = {self.labels[k]: (round(per[sid]["bytes"] / 2**20) if per.get(sid, {}).get("available") else "n/a") for k, sid in self.spaces.items()}
        rows["app"] = round((mem.get("app") or {}).get("bytes", 0) / 2**20)
        self.say("RAM por espacio y total de la app (MiB, PSS): la misma cifra de cada cabecera.",
                 "RAM per space and app total (MiB, PSS): the same figure each header shows.")
        self.show(rows, 300)
        self.report["memoryMiB"] = rows
        out = {}
        for media in ("print", "screen"):
            r = self.sp("mdn", "pdf", {} if media == "print" else {"media": "screen"})
            self.keep(f"pdf-{media}", r.get("path"), pages=r.get("pages"), bytes=r.get("bytes"))
            out[media] = {"pages": r.get("pages"), "KiB": round((r.get("bytes") or 0) / 1024)}
        shot = self.sp("mobile", "screenshot", {})
        self.keep("screenshot-mobile", shot.get("path"), size=f"{shot.get('width')}x{shot.get('height')}")
        self.say("MDN a PDF dos veces (CSS de impresión y de pantalla) y captura del móvil.",
                 "MDN to PDF twice (print and screen CSS) and a mobile capture.")
        self.show({"pdf": out, "mobile": f"{shot.get('width')}x{shot.get('height')}"})
        self.report["pdf"] = out

    def s_evidence_visit(self):
        k = "anim"
        self.stop_ambient(k)
        self.sp(k, "evidence", {"action": "start", "captureFrames": True, "maxFrames": 40})
        self.say("El lab de animación sale de visita con evidencia activa: Tracewright y Rust.",
                 "The animation lab goes visiting with evidence on: Tracewright and Rust.")
        try:
            self.visit(k)
        finally:  # always close the evidence session and bring the animation back
            ex = {}
            try:
                self.sp(k, "evidence", {"action": "stop"})
                ex = self.sp(k, "evidence", {"action": "export"})
            finally:
                nframes = len(ex["frames"]) if isinstance(ex.get("frames"), list) else ex.get("frames")
                self.keep("evidence-timeline", ex.get("timeline"), viewer=ex.get("viewer"), frames=nframes)
                self.report["evidence"] = {"timeline": ex.get("timeline"), "viewer": ex.get("viewer"), "frames": nframes}
                self.sp(k, "navigate", {"url": f"{self.base}/anim"})
                self.wait_load(k)
                self.start_ambient(k, self.ambient_lissajous)
        frames = ex.get("frames")
        self.show({"fullPage": self.report.get("rustFullPage"), "evidenceFrames": len(frames) if isinstance(frames, list) else frames,
                   "timeline": ex.get("timeline")}, 400)

    def visit(self, k):
        self.sp(k, "navigate", {"url": "https://tracewright.stanify.app/"})
        self.wait_load(k)
        links = [m for m in self.find(k, role="link", limit=30) if m.get("inViewport") and m["viewport"]["y"] > 60]
        for m in links[:3]:
            self.aim(k, m)
            time.sleep(0.4)
        self.smooth_scroll(k, 800)
        self.beat(0.4)
        self.sp(k, "navigate", {"url": "https://www.rust-lang.org/"})
        self.wait_load(k)
        self.glide(k, 420, 360)
        self.smooth_scroll(k, 1600)
        self.beat(0.3)
        self.sp(k, "scrollTo", {"edge": "top"})
        full = self.sp(k, "screenshot", {"mode": "fullPage"})
        self.keep("screenshot-rust-fullPage", full.get("path"), size=f"{full.get('width')}x{full.get('height')}", tiles=full.get("tileCount"))
        self.report["rustFullPage"] = {"size": f"{full.get('width')}x{full.get('height')}", "tiles": full.get("tileCount")}

    def s_final(self):
        self.cli("layout", {"action": "restore"})
        app = self.cli("memory", {}).get("app", {})
        self.report["finalAppMiB"] = round(app.get("bytes", 0) / 2**20) if app.get("available") else None
        self.say(f"Fin del paseo. RAM total de la app: {self.report['finalAppMiB']} MiB; la ventana queda abierta.",
                 f"End of the tour. Total app RAM: {self.report['finalAppMiB']} MiB; the window stays open.")
        self.beat(1.5)


def socket_alive(t):
    try:
        return t.cli("capabilities", timeout=15)
    except Exception:
        return None


def launch_window(t, log_dir):
    """Fresh window with a stdin pipe for ui.* hooks; stdout/stderr go to files so it outlives us."""
    if socket_alive(t):
        print("   a Nautaz window already serves this socket: asking it to shut down", flush=True)
        try:
            t.cli("shutdown")
        except Exception:
            pass
        for _ in range(60):
            time.sleep(0.5)
            if not socket_alive(t):
                break
    os.makedirs(log_dir, exist_ok=True)
    t.ui_out = os.path.join(log_dir, "window.stdout.jsonl")
    cmd = [t.args.bin] + (["--socket", t.args.socket] if t.args.socket else [])
    t.window = subprocess.Popen(cmd, stdin=subprocess.PIPE, stdout=open(t.ui_out, "w"),
                                stderr=open(os.path.join(log_dir, "window.stderr.log"), "w"), text=True, start_new_session=True)
    for _ in range(80):
        time.sleep(0.5)
        c = socket_alive(t)
        if c and (c.get("window") or {}).get("present"):
            return c
        if t.window.poll() is not None:
            break
    sys.exit("Nautaz window did not start (see window.stderr.log)")


def window_geometry():
    out = subprocess.run(["xwininfo", "-name", "Nautaz Browser"], capture_output=True, text=True).stdout
    g = {}
    for line in out.splitlines():
        line = line.strip()
        for label, key in (("Absolute upper-left X:", "x"), ("Absolute upper-left Y:", "y"), ("Width:", "w"), ("Height:", "h")):
            if line.startswith(label):
                g[key] = int(line.split(":")[1])
        if line.startswith("xwininfo: Window id:"):
            g["id"] = line.split(":")[2].split()[0]
    return g


def start_screen_recording(path):
    """ffmpeg x11grab of the Nautaz window by id: its own contents (no WM decorations), never
    other windows that overlap it on screen."""
    if not shutil.which("ffmpeg") or not shutil.which("xwininfo"):
        print("   ! ffmpeg/xwininfo not found: no screen recording", flush=True)
        return None
    g, prev = {}, None
    for _ in range(40):  # wait until the window manager has placed it (two equal reads)
        g = window_geometry()
        if g.get("w", 0) > 200 and g == prev:
            break
        prev = g
        time.sleep(0.5)
    if g.get("w", 0) <= 200:
        print("   ! Nautaz window not found: no screen recording", flush=True)
        return None
    w, h = g["w"] - g["w"] % 2, g["h"] - g["h"] % 2
    os.makedirs(os.path.dirname(os.path.abspath(path)), exist_ok=True)
    print(f"   screen recording {w}x{h}+{g['x']}+{g['y']} -> {path}", flush=True)
    return subprocess.Popen(["ffmpeg", "-v", "error", "-y", "-f", "x11grab", "-draw_mouse", "0", "-window_id", str(int(g["id"], 16)), "-framerate", "30",
                             "-video_size", f"{w}x{h}", "-i", os.environ.get("DISPLAY", ":0"), "-c:v", "libx264", "-preset", "veryfast",
                             "-crf", "23", "-pix_fmt", "yuv420p", "-movflags", "+faststart", path], stdin=subprocess.PIPE)


def main():
    ap = argparse.ArgumentParser(description="Visual guided tour of the Nautaz window")
    ap.add_argument("--bin", default=os.environ.get("NAUTAZ_BIN", "nautaz"))
    ap.add_argument("--socket", default=None, help="daemon socket (default: the standard per-user socket)")
    ap.add_argument("--pace", type=float, default=3.0, help="seconds per beat (0 = as fast as possible)")
    ap.add_argument("--lang", choices=("es", "en"), default="es")
    ap.add_argument("--keep", action="store_true", help="keep the spaces open at the end")
    ap.add_argument("--shutdown", action="store_true", help="close the window at the end")
    ap.add_argument("--attach", action="store_true", help="use an already open window (no ui.* inspector hooks)")
    ap.add_argument("--screen-record", metavar="PATH", help="record the whole Nautaz window to an MP4 (ffmpeg x11grab)")
    args = ap.parse_args()
    t = Tour(args)
    log_dir = os.path.join(os.environ.get("NAUTAZ_ARTIFACTS") or os.path.expanduser("~/.local/share/nautaz/artifacts"), "tour")
    if args.attach:
        if not socket_alive(t):
            sys.exit("No Nautaz window answers on the socket. Open it with `nautaz` or drop --attach.")
    else:
        launch_window(t, log_dir)
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Fixture)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    t.base = f"http://127.0.0.1:{server.server_address[1]}"
    rec = start_screen_recording(args.screen_record) if args.screen_record else None
    if rec:
        time.sleep(1.5)
    started = time.time()
    scenes = [
        ("Capacidades", "Capabilities", t.s_capabilities),
        ("Cinco espacios en paralelo", "Five spaces in parallel", t.s_spaces),
        ("MDN: el agente busca «canvas»", "MDN: the agent searches «canvas»", t.s_mdn_search),
        ("Canopy: medir y anotar Alisio", "Canopy: measure and annotate Alisio", t.s_canopy),
        ("Foco y grabación guiada", "Focus and guided recording", t.s_focus_record),
        ("Inspector compartido", "Shared inspector", t.s_inspector),
        ("Memoria, PDF y captura móvil", "Memory, PDF and mobile capture", t.s_memory_pdf),
        ("Visita con evidencia: Tracewright y Rust", "Visit with evidence: Tracewright and Rust", t.s_evidence_visit),
        ("Cierre", "Wrap-up", t.s_final),
    ]
    try:
        for i, (es, en, fn) in enumerate(scenes, 1):
            if i > 2 and not t.spaces:
                t.results.append({"scene": i, "ok": False, "error": "skipped (no spaces)"})
                continue
            t.run_scene(i, len(scenes), es, en, fn)
    finally:
        for key in list(t.ambient):
            t.stop_ambient(key)
        if rec:
            time.sleep(1.0)
            rec.stdin.write(b"q")
            rec.stdin.flush()
            rec.wait(timeout=30)
            t.keep("screen-recording-mp4", args.screen_record)
        if not args.keep and not args.shutdown:
            for sid in t.spaces.values():
                try:
                    t.cli("space.close", {"space": sid})
                except Exception:
                    pass
        if args.shutdown:
            try:
                t.cli("shutdown")
            except Exception:
                pass
        server.shutdown()
    if args.keep and not args.shutdown:
        print("   (el lab local se apaga con el script; sus espacios quedan con la última página pintada)" if t.es else
              "   (the local lab server stops with the script; its spaces keep the last painted page)")
    t.report.update(scenes=t.results, artifacts=t.artifacts, elapsedS=round(time.time() - started, 1), ambientErrors=t.ambient_errors,
                    ambientCursors=t.ambient_report())
    if t.artifacts_dir:
        os.makedirs(os.path.join(t.artifacts_dir, "tour"), mode=0o700, exist_ok=True)
        rpath = os.path.join(t.artifacts_dir, "tour", time.strftime("paseo-%Y%m%d-%H%M%S.json"))
        with open(rpath, "w", encoding="utf-8") as fh:
            json.dump(t.report, fh, ensure_ascii=False, indent=2)
        t.artifacts.append({"kind": "report", "path": rpath})
    ok = sum(r["ok"] for r in t.results)
    print(f"\n{'Resumen' if t.es else 'Summary'}: {ok}/{len(t.results)} ok, {t.report['elapsedS']} s, ambient errors {t.ambient_errors}")
    print(("Cursores concurrentes: " if t.es else "Concurrent cursors: ") + json.dumps(t.report["ambientCursors"]))
    for r in t.results:
        print(f"  {r['scene']:>2} {'ok' if r['ok'] else 'FAIL ' + r.get('error', '')}")
    print("Artefactos:" if t.es else "Artifacts:")
    for a in t.artifacts:
        print(f"  {a['kind']:<28} {a['path']}")
    sys.exit(0 if ok == len(t.results) else 1)


if __name__ == "__main__":
    main()
