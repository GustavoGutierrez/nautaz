#!/usr/bin/env python3
"""Spec 058 (C4): a click is reported as applied only when the page got it, with real CEF.

Covers the first click of a new process sent before the first painted frame, clicks on pages
that have just replaced another, focus read after
the input, and the pages where a receipt is hard to get: handlers that stop every event,
`document.open()`, frames without scripts, scrollbars, right clicks, links,
an open `<select>`, dialogs on press, a busy page (`INPUT_NOT_RECEIVED`, sent only once).

Usage: env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s2_input_receipt058.py BINARY
"""
import http.server
import json
import os
import pathlib
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time

LOG = """<p id=log style="position:absolute;top:400px"></p><script>
const seen = [];
for (const t of ['pointerdown', 'pointerup', 'click', 'auxclick', 'dblclick'])
  document.addEventListener(t, (e) => { if (e.isTrusted) { seen.push(t); document.title = seen.join(' '); } }, true);
</script>"""
CSS = "<!doctype html><meta charset=utf-8><style>body{margin:0;font:16px sans-serif}button,input,select,a,iframe,div{position:absolute;left:20px;top:20px;width:200px;height:40px}</style>"
PAGES = {
    "/plain": CSS + "<button>Go</button><input aria-label=Name style='top:100px'>" + LOG,
    # First listener of the page: nothing after it, on any node, sees a pointer event.
    "/stop": "<!doctype html><script>for (const t of ['pointerdown','pointerup','mousedown','mouseup','click']) addEventListener(t, (e) => { e.stopImmediatePropagation(); if (t === 'click') document.title = 'stopped'; }, true);</script>" + CSS + "<button>Go</button>",
    # As zone.js does: a listener added through the page's version would be another function.
    "/patched": CSS + "<script>const real = window.addEventListener; let calls = 0; window.addEventListener = function (t, f, o) { calls++; return real.call(this, t, (e) => f(e), o); }; document.addEventListener('click', () => { document.title = 'page calls ' + calls; });</script><button>Go</button>",
    "/open": CSS + "<script>addEventListener('load', () => setTimeout(() => { document.open(); document.write(`%s<button onclick=\"document.title='written'\">Go</button>`); document.close(); }, 50));</script>" % CSS.replace("<!doctype html>", ""),
    "/frame": CSS + "<iframe src='/bare' title=same></iframe><iframe src='http://localhost:PORT/bare' title=cross style='top:100px'></iframe>",
    "/bare": "<!doctype html><style>body{margin:0}</style><input aria-label=Inner style='width:190px;height:30px'>",
    "/scroll": CSS + "<div style='overflow-y:scroll;height:200px'><p style='height:2000px'>long</p></div>",
    "/link": CSS + "<a href='/plain'>next</a>",
    "/select": CSS + "<select aria-label=Pick><option>one<option>two<option>three</select><button style='top:60px;height:100px'>Under</button>" + LOG,
    "/alert": CSS + "<button onmousedown=\"alert('down')\">Go</button>",
    "/busy": CSS + "<button onclick=\"document.title='late ' + (++window.n)\">Go</button><script>window.n = 0; const spin = (ms) => { const end = performance.now() + ms; while (performance.now() < end); }; document.addEventListener('pointermove', () => spin(MS), { once: true, capture: true });</script>",
    "/svg": "<svg xmlns='http://www.w3.org/2000/svg' width='300' height='200'><rect id='r' width='300' height='200' fill='#ddd'/></svg>",
}


