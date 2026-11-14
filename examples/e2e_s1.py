#!/usr/bin/env python3
"""S1 acceptance E2E: session isolation, physical mouse untouched, popup/download/permission/file-dialog
blocking, cursor state, load error, out-of-viewport click, space limit.

The page under test reports what it observes to a local fixture server (fetch /report), so assertions
do not depend on screenshots.

Usage: python3 examples/e2e_s1.py /absolute/path/nautaz [--desktop]
Needs LD_LIBRARY_PATH to contain libcef.so's directory and a display (X11 mouse check uses libX11).
Pass --desktop to run with the native window (also checks the cursor overlay is drawn: manual look).
"""
import ctypes, http.server, json, os, pathlib, queue, subprocess, sys, threading, time, urllib.parse

reports, hits = {}, {}
LOCK = threading.Lock()

PAGES = {
    "/set": """<script>localStorage.k='A';document.cookie='k=A;path=/';
fetch('/report?tag=set&v=ok')</script>set""",
    "/get": """<script>fetch('/report?tag=get:'+location.hash.slice(1)+'&v='+encodeURIComponent(
 JSON.stringify({cookie:document.cookie,ls:localStorage.k||null})))</script>get""",
    "/ui": """<!doctype html><meta charset=utf-8><style>body{margin:0}button{position:absolute;left:20px;width:200px;height:40px}</style>
<input type=file id=f style="display:none">
<button style="top:20px" onclick="var w=window.open('/popup-target');r('popup',w===null?'blocked':'opened')">popup</button>
<button style="top:80px" onclick="location.href='/dl'">download</button>
<button style="top:140px" onclick="perm()">permission</button>
<button style="top:200px" onclick="document.getElementById('f').click()">file</button>
<button style="top:260px" onclick="r('clicked','1')">plain</button>
<script>
function r(t,v){fetch('/report?tag='+t+'&v='+encodeURIComponent(v))}
document.getElementById('f').addEventListener('cancel',()=>r('filedialog','cancelled'));
document.getElementById('f').addEventListener('change',()=>r('filedialog','chosen'));
async function perm(){
 try{await navigator.mediaDevices.getUserMedia({video:true});r('media','granted')}catch(e){r('media',e.name)}
 navigator.geolocation.getCurrentPosition(()=>r('geo','granted'),e=>r('geo','denied:'+e.code));
 r('notif',await Notification.requestPermission());
}
</script>""",
}


class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        u = urllib.parse.urlparse(self.path)
        with LOCK:
            hits[u.path] = hits.get(u.path, 0) + 1
        if u.path == "/report":
            q = urllib.parse.parse_qs(u.query)
            with LOCK:
                reports[q["tag"][0]] = q.get("v", [""])[0]
            self.send_response(204)
            self.end_headers()
            return
        if u.path == "/dl":
            self.send_response(200)
            self.send_header("Content-Type", "application/octet-stream")
            self.send_header("Content-Disposition", 'attachment; filename="nautaz-e2e-download.bin"')
            self.end_headers()
            self.wfile.write(b"x" * 1024)
            return
        body = PAGES.get(u.path, "<title>other</title>other").encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_):
        pass


def pointer():
    x11 = ctypes.CDLL("libX11.so.6")
    x11.XOpenDisplay.restype = ctypes.c_void_p
    d = x11.XOpenDisplay(None)
    root = x11.XDefaultRootWindow(ctypes.c_void_p(d))
    rx, ry, wx, wy, m = (ctypes.c_int(), ctypes.c_int(), ctypes.c_int(), ctypes.c_int(), ctypes.c_uint())
    rw, cw = ctypes.c_ulong(), ctypes.c_ulong()
    x11.XQueryPointer(ctypes.c_void_p(d), ctypes.c_ulong(root), ctypes.byref(rw), ctypes.byref(cw),
                      ctypes.byref(rx), ctypes.byref(ry), ctypes.byref(wx), ctypes.byref(wy), ctypes.byref(m))
    x11.XCloseDisplay(ctypes.c_void_p(d))
    return rx.value, ry.value


