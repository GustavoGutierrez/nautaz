#!/usr/bin/env python3
"""Nautaz demo: three spaces in parallel (Wikipedia, OpenStreetMap, GitHub Trending).

Drives the Nautaz desktop window over its stdin protocol, moves the agent cursor visibly,
records two spaces to WebM with `record`, maximizes spaces like a camera director, scrolls the
mosaic to reveal the third tile and records the window with ffmpeg (x11grab).

Requirements: Linux X11, Nautaz built with `desktop,recording` (the .deb), ffmpeg, xwininfo,
libX11/libXtst. See docs/demos/demo-tres-espacios.md.

Env: NAUTAZ_BIN (default: nautaz), NAUTAZ_DEMO_OUT (default: ./demo-output),
     NAUTAZ_DEMO_VIDEO (default: <out>/nautaz-demo-<timestamp>.mp4).
Note: scrolling the mosaic moves the real mouse pointer for a few seconds.
"""
import json, math, os, subprocess, threading, time, queue, ctypes

_x11 = ctypes.cdll.LoadLibrary("libX11.so.6"); _xtst = ctypes.cdll.LoadLibrary("libXtst.so")
_x11.XOpenDisplay.restype = ctypes.c_void_p
_x11.XDefaultRootWindow.argtypes = [ctypes.c_void_p]; _x11.XDefaultRootWindow.restype = ctypes.c_ulong
_x11.XWarpPointer.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.c_ulong] + [ctypes.c_int] * 2 + [ctypes.c_uint] * 2 + [ctypes.c_int] * 2
_x11.XFlush.argtypes = [ctypes.c_void_p]
_xtst.XTestFakeButtonEvent.argtypes = [ctypes.c_void_p, ctypes.c_uint, ctypes.c_int, ctypes.c_ulong]
DISPLAY = os.environ.get("DISPLAY", ":0")
_dpy = _x11.XOpenDisplay(DISPLAY.encode())


def mosaic_wheel(x, y, clicks, down=True):
    """Scroll the Nautaz mosaic like a person would: pointer over the grid, mouse wheel."""
    root = _x11.XDefaultRootWindow(_dpy)
    _x11.XWarpPointer(_dpy, 0, root, 0, 0, 0, 0, int(x), int(y)); _x11.XFlush(_dpy)
    for _ in range(clicks):
        b = 5 if down else 4
        _xtst.XTestFakeButtonEvent(_dpy, b, 1, 0); _xtst.XTestFakeButtonEvent(_dpy, b, 0, 0)
        _x11.XFlush(_dpy); time.sleep(0.07)

OUT = os.path.abspath(os.environ.get("NAUTAZ_DEMO_OUT", "demo-output"))
os.makedirs(OUT, mode=0o700, exist_ok=True)
LOG = open(os.path.join(OUT, "demo.log"), "w")
REPORT = {}
W, H = 1280, 800


def log(*a):
    line = " ".join(str(x) for x in a)
    print(line, flush=True); LOG.write(line + "\n"); LOG.flush()


env = dict(os.environ, NAUTAZ_ARTIFACTS=os.path.join(OUT, "artifacts"))
proc = subprocess.Popen([os.environ.get("NAUTAZ_BIN", "nautaz")], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                        stderr=open(os.path.join(OUT, "nautaz.err"), "w"), text=True, bufsize=1, env=env)
pending, lock, counter = {}, threading.Lock(), [0]


def reader():
    for line in proc.stdout:
        try:
            msg = json.loads(line)
        except Exception:
            continue
        q = pending.get(msg.get("id"))
        if q:
            q.put(msg)


threading.Thread(target=reader, daemon=True).start()


def call(method, params=None, timeout=40):
    with lock:
        counter[0] += 1
        rid = f"v{counter[0]}"
        q = queue.Queue(); pending[rid] = q
        cmd = {"id": rid, "method": method}
        if params is not None:
            cmd["params"] = params
        proc.stdin.write(json.dumps(cmd) + "\n"); proc.stdin.flush()
    try:
        msg = q.get(timeout=timeout)
    except queue.Empty:
        msg = {"ok": False, "error": {"code": "CLIENT_TIMEOUT", "message": method}}
    finally:
        pending.pop(rid, None)
    if not msg.get("ok"):
        log(f"   ! {method} -> {msg.get('error')}")
    return msg