class Fixture(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        path, _, query = self.path.partition("?")
        body = PAGES.get(path)
        self.send_response(200 if body else 404)
        self.send_header("Content-Type", "image/svg+xml" if path == "/svg" else "text/html; charset=utf-8")
        self.end_headers()
        self.wfile.write((body or "").replace("PORT", str(self.server.server_port)).replace("MS", query or "0").encode())

    def log_message(self, *_):
        pass


class Nautaz:
    def __init__(self, binary, folder):
        folder.mkdir(mode=0o700)
        env = {k: v for k, v in os.environ.items() if k not in ("DISPLAY", "WAYLAND_DISPLAY")}
        env.update(HOME=str(folder), TMPDIR=str(folder), XDG_CONFIG_HOME=str(folder / "c"), XDG_DATA_HOME=str(folder / "d"),
                   XDG_CACHE_HOME=str(folder / "k"), NAUTAZ_ARTIFACTS=str(folder / "a"),
                   LD_LIBRARY_PATH=str(binary.parent) + ":" + env.get("LD_LIBRARY_PATH", ""))
        self.socket = str(folder / "s")
        self.app = subprocess.Popen([str(binary), "serve", "--headless", "--socket", self.socket], env=env, cwd=folder,
                                    stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=open(folder / "err", "w"))
        while True:
            try:
                self.call("capabilities")
                break
            except OSError:
                assert self.app.poll() is None, (folder / "err").read_text()
                time.sleep(0.02)
        self.space = self.call("space.create", {"viewport": {"width": 800, "height": 600}})["space"]

    def raw(self, method, params=None):
        with socket.socket(socket.AF_UNIX) as s:
            s.connect(self.socket)
            s.sendall((json.dumps({"id": "1", "method": method, **({"params": params} if params is not None else {})}) + "\n").encode())
            data = b""
            while not data.endswith(b"\n"):
                chunk = s.recv(1 << 20)
                assert chunk, "socket closed"
                data += chunk
        return json.loads(data)

    def call(self, method, params=None):
        reply = self.raw(method, params)
        assert reply["ok"], (method, reply)
        return reply["result"]

    def on(self, method, **params):
        return self.call(method, {"space": self.space, **params})

    def load(self, url):
        self.on("navigate", url=url)
        end = time.monotonic() + 20
        while time.monotonic() < end:
            status = self.on("status")
            if status["phase"] == "loaded" and status["url"].split("?")[0] == url.split("?")[0]:
                return
            time.sleep(0.005)
        raise AssertionError(status)

    def title(self, want, timeout=3.0):
        end = time.monotonic() + timeout
        while (title := self.on("status")["title"]) != want and time.monotonic() < end:
            time.sleep(0.02)
        return title

    def stop(self):
        if self.app.poll() is None:
            try:
                self.call("shutdown")
                self.app.wait(20)
            except (OSError, AssertionError, subprocess.TimeoutExpired):
                self.app.kill()
                self.app.wait()


def main():
    binary = pathlib.Path(sys.argv[1]).resolve()
    root = pathlib.Path(tempfile.mkdtemp(prefix="nautaz-e2e-receipt-"))
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Fixture)
    server.daemon_threads = True
    threading.Thread(target=server.serve_forever, daemon=True).start()
    base = f"http://127.0.0.1:{server.server_port}"
    results = []
    running = []

    def check(name, ok, detail=""):
        results.append(bool(ok))
        print(("PASS " if ok else "FAIL ") + name + (f"  [{detail}]" if not ok else ""), flush=True)

    def start(name):
        running.append(Nautaz(binary, root / name))
        return running[-1]

    try:
        lost = []
        for turn in range(5):
            n = start(f"first{turn}")
            n.load(base + "/plain")
            generation = n.on("status")["frameGeneration"]
            clicked = n.on("click", x=120, y=40)
            title = n.title("pointerdown pointerup click")
            if clicked["received"] is not True or title != "pointerdown pointerup click":
                lost.append((generation, clicked, title))
            n.stop()
        check("first click of a new process, sent as soon as the page loads, reaches it (5 of 5)", not lost, lost)

        n = start("main")
        n.load(base + "/plain")
        after = [n.on("click", x=120, y=y)["focus"]["after"] for y in (120, 40) * 20]
        names = [(node or {}).get("name") for node in after]
        check("focus.after is the focus the click left (40 of 40)", names == ["Name", "Go"] * 20, names)
        n.load(base + "/plain")
        double = n.on("click", x=120, y=40, clickCount=2)
        title = n.title("pointerdown pointerup click pointerdown pointerup click dblclick")
        check("double click: both pairs received once", double["received"] is True and title.count("pointerdown") == 2 and title.endswith("dblclick"), title)
        tabbed = []
        for _ in range(20):
            n.on("click", x=120, y=40)
            tabbed.append((n.on("press", key="Tab")["focus"]["after"] or {}).get("name"))
        check("press Tab: focus.after is the next field (20 of 20)", tabbed == ["Name"] * 20, tabbed)

        n.load(base + "/stop")
        r = n.on("click", x=120, y=40)
        check("a page that stops every event at the window cannot hide the receipt", r["received"] is True and n.title("stopped") == "stopped", r)
        n.load(base + "/open")
        time.sleep(0.4)
        r = n.on("click", x=120, y=40)
        check("document.open() removed the listeners: the click still has a receipt", r["received"] is True and n.title("written") == "written", r)
        n.load(base + "/patched")
        first, r = n.on("click", x=100, y=40), n.on("click", x=100, y=40)
        check("a page with its own addEventListener never gets the receipt listener", first["received"] is True and r["received"] is True and n.title("page calls 0") == "page calls 0", n.on("status")["title"])

        n.load(base + "/frame")
        time.sleep(0.3)
        for name, y in (("same-origin", 35), ("cross-origin", 115)):
            started = time.monotonic()
            r = n.raw("click", {"space": n.space, "x": 100, "y": y})
            check(f"click by point on a {name} frame without scripts", r["ok"] and time.monotonic() - started < 1, r)
        shot = n.on("snapshot", crossOriginFrames=True)
        inner = [node["ref"] for node in shot["nodes"] if node.get("name") == "Inner"]
        for ref in inner:
            r = n.on("click", ref=ref)
            check(f"click by ref {'in the top frames' if ref[0] == 'r' else 'in the cross-origin frame'}: focus is read after it", (r["focus"]["after"] or {}).get("name") == "Inner", r)
        check("both frames were reached", len(inner) == 2, inner)

        for path, point, what, params in (
            ("/scroll", (212, 120), "scrollbar", {}),
            ("/plain", (120, 40), "right click", {"button": "right"}),
            ("/plain", (120, 40), "middle click", {"button": "middle"}),
            ("/svg", (50, 50), "SVG document", {}),
        ):
            n.load(base + path)
            r = n.raw("click", {"space": n.space, "x": point[0], "y": point[1], **params})
            check(f"{what}: received", r["ok"] and r["result"]["received"] is True, r)

        n.load(base + "/link")
        r = n.on("click", x=60, y=30)
        end = time.monotonic() + 5
        while not n.on("status")["url"].endswith("/plain") and time.monotonic() < end:
            time.sleep(0.02)
        check("a link that navigates away is received", r["received"] is True and n.on("status")["url"].endswith("/plain"), r)

        # Each click navigates and the next page replaces it: Chromium drops input aimed at a
        # page that has not painted yet (45 of 1000 clicks before the fix, under load).
        lost = []
        for k in range(60):
            url = f"{base}/link?{k}"
            n.on("navigate", url=url)
            n.on("wait", condition={"kind": "load"}, timeoutMs=10000)
            r = n.raw("click", {"space": n.space, "x": 100, "y": 40})
            end = time.monotonic() + 3
            while not n.on("status")["url"].endswith("/plain") and time.monotonic() < end:
                time.sleep(0.005)
            if not (r["ok"] and n.on("status")["url"].endswith("/plain")):
                lost.append((k, r))
        check("60 pages in a row, each clicked as soon as it loads: none is lost", not lost, lost)

        n.load(base + "/select")
        n.on("click", x=100, y=40)
        time.sleep(0.3)
        r = n.raw("click", {"space": n.space, "x": 60, "y": 90})
        check("an open <select> list keeps its input: received is null, never an error", r["ok"] and r["result"]["received"] is None, r)
        n.on("press", key="Escape")

        n.load(base + "/alert")
        started = time.monotonic()
        r = n.on("click", x=120, y=40)
        check("a dialog opened by the press does not hold the click", r["received"] is True and time.monotonic() - started < 1.5 and n.on("status")["dialog"], r)
        n.on("dialog", action="accept")

        n.load(base + "/busy?600")
        r = n.on("click", x=120, y=40)
        check("a page busy for 600 ms: the click waits for it", r["received"] is True and n.title("late 1") == "late 1", r)
        n.load(base + "/busy?3500")
        r = n.raw("click", {"space": n.space, "x": 120, "y": 40})
        error = r.get("error") or {}
        check("a page busy for longer: INPUT_NOT_RECEIVED, and it says it may still arrive",
              not r["ok"] and error["code"] == "INPUT_NOT_RECEIVED" and error.get("effectsMayHaveApplied") is True, r)
        title = n.title("late 1", 6)
        time.sleep(0.5)
        check("that click was sent only once", title == "late 1" and n.on("status")["title"] == "late 1", n.on("status")["title"])
    finally:
        for n in running:
            n.stop()
        server.shutdown()
        shutil.rmtree(root, ignore_errors=True)
    print(f"{sum(results)}/{len(results)}")
    sys.exit(0 if results and all(results) else 1)


if __name__ == "__main__":
    main()