def wait_for(fn, timeout=10):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        v = fn()
        if v:
            return v
        time.sleep(0.1)
    return None


srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), H)
threading.Thread(target=srv.serve_forever, daemon=True).start()
BASE = f"http://127.0.0.1:{srv.server_port}"
p = subprocess.Popen([sys.argv[1]] + ([] if "--desktop" in sys.argv else ["--service"]),
                     stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, bufsize=1)
out = queue.Queue()
threading.Thread(target=lambda: [out.put(json.loads(l)) for l in p.stdout], daemon=True).start()
n = 0


def call(method, params=None, ok=True):
    global n
    n += 1
    c = {"id": str(n), "method": method}
    if params is not None:
        c["params"] = params
    p.stdin.write(json.dumps(c) + "\n")
    p.stdin.flush()
    r = out.get(timeout=15)
    assert r["id"] == str(n), r
    if ok:
        assert r["ok"], r
        return r["result"]
    assert not r["ok"], r
    return r["error"]


def loaded(space):
    def f():
        s = call("status", {"space": space})
        assert s["phase"] != "failed", s
        return s["phase"] == "loaded"
    assert wait_for(f), "load timeout"
    time.sleep(0.5)


results = []


def check(name, cond, detail=""):
    results.append((name, bool(cond)))
    print(("PASS " if cond else "FAIL ") + name + (f"  [{detail}]" if detail and not cond else ""))


samples, click_times = [], []
T0 = time.monotonic()
threading.Thread(target=lambda: [(samples.append((time.monotonic() - T0, pointer())), time.sleep(0.05)) for _ in iter(int, 1)],
                 daemon=True).start()