clamp = lambda v, hi: max(4, min(int(v), hi - 4))


class Space:
    def __init__(self, name):
        self.name = name
        self.id = call("space.create", {"viewport": {"width": W, "height": H}})["result"]["space"]
        self.x, self.y, self.errors, self.commands = W // 2, H // 2, 0, 0

    def c(self, method, params=None, timeout=40):
        p = dict(params or {}); p["space"] = self.id
        self.commands += 1
        r = call(method, p, timeout)
        if not r.get("ok"):
            self.errors += 1
        return r

    def glide(self, tx, ty, steps=14, delay=0.04):
        tx, ty = clamp(tx, W), clamp(ty, H)
        sx, sy = self.x, self.y
        for i in range(1, steps + 1):
            e = 0.5 - 0.5 * math.cos(math.pi * i / steps)
            self.c("mouseMove", {"x": int(sx + (tx - sx) * e), "y": int(sy + (ty - sy) * e)})
            time.sleep(delay)
        self.x, self.y = tx, ty

    def find(self, limit=20, **flt):
        r = self.c("snapshot", dict(flt, limit=limit))
        nodes = r.get("result", {}).get("nodes", [])
        return [n for n in nodes if n.get("visible", True)] or nodes

    def node_by_ref(self, ref):
        for n in self.find(limit=500):
            if n.get("ref") == ref:
                return n
        return None

    def aim_click(self, node, pause=0.35):
        rect = node["rect"]
        if rect["y"] < 0 or rect["y"] + min(rect["height"], 40) > H or rect["x"] < 0 or rect["x"] > W:
            self.c("scrollTo", {"ref": node["ref"]}); time.sleep(0.5)
            node = self.node_by_ref(node["ref"]) or node
            rect = node["rect"]
        self.glide(rect["x"] + min(rect["width"], 260) / 2, rect["y"] + min(rect["height"], 40) / 2)
        self.c("hover", {"ref": node["ref"]}); time.sleep(pause)
        return self.c("click", {"ref": node["ref"]})

    def typing(self, text, chunk=3):
        for i in range(0, len(text), chunk):
            self.c("type", {"text": text[i:i + chunk]}); time.sleep(0.11)

    def wait(self, cond, ms=20000):
        return self.c("wait", {"condition": cond, "timeoutMs": ms}, timeout=ms / 1000 + 10)

    def smooth_scroll(self, total, step=120, delay=0.06):
        n = max(1, abs(total) // step)
        for _ in range(n):
            self.c("scrollBy", {"dy": step if total > 0 else -step}); time.sleep(delay)


# ---------------- Space 1: Wikipedia (records) ----------------
def wikipedia(s):
    log(f"[{s.name}] Wikipedia")
    s.c("navigate", {"url": "https://es.wikipedia.org/wiki/Wikipedia:Portada"}); s.wait({"kind": "load"}); yield
    r = s.c("record", {"action": "start", "fps": 15, "maxDurationMs": 180000, "cursor": True})
    log(f"[{s.name}] grabando: {r.get('ok')}"); yield
    s.aim_click(s.find(role="searchbox")[0]); yield
    s.typing("Alan Turing"); yield
    s.c("press", {"key": "Enter"}); s.wait({"kind": "url", "url": "Alan_Turing"}); s.wait({"kind": "load"}); yield
    t = s.c("text", {"scope": "#mw-content-text", "format": "markdown", "maxChars": 1500,
                     "exclude": [".reference", ".mw-editsection", "#toc", ".navbox", "table.infobox", "figure"]})
    txt = t.get("result", {}).get("text", "")
    REPORT["wiki_lead"] = next((p for p in txt.split("\n\n") if p.startswith("Alan Mathison")), txt[:400])[:420]
    yield
    for k in range(4):
        s.glide(380 + 120 * (k % 2), 300 + 60 * k, steps=12)
        s.smooth_scroll(360); yield
    links = s.find(role="link", text="Enigma", limit=10)
    tgt = next((n for n in links if (n.get("name") or "").strip() == "Enigma"), links[0] if links else None)
    if tgt:
        s.aim_click(tgt); s.wait({"kind": "load"})
        REPORT["wiki_next"] = s.c("status").get("result", {}).get("title")
        log(f"[{s.name}] -> {REPORT['wiki_next']}")
    yield
    for _ in range(3):
        s.smooth_scroll(360); yield


# ---------------- Space 2: OpenStreetMap (records) ----------------
def osm(s):
    log(f"[{s.name}] OpenStreetMap")
    s.c("navigate", {"url": "https://www.openstreetmap.org/#map=4/20/-60"}); s.wait({"kind": "load"}); yield
    time.sleep(1.5)
    r = s.c("record", {"action": "start", "fps": 15, "maxDurationMs": 180000, "cursor": True})
    log(f"[{s.name}] grabando: {r.get('ok')}"); yield
    q = s.find(role="searchbox") or s.find(role="textbox")
    s.aim_click(q[0]); yield
    s.typing("Bogotá, Colombia"); yield
    s.c("press", {"key": "Enter"})
    s.wait({"kind": "text", "text": "Bogotá"}); time.sleep(1.0); yield
    res = s.find(role="link", text="Bogotá", limit=10)
    res = [n for n in res if n["rect"]["x"] < 450] or res
    if res:
        s.aim_click(res[0]); time.sleep(2.5)
    yield
    REPORT["osm_url"] = s.c("status").get("result", {}).get("url")
    cx, cy = 860, 420
    s.glide(cx, cy); yield
    for _ in range(3):  # zoom in with the wheel
        s.c("wheel", {"x": cx, "y": cy, "deltaY": 240}); time.sleep(0.7); yield
    for dx, dy in ((-220, -60), (180, 140), (60, -120)):  # pan by dragging
        s.c("drag", {"from": {"x": s.x, "y": s.y}, "to": {"x": clamp(s.x + dx, W), "y": clamp(s.y + dy, H)}, "steps": 24})
        s.x, s.y = clamp(s.x + dx, W), clamp(s.y + dy, H); time.sleep(0.9); yield
    s.c("wheel", {"x": s.x, "y": s.y, "deltaY": -480}); time.sleep(1.2); yield
    REPORT["osm_url_after"] = s.c("status").get("result", {}).get("url")
    log(f"[{s.name}] mapa en {REPORT['osm_url_after']}")


# ---------------- Space 3: GitHub Trending ----------------
def github(s):
    log(f"[{s.name}] GitHub Trending")
    s.c("navigate", {"url": "https://github.com/trending?since=daily"}); s.wait({"kind": "load"}); yield
    h = s.c("html", {"selector": "article.Box-row h2 a", "all": True, "strip": ["scripts", "styles", "attributes"], "maxChars": 4000})
    rows = s.c("text", {"scope": "main", "maxChars": 4000}).get("result", {}).get("text", "")
    repos = [l.replace(" ", "") for l in rows.splitlines() if l.count("/") == 1 and len(l) < 80][:5]
    REPORT["gh_top5"] = repos
    log(f"[{s.name}] top trending: {repos}"); yield
    s.smooth_scroll(600); yield
    s.smooth_scroll(-600); yield
    first = [n for n in s.find(role="link", scope="article.Box-row h2", limit=5)]
    for n in first[1:4]:
        s.glide(n["rect"]["x"] + 80, n["rect"]["y"] + 10, steps=12); s.c("hover", {"ref": n["ref"]}); time.sleep(0.4)
    yield
    if first:
        s.aim_click(first[0]); s.wait({"kind": "load"}); time.sleep(1.0)
    yield
    m = s.c("meta", {"sections": ["basic", "og"]}).get("result", {})
    REPORT["gh_repo"] = {"title": m.get("basic", {}).get("title"), "og": {k: v for k, v in (m.get("og") or {}).items() if k in ("og:title", "og:description", "title", "description")}}
    log(f"[{s.name}] repo: {REPORT['gh_repo']['title']}"); yield
    for _ in range(4):
        s.smooth_scroll(420); yield
    rd = s.c("text", {"scope": "article.markdown-body", "maxChars": 600}).get("result", {}).get("text", "")
    REPORT["gh_readme"] = rd[:300]
    yield


def window_geometry():
    out = subprocess.run(["xwininfo", "-name", "Nautaz Browser"], capture_output=True, text=True, env=dict(os.environ, DISPLAY=DISPLAY)).stdout
    g = {}
    for line in out.splitlines():
        line = line.strip()
        for k, key in (("Absolute upper-left X:", "x"), ("Absolute upper-left Y:", "y"), ("Width:", "w"), ("Height:", "h")):
            if line.startswith(k):
                g[key] = int(line.split(":")[1])
    return g


def start_screen_recording(path):
    g = {}
    for _ in range(40):
        g = window_geometry()
        if g.get("w", 0) > 200:
            break
        time.sleep(0.25)
    w, h = g["w"] - g["w"] % 2, g["h"] - g["h"] % 2
    log(f"grabando ventana {w}x{h}+{g['x']}+{g['y']} -> {path}")
    return subprocess.Popen(["ffmpeg", "-v", "error", "-y", "-f", "x11grab", "-framerate", "30",
                             "-video_size", f"{w}x{h}", "-i", f"{DISPLAY}+{g['x']},{g['y']}",
                             "-c:v", "libx264", "-preset", "veryfast", "-crf", "20", "-pix_fmt", "yuv420p", path],
                            stdin=subprocess.PIPE, env=dict(os.environ, DISPLAY=DISPLAY))


# rounds where the "director" maximizes a space (index), None = mosaic
DIRECTOR = {5: "down", 10: "up", 11: 0, 13: 1, 16: None, 17: "down"}


def main():
    call("capabilities")
    spaces = [Space("Espacio 1 · Wikipedia"), Space("Espacio 2 · OpenStreetMap"), Space("Espacio 3 · GitHub")]
    video = os.environ.get("NAUTAZ_DEMO_VIDEO") or os.path.join(OUT, time.strftime("nautaz-demo-%Y%m%d-%H%M%S.mp4"))
    rec = start_screen_recording(video)
    time.sleep(2.5)
    gens = [wikipedia(spaces[0]), osm(spaces[1]), github(spaces[2])]
    active, rnd = [0, 1, 2], 0
    while active:
        if rnd in DIRECTOR:
            tgt = DIRECTOR[rnd]
            if tgt in ("down", "up"):
                g = window_geometry()
                mosaic_wheel(g["x"] + g["w"] // 2, g["y"] + int(g["h"] * 0.6), 12, down=(tgt == "down"))
                log(f"*** scroll del mosaico {tgt} ***")
            elif tgt is None:
                call("layout", {"action": "restore"}); log("*** mosaico ***")
            else:
                g0 = spaces[0].c("status").get("result", {}).get("frameGeneration")
                call("layout", {"action": "maximize", "space": spaces[tgt].id})
                log(f"*** maximizado {spaces[tgt].name} (Wikipedia frameGeneration={g0}) ***")
        for i in list(active):
            try:
                next(gens[i])
            except StopIteration:
                active.remove(i)
            except Exception as e:
                log(f"[{spaces[i].name}] error: {e!r}"); spaces[i].errors += 1; active.remove(i)
        rnd += 1
    call("layout", {"action": "restore"}); log("*** mosaico final ***")
    time.sleep(3)
    g = window_geometry(); mosaic_wheel(g["x"] + g["w"] // 2, g["y"] + int(g["h"] * 0.6), 12, down=True)
    time.sleep(4)
    mosaic_wheel(g["x"] + g["w"] // 2, g["y"] + int(g["h"] * 0.6), 12, down=False)
    vids = []
    for s in spaces[:2]:
        r = s.c("record", {"action": "stop"}).get("result", {}); r = r.get("recording", r)
        vids.append({k: r.get(k) for k in ("path", "durationMs", "encoded", "droppedQueue")})
    REPORT["videos"] = vids
    REPORT["spaces"] = [{"name": s.name, "commands": s.commands, "errors": s.errors} for s in spaces]
    REPORT["screen_video"] = video
    json.dump(REPORT, open(os.path.join(OUT, "report.json"), "w"), ensure_ascii=False, indent=2)
    log("mosaico final 8 s…"); time.sleep(8)
    rec.stdin.write(b"q"); rec.stdin.flush(); rec.wait(timeout=30)
    call("shutdown"); proc.wait(timeout=30)


try:
    main()
finally:
    if proc.poll() is None:
        proc.terminate()