downloads = pathlib.Path.home() / "Descargas"
before = set(os.listdir(downloads)) if downloads.exists() else set()
try:
    # ---- F04 session isolation (same origin, two spaces)
    a = call("space.create", {"viewport": {"width": 800, "height": 600}})["space"]
    b = call("space.create", {"viewport": {"width": 800, "height": 600}})["space"]
    call("navigate", {"space": a, "url": BASE + "/set"})
    loaded(a)
    check("F04 A set cookie+localStorage", wait_for(lambda: reports.get("set") == "ok"))
    call("navigate", {"space": a, "url": BASE + "/get#A"})
    loaded(a)
    call("navigate", {"space": b, "url": BASE + "/get#B"})
    loaded(b)
    wait_for(lambda: "get:A" in reports and "get:B" in reports)
    ra, rb = json.loads(reports.get("get:A", "{}")), json.loads(reports.get("get:B", "{}"))
    check("F04 control: A sees its own cookie/localStorage", ra.get("ls") == "A" and "k=A" in ra.get("cookie", ""), ra)
    check("F04 B (same origin) sees neither", rb.get("ls") is None and rb.get("cookie") == "", rb)

    # ---- F13 policies + physical mouse + cursor, on the UI fixture in space B
    # F36 made `child` the default popup policy; the S1 F13 contract is "popup blocked".
    call("policy", {"space": b, "popups": "block"})
    call("navigate", {"space": b, "url": BASE + "/ui"})
    loaded(b)
    mouse0 = pointer()

    def click(y):
        click_times.append(time.monotonic() - T0)
        call("click", {"space": b, "x": 120, "y": y})
        time.sleep(1.2)

    click(40)  # popup
    wait_for(lambda: "popup" in reports)
    check("F13 popup blocked (window.open -> null)", reports.get("popup") == "blocked", reports.get("popup"))
    time.sleep(1)
    check("F13 popup target never requested", hits.get("/popup-target", 0) == 0, hits.get("/popup-target"))
    click(100)  # download
    time.sleep(2)
    after = set(os.listdir(downloads)) if downloads.exists() else set()
    check("F13 download blocked (no file written)", not any("nautaz-e2e" in f for f in after - before), after - before)
    check("F13 page stayed on /ui after download link", call("status", {"space": b})["phase"] == "loaded")
    click(160)  # permissions
    wait_for(lambda: all(k in reports for k in ("media", "geo", "notif")), 8)
    check("F13 camera denied", reports.get("media") not in (None, "granted"), reports.get("media"))
    check("F13 geolocation denied", str(reports.get("geo", "")).startswith("denied"), reports.get("geo"))
    check("F13 notifications not granted", reports.get("notif") in ("denied", "default"), reports.get("notif"))
    click(220)  # file dialog
    check("F13 file dialog cancelled, nothing chosen",
          wait_for(lambda: reports.get("filedialog") == "cancelled", 5) is True and reports.get("filedialog") != "chosen",
          reports.get("filedialog"))
    click(280)  # plain click proves input still works after all of the above
    check("input still works after policy checks", wait_for(lambda: reports.get("clicked") == "1", 5) is True)

    # ---- Frame freshness protocol
    gen = call("status", {"space": b})["frameGeneration"]
    check("Freshness: status.frameGeneration > 0 on a painted space", gen > 0, gen)
    err = call("screenshot", {"space": b, "min_generation": gen + 10**6}, ok=False)
    check("Freshness: unsatisfiable min_generation -> STALE_FRAME", "STALE_FRAME" in str(err), err)
    ok_shot = call("screenshot", {"space": b, "min_generation": gen})
    check("Freshness: satisfiable min_generation succeeds", ok_shot["frameGeneration"] >= gen, ok_shot)
    check("Freshness: space.list carries frameGeneration",
          all("frameGeneration" in e for e in call("space.list")))

    # ---- F09 cursor state (+ physical mouse unchanged)
    st = call("status", {"space": b})
    check("F09 status.cursor = last click", st["cursor"] == [120, 280], st["cursor"])
    check("F09 other space cursor untouched", call("status", {"space": a})["cursor"] is None)
    # Pointer must not move in any window [click, click+1.2s]. A shared display may be moved by a human:
    # the detail prints the samples inside the windows so a human sweep is distinguishable from a jump.
    moved = []
    for t in click_times:
        win = [pos for ts, pos in samples if t - 0.05 <= ts <= t + 1.2]
        if len(set(win)) > 1:
            moved.append((round(t, 1), sorted(set(win))[:4]))
    check("UC02/ratón físico sin cambios durante cada click", samples and not moved, moved)
    err = call("click", {"space": b, "x": 5000, "y": 5}, ok=False)
    check("UC02 click fuera del viewport rechazado", err, err)
    check("UC02 cursor sin cambios tras click inválido", call("status", {"space": b})["cursor"] == [120, 280])

    # ---- load error keeps app alive; space limit
    call("navigate", {"space": a, "url": "http://127.0.0.1:1/"})
    wait_for(lambda: call("status", {"space": a})["phase"] == "failed", 10)
    st = call("status", {"space": a})
    check("Error de carga: failed + error", st["phase"] == "failed" and st["error"], st)
    time.sleep(3)  # Chromium's own error page triggers another load; the state must stay failed
    st = call("status", {"space": a})
    check("Error de carga: sigue failed tras la página de error", st["phase"] == "failed", st["phase"])
    check("Error de carga: app sigue respondiendo", call("capabilities")["engine"] == "cef")
    made = [a, b]
    while len(made) < 8:
        made.append(call("space.create", {"viewport": {"width": 320, "height": 240}})["space"])
    err = call("space.create", {"viewport": {"width": 320, "height": 240}}, ok=False)
    check("F03 noveno espacio rechazado", err and "Maximum" in str(err), err)
    if "--desktop" in sys.argv:
        # Cursor overlay on B (set by the last valid click) is visible in the tile for visual inspection.
        print("HOLD 8 spaces open for visual inspection (F09 cursor overlay, F11 mosaic)", flush=True)
        time.sleep(int(os.environ.get("NAUTAZ_E2E_HOLD", "8")))
finally:
    try:
        call("shutdown")
        p.wait(timeout=15)
        check("F14 cierre limpio (exit 0)", p.returncode == 0, p.returncode)
    except Exception as e:  # noqa
        check("F14 cierre limpio (exit 0)", False, repr(e))
        p.kill()
    srv.shutdown()
failed = [n for n, ok in results if not ok]
print(f"\n{len(results) - len(failed)}/{len(results)} checks passed")
sys.exit(1 if failed else 0)
