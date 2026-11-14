#!/usr/bin/env python3
"""S2 control E2E (Slices A-D): keyboard, navigation, target/focus, snapshot, waits,
act-and-observe, actionable refs, select/hover/drag, scroll and full mouse.

The fixture is a one-input form at /form, a navigable pair at /one and /two, a form that
navigates at /form-nav, a redirect at /redirect and a failing port for load errors. The page
reports input/submit/click events to /report, so assertions prove page effects instead of
guessing from pixels. The browser runs as one persistent `--service` process.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  python3 examples/e2e_s2.py $PWD/target/debug/nautaz                 # uses $DISPLAY
  python3 examples/e2e_s2.py $PWD/target/debug/nautaz --xephyr :9     # private X server
  python3 examples/e2e_s2.py $PWD/target/debug/nautaz --display :9    # existing display
  env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s2.py $PWD/target/debug/nautaz --headless  # F43

No third-party Python dependencies. The script writes app/Xephyr PIDs and logs to a private
session directory under /tmp and cleans up every process it started.
"""
import argparse
import http.server
import json
import os
import pathlib
import queue
import shutil
import struct
import subprocess
import sys
import threading
import time
import urllib.parse

FORM = """<!doctype html><meta charset="utf-8"><title>form</title>
<style>
body{margin:0;font:20px sans-serif}
input{position:absolute;left:20px;top:20px;width:300px;height:40px;font:inherit}
button{position:absolute;left:20px;top:90px;width:120px;height:40px;font:inherit}
</style>
<form id="f">
<input id="n" name="n" aria-label="Value" autocomplete="off">
<button id="b" type="submit">Send</button>
</form>
<script>
const input = document.getElementById('n');
function report(tag, value) {
  fetch('/report?tag=' + encodeURIComponent(tag) + '&value=' + encodeURIComponent(value));
}
input.addEventListener('input', () => report('input', input.value));
document.addEventListener('click', event => report('docclick', event.target.tagName));
document.getElementById('f').addEventListener('submit', event => {
  event.preventDefault();
  report('submitted', input.value);
});
</script>"""

PAGE_ONE = """<!doctype html><meta charset="utf-8"><title>One</title>
<style>body{margin:0;font:20px sans-serif}a{position:absolute;left:20px;top:20px;width:200px;height:40px;display:block}</style>
<a id="next" href="/two">Next</a>"""

PAGE_TWO = """<!doctype html><meta charset="utf-8"><title>Two</title>
<style>body{margin:0;font:20px sans-serif}</style><p id="content">Two page</p>"""

PAGE_FORM_NAV = """<!doctype html><meta charset="utf-8"><title>FormNav</title>
<style>
body{margin:0;font:20px sans-serif}
input{position:absolute;left:20px;top:20px;width:300px;height:40px;font:inherit}
button{position:absolute;left:20px;top:90px;width:120px;height:40px;font:inherit}
</style>
<form id="f" action="/submitted" method="get">
<input id="n" name="v" aria-label="Value" autocomplete="off">
<button id="b" type="submit">Send</button>
</form>"""

PAGE_SUBMITTED = """<!doctype html><meta charset="utf-8"><title>Submitted</title>
<p id="content">Submitted</p>
<script>fetch('/report?tag=loaded&value=' + encodeURIComponent(location.search));</script>"""

PAGE_NESTED = """<!doctype html><meta charset="utf-8"><title>Nested</title>
<style>body{margin:0;font:16px sans-serif}label{display:block;margin:4px 0}</style>
<main id="root" aria-label="Root">
<section id="section" aria-label="Section">
<h1 id="heading">Nested title</h1>
<p id="alpha">Alpha paragraph</p>
<label>Query <input id="q" aria-label="Query" value="visible"></label>
<label>Email <input id="email" name="email" type="email" value="a@b.test"></label>
<label>Password <input id="pw" name="password" type="password" value="hunter2"></label>
<label>Token <input id="token" name="token" value="tok-123"></label>
<button id="save">Save</button>
<a id="link" href="/two">Two</a>
</section>
</main>"""

PAGE_DELAYED = """<!doctype html><meta charset="utf-8"><title>Delayed</title>
<div id="late"></div>
<script>setTimeout(() => {
  const span = document.createElement('span');
  span.id = 'late-child';
  span.textContent = 'Late content ready';
  document.getElementById('late').appendChild(span);
}, 300);</script>"""

PAGE_ACT = """<!doctype html><meta charset="utf-8"><title>Act</title>
<style>
body{margin:0;font:20px sans-serif}
input{position:absolute;left:20px;top:20px;width:300px;height:40px;font:inherit}
button{position:absolute;left:20px;top:90px;width:120px;height:40px;font:inherit}
#out{position:absolute;left:20px;top:150px}
</style>
<input id="n" aria-label="Value" autocomplete="off">
<button id="save" onclick="setTimeout(() => { document.getElementById('out').textContent = 'Saved'; }, 200)">Save</button>
<p id="out">Idle</p>
<script>
const input = document.getElementById('n');
input.addEventListener('input', () => fetch('/report?tag=actinput&value=' + encodeURIComponent(input.value)));
document.addEventListener('click', event => fetch('/report?tag=actclick&value=' + encodeURIComponent(event.target.tagName)));
</script>"""

PAGE_CONTROLS = """<!doctype html><meta charset="utf-8"><title>Controls</title>
<style>
body{margin:0;font:16px sans-serif;height:2200px}
#hover{position:absolute;left:20px;top:200px;width:200px;height:60px;background:#ddd}
#hover.on{background:#0a0}
#drag{position:absolute;left:20px;top:300px;width:80px;height:60px;background:#c66}
#drop{position:absolute;left:300px;top:300px;width:120px;height:80px;background:#6c6}
#right{position:absolute;left:20px;top:420px;width:120px;height:40px}
#dbl{position:absolute;left:20px;top:480px;width:120px;height:40px}
#mod{position:absolute;left:20px;top:540px;width:120px;height:40px}
#sel{position:absolute;left:20px;top:600px;width:200px;height:40px}
#bottom{position:absolute;left:20px;top:2000px}
</style>
<select id="sel" aria-label="Choice">
<option value="a">Alpha</option><option value="b">Beta</option><option value="c">Gamma</option>
</select>
<div id="hover" aria-label="Hover box">Hover</div>
<div id="drag" aria-label="Drag source">Drag</div>
<div id="drop" aria-label="Drop target">Drop</div>
<button id="right">Right</button>
<button id="dbl">Double</button>
<button id="mod">Mod</button>
<div id="bottom">Bottom</div>
<script>
function report(tag, value) {
  fetch('/report?tag=' + encodeURIComponent(tag) + '&value=' + encodeURIComponent(value));
}
const hover = document.getElementById('hover');
hover.addEventListener('mouseenter', () => { hover.classList.add('on'); report('hover', 'enter'); });
hover.addEventListener('mouseleave', () => { hover.classList.remove('on'); report('hover', 'leave'); });
hover.addEventListener('mousemove', () => report('hovermove', '1'));
const select = document.getElementById('sel');
select.addEventListener('change', () => report('select', select.value));
const drag = document.getElementById('drag');
const drop = document.getElementById('drop');
let dragging = false;
drag.addEventListener('mousedown', () => { dragging = true; report('drag', 'down'); });
document.addEventListener('mousemove', event => {
  if (dragging) report('dragmove', event.clientX + ',' + event.clientY);
});
document.addEventListener('mouseup', event => {
  if (dragging) {
    dragging = false;
    report('drag', 'up:' + (event.target.id || event.target.tagName));
  }
});
document.getElementById('right').addEventListener('contextmenu', event => {
  event.preventDefault(); report('right', 'context');
});
document.getElementById('dbl').addEventListener('click', event => report('dblclick', '1:' + event.detail));
document.getElementById('dbl').addEventListener('dblclick', () => report('dbl', '2'));
document.getElementById('mod').addEventListener('click', event =>
  report('mod', (event.ctrlKey ? 'ctrl' : '') + (event.shiftKey ? 'shift' : '') + (event.altKey ? 'alt' : '') + (event.metaKey ? 'meta' : '')));
document.addEventListener('wheel', event => report('wheel', Math.round(event.deltaX) + ',' + Math.round(event.deltaY)), { passive: true });
document.addEventListener('scroll', () => report('scroll', Math.round(window.scrollY) + ',' + Math.round(window.scrollX)));
document.addEventListener('auxclick', event => report('aux', String(event.button)));
document.addEventListener('click', event => report('pageclick', event.target.id || event.target.tagName));
</script>"""

PAGE_FRAME_INNER = """<!doctype html><meta charset="utf-8"><title>Inner</title>
<style>
body{margin:0;font:16px sans-serif}
button{position:absolute;left:20px;top:20px;width:150px;height:40px;font:inherit}
input{position:absolute;left:20px;top:80px;width:240px;height:40px;font:inherit}
#inner-out{position:absolute;left:20px;top:140px}
</style>
<button id="inner-save">Inner save</button>
<input id="inner-input" aria-label="Inner value" autocomplete="off">
<p id="inner-out">Idle</p>
<script>
document.getElementById('inner-save').addEventListener('click', () => {
  fetch('/report?tag=frameclick&value=1');
  setTimeout(() => { document.getElementById('inner-out').textContent = 'Inner saved'; }, 150);
});
document.getElementById('inner-input').addEventListener('input', event =>
  fetch('/report?tag=frameinput&value=' + encodeURIComponent(event.target.value)));
</script>"""

PAGE_FRAMES = """<!doctype html><meta charset="utf-8"><title>Frames</title>
<style>
body{margin:0;font:16px sans-serif}
iframe{position:absolute;width:420px;height:260px;border:0}
#same{left:40px;top:60px}
#cross{left:500px;top:60px}
#shost{position:absolute;left:40px;top:360px;width:240px;height:80px}
</style>
<iframe id="same" src="/frame-inner"></iframe>
<iframe id="cross" src="__CROSS__"></iframe>
<div id="shost"></div>
<script>
const host = document.getElementById('shost');
const root = host.attachShadow({mode:'open'});
root.innerHTML = '<button id="shadow-btn">Shadow</button><p id="shadow-out">Idle</p>';
root.getElementById('shadow-btn').addEventListener('click', () => {
  root.getElementById('shadow-out').textContent = 'Shadow clicked';
  fetch('/report?tag=shadowclick&value=1');
});
</script>"""

PAGES = {
    "/frame-inner": PAGE_FRAME_INNER,
    "/form": FORM,
    "/one": PAGE_ONE,
    "/two": PAGE_TWO,
    "/form-nav": PAGE_FORM_NAV,
    "/submitted": PAGE_SUBMITTED,
    "/nested": PAGE_NESTED,
    "/delayed": PAGE_DELAYED,
    "/act": PAGE_ACT,
    "/controls": PAGE_CONTROLS,
}

events = []
lock = threading.Lock()
CROSS_BASE = ""


class Fixture(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        url = urllib.parse.urlparse(self.path)
        if url.path == "/report":
            query = urllib.parse.parse_qs(url.query)
            with lock:
                events.append((query.get("tag", [""])[0], query.get("value", [""])[0]))
            self.send_response(204)
            self.end_headers()
            return
        if url.path == "/frames":
            body = PAGE_FRAMES.replace("__CROSS__", CROSS_BASE + "/frame-inner")
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.end_headers()
            self.wfile.write(body.encode())
            return
        if url.path == "/redirect":
            self.send_response(302)
            self.send_header("Location", "/two")
            self.end_headers()
            return
        body = PAGES.get(url.path, "<title>not found</title>404")
        self.send_response(200 if url.path in PAGES else 404)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.end_headers()
        self.wfile.write(body.encode())

    def log_message(self, *_):
        pass


def wait_until(fn, timeout=10.0, interval=0.05):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        value = fn()
        if value:
            return value
        time.sleep(interval)
    return None


def events_with(tag):
    with lock:
        return [value for event_tag, value in events if event_tag == tag]


def wait_event(tag, expected, timeout=10.0, after=0):
    """Wait for a tag/value event at index >= after; returns the matching event list."""
    def find():
        values = events_with(tag)
        for index, value in enumerate(values):
            if index >= after and value == expected:
                return values
        return None
    return wait_until(find, timeout)


def find_node(snapshot, **fields):
    for node in snapshot.get("nodes", []):
        if all(node.get(key) == value for key, value in fields.items()):
            return node
    return None


def start_xephyr(display, session):
    number = display.lstrip(":").split(".")[0]
    socket = pathlib.Path("/tmp/.X11-unix") / ("X" + number)
    lock_file = pathlib.Path(f"/tmp/.X{number}-lock")
    probe = (
        subprocess.run(
            ["xdpyinfo", "-display", display],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        if shutil.which("xdpyinfo")
        else None
    )
    if probe is not None and probe.returncode == 0:
        raise SystemExit(f"{display} is already in use; pick another display or use --display")
    if lock_file.exists() or socket.exists():
        raise SystemExit(f"stale X lock/socket for {display}: {lock_file} {socket}")
    log = open(session / "xephyr.log", "wb")
    process = subprocess.Popen(
        ["Xephyr", display, "-screen", "1400x900", "-ac", "-noreset"],
        stdout=log,
        stderr=log,
    )
    (session / "xephyr.pid").write_text(f"{process.pid}\n")
    log.close()
    if not wait_until(lambda: socket.exists(), 10):
        process.terminate()
        raise SystemExit(f"Xephyr did not create {socket}; see {session / 'xephyr.log'}")
    return process


def terminate(process, name, timeout=5):
    if process is None or process.poll() is not None:
        return
    process.terminate()
    try:
        process.wait(timeout=timeout)
    except subprocess.TimeoutExpired:
        print(f"{name} did not stop after {timeout}s; killing PID {process.pid}", file=sys.stderr)
        process.kill()
        process.wait()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary", help="absolute path to the built nautaz executable")
    parser.add_argument("--xephyr", metavar="DISPLAY", help="start a visible private Xephyr (prefer --display for non-interruptive runs)")
    parser.add_argument("--display", help="existing X display to use")
    parser.add_argument("--headless", action="store_true", help="F43: no DISPLAY/WAYLAND_DISPLAY, native headless Ozone")
    args = parser.parse_args()

    binary = pathlib.Path(args.binary).resolve()
    if not binary.is_file():
        raise SystemExit(f"binary not found: {binary}")
    session = pathlib.Path(f"/tmp/nautaz-e2e-s2-{os.getpid()}")
    session.mkdir(mode=0o700)
    (session / "home").mkdir()
    (session / "artifacts").mkdir()
    print(f"session: {session}")

    xephyr = None
    app = None
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Fixture)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    base = f"http://127.0.0.1:{server.server_port}"
    # A second port is a distinct origin: its iframe must never be traversed.
    global CROSS_BASE
    server_cross = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Fixture)
    threading.Thread(target=server_cross.serve_forever, daemon=True).start()
    CROSS_BASE = f"http://127.0.0.1:{server_cross.server_port}"
    results = []

    def check(name, condition, detail=""):
        results.append((name, bool(condition)))
        print(("PASS " if condition else "FAIL ") + name + (f"  [{detail}]" if detail and not condition else ""))

    try:
        display = args.display or os.environ.get("DISPLAY")
        if args.xephyr:
            xephyr = start_xephyr(args.xephyr, session)
            display = args.xephyr
        if not display and not args.headless:
            raise SystemExit("no display: set DISPLAY, --display, --xephyr or --headless")

        env = os.environ.copy()
        if args.headless:
            env.pop("DISPLAY", None)
            env.pop("WAYLAND_DISPLAY", None)
        else:
            env["DISPLAY"] = display
        library = str(binary.parent)
        env["LD_LIBRARY_PATH"] = library + (":" + env["LD_LIBRARY_PATH"] if env.get("LD_LIBRARY_PATH") else "")
        env["HOME"] = str(session / "home")
        env["XDG_CONFIG_HOME"] = str(session / "home" / ".config")
        env["XDG_CACHE_HOME"] = str(session / "home" / ".cache")
        env["NAUTAZ_ARTIFACTS"] = str(session / "artifacts")

        app_log = open(session / "app.log", "wb")
        app = subprocess.Popen(
            [str(binary), "--service"] + (["--headless"] if args.headless else []),
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=app_log,
            text=True,
            bufsize=1,
            env=env,
        )
        (session / "app.pid").write_text(f"{app.pid}\n")
        app_log.close()

        responses = queue.Queue()

        def read_stdout():
            for line in app.stdout:
                try:
                    responses.put(json.loads(line))
                except ValueError:
                    print("Non-JSON stdout:", line, file=sys.stderr)

        threading.Thread(target=read_stdout, daemon=True).start()
        counter = 0

        def call(method, params=None, ok=True):
            nonlocal counter
            counter += 1
            request = {"id": str(counter), "method": method}
            if params is not None:
                request["params"] = params
            app.stdin.write(json.dumps(request) + "\n")
            app.stdin.flush()
            reply = responses.get(timeout=20)
            assert reply["id"] == str(counter), reply
            if ok:
                assert reply["ok"], reply
                return reply["result"]
            assert not reply["ok"], reply
            return reply["error"]

        def loaded(space):
            def is_loaded():
                status = call("status", {"space": space})
                assert status["phase"] != "failed", status
                return status["phase"] == "loaded"
            assert wait_until(is_loaded), "load timeout"
            time.sleep(0.3)

        def wait_status(space, predicate, timeout=15):
            end = time.monotonic() + timeout
            last = None
            while time.monotonic() < end:
                last = call("status", {"space": space})
                assert last["phase"] != "failed", last
                if predicate(last):
                    return last
                time.sleep(0.05)
            raise AssertionError(f"status timeout; last={last}")

        capabilities = call("capabilities")
        check("engine is cef", capabilities.get("engine") == "cef", capabilities)
        if capabilities.get("engine") != "cef":
            raise SystemExit("wrong binary: rebuild with --features cef-engine (or desktop)")
        for method in ("press", "fill", "clear"):
            check(f"capabilities.commands includes {method}", method in capabilities.get("commands", []), capabilities)
        check("capabilities.commands includes back/forward/reload",
              all(method in capabilities.get("commands", []) for method in ("back", "forward", "reload")), capabilities)

        space = call("space.create", {"viewport": {"width": 800, "height": 600}})["space"]
        call("navigate", {"space": space, "url": base + "/form"})
        loaded(space)

        call("click", {"space": space, "x": 100, "y": 40})
        call("type", {"space": space, "text": "hola"})
        check("type inserts hola", wait_event("input", "hola"), events_with("input"))
        call("type", {"space": space, "text": " español"})
        check("type keeps accented text", wait_event("input", "hola español"), events_with("input"))

        call("fill", {"space": space, "text": "mundo"})
        check("fill replaces hola with mundo", wait_event("input", "mundo"), events_with("input"))

        call("press", {"space": space, "key": "Enter"})
        check("press Enter submits filled value", wait_event("submitted", "mundo"), events_with("submitted"))
        time.sleep(0.5)
        check("press Enter submits exactly once", len(events_with("submitted")) == 1, events_with("submitted"))
        submitted_before = len(events_with("submitted"))

        call("clear", {"space": space})
        call("press", {"space": space, "key": "Enter"})
        check("clear + Enter submits empty value",
              wait_event("submitted", "", after=submitted_before), events_with("submitted"))
        time.sleep(0.5)
        check("clear + Enter submits exactly once",
              len(events_with("submitted")) == submitted_before + 1, events_with("submitted"))

        call("press", {"space": space, "key": "A"})
        call("press", {"space": space, "key": "1"})
        check("press printable A + 1 inserts A1", wait_event("input", "A1"), events_with("input"))
        call("clear", {"space": space})
        time.sleep(0.3)
        submitted_before = len(events_with("submitted"))
        input_before = len(events_with("input"))

        control_error = call("type", {"space": space, "text": "a\rb"}, ok=False)
        check("type \\r -> USE_PRESS", control_error.get("code") == "USE_PRESS", control_error)
        time.sleep(0.5)
        check("type \\r inserted nothing", len(events_with("input")) == input_before, events_with("input"))

        call("press", {"space": space, "key": "Enter"})
        check("page unchanged after rejected type",
              wait_event("submitted", "", after=submitted_before), events_with("submitted"))

        fill_error = call("fill", {"space": space, "text": "a\tb"}, ok=False)
        check("fill \\t -> USE_PRESS", fill_error.get("code") == "USE_PRESS", fill_error)

        replies = [
            call("press", {"space": space, "key": "Ctrl+A"}),
            call("press", {"space": space, "key": "Ctrl+Shift+A"}),
            call("press", {"space": space, "key": "Shift+Tab"}),
        ]
        check("named chords accepted", all(reply.get("accepted") is True for reply in replies), replies)

        for invalid in ("Banana", "F13", "Ctrl+", "Hyper+A"):
            error = call("press", {"space": space, "key": invalid}, ok=False)
            check(f"press {invalid!r} -> INVALID_KEY", error.get("code") == "INVALID_KEY", error)

        # ---- F50 navigation state
        status = call("status", {"space": space})
        base_id = status["navigationId"]
        call("navigate", {"space": space, "url": base + "/one"})
        status = wait_status(space, lambda s: s["phase"] == "loaded" and s["url"] == base + "/one")
        check("F50 navigate allocates one id", status["navigationId"] == base_id + 1, status)
        check("F50 requestedUrl is the command URL", status["requestedUrl"] == base + "/one", status)
        check("F50 final url and title", status["url"] == base + "/one" and status["title"] == "One", status)
        events = [e for e in status["navigationEvents"] if e["navigationId"] == status["navigationId"]]
        types = [e["type"] for e in events]
        check("F50 start/commit/finish events", types[:1] == ["start"] and "commit" in types and types[-1] == "finish", status["navigationEvents"])
        listed = [e for e in call("space.list") if e["id"] == space][0]
        check("F50 space.list carries navigation state",
              listed["navigationId"] == status["navigationId"] and listed["title"] == "One" and "requestedUrl" in listed, listed)

        one_id = status["navigationId"]
        call("click", {"space": space, "x": 100, "y": 40})
        status = wait_status(space, lambda s: s["phase"] == "loaded" and s["url"] == base + "/two")
        check("F50 click navigation allocates one id", status["navigationId"] == one_id + 1, status)
        check("F50 click updates final url/title", status["url"] == base + "/two" and status["title"] == "Two", status)
        check("F50 click does not rewrite requestedUrl", status["requestedUrl"] == base + "/one", status)
        check("F50 canGoBack after link", status["canGoBack"] is True, status)

        two_id = status["navigationId"]
        call("back", {"space": space})
        status = wait_status(space, lambda s: s["phase"] == "loaded" and s["url"] == base + "/one")
        check("F50 back allocates one id", status["navigationId"] == two_id + 1, status)
        check("F50 back url/title", status["url"] == base + "/one" and status["title"] == "One", status)
        check("F50 canGoForward after back", status["canGoForward"] is True, status)

        back_id = status["navigationId"]
        call("forward", {"space": space})
        status = wait_status(space, lambda s: s["phase"] == "loaded" and s["url"] == base + "/two")
        check("F50 forward allocates one id", status["navigationId"] == back_id + 1, status)
        check("F50 forward url/title", status["url"] == base + "/two" and status["title"] == "Two", status)

        forward_id = status["navigationId"]
        call("reload", {"space": space})
        status = wait_status(space, lambda s: s["phase"] == "loaded" and s["navigationId"] == forward_id + 1)
        check("F50 reload allocates one id", status["navigationId"] == forward_id + 1, status)
        check("F50 reload keeps url/title", status["url"] == base + "/two" and status["title"] == "Two", status)

        reload_id = status["navigationId"]
        call("navigate", {"space": space, "url": base + "/redirect"})
        status = wait_status(space, lambda s: s["phase"] == "loaded" and s["url"] == base + "/two")
        check("F50 redirect keeps one navigation id", status["navigationId"] == reload_id + 1, status)
        check("F50 redirect final url/title", status["url"] == base + "/two" and status["title"] == "Two", status)
        check("F50 redirect captured", any(u == base + "/two" for u in status["redirects"]), status["redirects"])

        call("navigate", {"space": space, "url": base + "/form-nav"})
        wait_status(space, lambda s: s["phase"] == "loaded" and s["url"] == base + "/form-nav")
        form_nav_id = call("status", {"space": space})["navigationId"]
        call("click", {"space": space, "x": 100, "y": 40})
        call("type", {"space": space, "text": "nav"})
        call("press", {"space": space, "key": "Enter"})
        status = wait_status(space, lambda s: s["phase"] == "loaded" and s["url"] == base + "/submitted?v=nav")
        check("F50 form Enter allocates one id", status["navigationId"] == form_nav_id + 1, status)
        check("F50 form final url/title", status["url"] == base + "/submitted?v=nav" and status["title"] == "Submitted", status)
        check("F50 form keeps requestedUrl", status["requestedUrl"] == base + "/form-nav", status)
        check("F50 submitted page loaded", wait_event("loaded", "?v=nav"), events_with("loaded"))

        # ---- F49 target and focus feedback
        call("navigate", {"space": space, "url": base + "/form"})
        wait_status(space, lambda s: s["phase"] == "loaded" and s["url"] == base + "/form")
        input_before = len(events_with("input"))
        for method, params in (
            ("type", {"space": space, "text": "x"}),
            ("fill", {"space": space, "text": "x"}),
            ("clear", {"space": space}),
        ):
            error = call(method, params, ok=False)
            check(f"F49 {method} without focus -> NO_FOCUS", error.get("code") == "NO_FOCUS", error)
        time.sleep(0.4)
        check("F49 NO_FOCUS sends no input", len(events_with("input")) == input_before, events_with("input"))

        pressed = call("press", {"space": space, "key": "Escape"})
        check("F49 press without focus is accepted",
              pressed.get("accepted") is True and pressed["focus"]["before"] is None, pressed)

        cursor_before = call("status", {"space": space})["cursor"]
        doc_before = len(events_with("docclick"))
        no_target = call("click", {"space": space, "x": 600, "y": 500}, ok=False)
        check("F49 click empty area -> NO_TARGET", no_target.get("code") == "NO_TARGET", no_target)
        time.sleep(0.4)
        check("F49 NO_TARGET sends no click", len(events_with("docclick")) == doc_before, events_with("docclick"))
        check("F49 NO_TARGET leaves cursor unchanged", call("status", {"space": space})["cursor"] == cursor_before)

        clicked = call("click", {"space": space, "x": 100, "y": 40})
        target = clicked["target"]
        focus = clicked["focus"]
        rect = target["rect"]
        check("F49 click target tag/role/name",
              target["tag"] == "input" and target["role"] == "textbox" and target["name"] == "Value", target)
        check("F49 click target rect",
              rect["x"] == 20 and rect["y"] == 20 and 280 <= rect["width"] <= 320 and 36 <= rect["height"] <= 60, rect)
        check("F49 click target ref", target["path"] == "input#n" and target["ref"].startswith("r"), target)
        check("F49 click focus before/after",
              focus["before"] is None and focus["after"]["tag"] == "input" and focus["after"]["editable"] is True, focus)

        typed = call("type", {"space": space, "text": "hola"})
        check("F49 type returns target and focus",
              typed["target"]["tag"] == "input" and typed["target"]["role"] == "textbox"
              and typed["focus"]["before"]["tag"] == "input" and typed["focus"]["after"]["tag"] == "input", typed)
        check("F49 type effect", wait_event("input", "hola"), events_with("input"))

        filled = call("fill", {"space": space, "text": "mundo"})
        check("F49 fill returns target and focus",
              filled["target"]["tag"] == "input" and filled["focus"]["after"]["tag"] == "input", filled)
        check("F49 fill effect", wait_event("input", "mundo"), events_with("input"))

        clear_before = len(events_with("input"))
        cleared = call("clear", {"space": space})
        check("F49 clear returns target and focus",
              cleared["target"]["tag"] == "input" and cleared["focus"]["after"]["tag"] == "input", cleared)
        check("F49 clear effect", wait_event("input", "", after=clear_before), events_with("input"))

        nav_before = call("status", {"space": space})["navigationId"]
        pressed = call("press", {"space": space, "key": "Enter"})
        check("F49 press with focus returns focus",
              pressed.get("accepted") is True
              and pressed["focus"]["before"]["tag"] == "input" and pressed["focus"]["after"]["tag"] == "input", pressed)
        check("F49 press on preventDefault form does not navigate",
              call("status", {"space": space})["navigationId"] == nav_before)

        # ---- F21 bounded DOM snapshot
        call("navigate", {"space": space, "url": base + "/nested"})
        wait_status(space, lambda s: s["phase"] == "loaded" and s["url"] == base + "/nested")
        snapshot = call("snapshot", {"space": space})
        check("F21 snapshot is a bounded DOM role tree",
              snapshot["derivation"] == "dom-js" and snapshot["count"] > 0 and snapshot["truncated"] is False, snapshot)
        query_node = find_node(snapshot, name="Query")
        check("F21 snapshot input role/name/ref",
              query_node is not None and query_node["tag"] == "input"
              and query_node["role"] == "textbox" and query_node["path"] == "input#q"
              and query_node["ref"].startswith("r"), query_node)
        check("F21 snapshot omits values by default", query_node is not None and "value" not in query_node, query_node)
        check("F21 snapshot node shape",
              query_node is not None and all(key in query_node for key in ("rect", "editable", "visible", "depth", "childCount")), query_node)

        with_values = call("snapshot", {"space": space, "includeValues": True})
        check("F21 includeValues keeps normal value",
              (find_node(with_values, name="Query") or {}).get("value") == "visible", with_values)
        for name in ("Password", "Email", "Token"):
            node = find_node(with_values, name=name)
            check(f"F21 redacts {name}", node is not None and node.get("value") == "[redacted]", node)
        check("F21 raw password never leaves the page", "hunter2" not in json.dumps(with_values))

        role_snapshot = call("snapshot", {"space": space, "role": "button"})
        check("F21 role filter",
              role_snapshot["count"] == 1 and role_snapshot["nodes"][0]["name"] == "Save", role_snapshot)
        text_snapshot = call("snapshot", {"space": space, "text": "Alpha"})
        check("F21 text filter",
              text_snapshot["count"] == 1 and text_snapshot["nodes"][0]["name"] == "Alpha paragraph", text_snapshot)
        scope_snapshot = call("snapshot", {"space": space, "scope": "#section"})
        check("F21 scope excludes ancestors",
              scope_snapshot["count"] > 0 and find_node(scope_snapshot, name="Root") is None, scope_snapshot)
        shallow = call("snapshot", {"space": space, "maxDepth": 1})
        check("F21 maxDepth bounds the tree",
              find_node(shallow, name="Save") is None and find_node(shallow, name="Section") is not None, shallow)

        page1 = call("snapshot", {"space": space, "limit": 2})
        page2 = call("snapshot", {"space": space, "limit": 2, "cursor": page1["nextCursor"]})
        check("F21 pagination",
              page1["count"] == 2 and page1["truncated"] is True and page1["nextCursor"] == 2, page1)
        check("F21 cursor advances without overlap",
              page2["count"] == 2
              and {node["ref"] for node in page1["nodes"]}.isdisjoint({node["ref"] for node in page2["nodes"]}),
              (page1, page2))
        missing_scope = call("snapshot", {"space": space, "scope": "#missing"}, ok=False)
        check("F21 missing scope -> INVALID_ARGUMENT",
              missing_scope.get("code") == "INVALID_ARGUMENT", missing_scope)

        # ---- F25 wait conditions
        waited = call("wait", {
            "space": space,
            "condition": {"kind": "selector", "selector": "#root"},
            "timeoutMs": 2000,
        })
        check("F25 selector wait",
              waited["matched"] is True and waited["kind"] == "selector", waited)
        check("F25 wait reports navigation state",
              waited["navigationId"] == call("status", {"space": space})["navigationId"]
              and waited["url"] == base + "/nested" and waited["title"] == "Nested", waited)
        text_wait = call("wait", {"space": space, "condition": {"kind": "text", "text": "Alpha paragraph"}, "timeoutMs": 2000})
        check("F25 text wait", text_wait["matched"] is True, text_wait)
        role_wait = call("wait", {"space": space, "condition": {"kind": "role", "role": "textbox", "name": "Query"}, "timeoutMs": 2000})
        check("F25 role+name wait", role_wait["matched"] is True, role_wait)
        url_wait = call("wait", {"space": space, "condition": {"kind": "url", "url": "/nested", "mode": "contains"}, "timeoutMs": 2000})
        check("F25 url wait", url_wait["matched"] is True, url_wait)
        all_wait = call("wait", {
            "space": space,
            "condition": {"kind": "all", "conditions": [
                {"kind": "selector", "selector": "#section"},
                {"kind": "text", "text": "Nested title"},
            ]},
            "timeoutMs": 2000,
        })
        check("F25 all wait", all_wait["matched"] is True and all_wait["kind"] == "all", all_wait)
        dom_ready = call("wait", {"space": space, "condition": {"kind": "domReady"}, "timeoutMs": 2000})
        check("F25 domReady wait", dom_ready["matched"] is True, dom_ready)
        load_wait = call("wait", {"space": space, "condition": {"kind": "load"}, "timeoutMs": 2000})
        check("F25 load wait", load_wait["matched"] is True, load_wait)

        call("navigate", {"space": space, "url": base + "/delayed"})
        wait_status(space, lambda s: s["phase"] == "loaded" and s["url"] == base + "/delayed")
        started = time.monotonic()
        delayed = call("wait", {"space": space, "condition": {"kind": "selector", "selector": "#late-child"}, "timeoutMs": 3000})
        check("F25 polls until delayed DOM appears",
              delayed["matched"] is True and time.monotonic() - started >= 0.2, delayed)
        delayed_text = call("wait", {"space": space, "condition": {"kind": "text", "text": "Late content ready"}, "timeoutMs": 2000})
        check("F25 waits for delayed text", delayed_text["matched"] is True, delayed_text)

        started = time.monotonic()
        timed_out = call("wait", {
            "space": space,
            "condition": {"kind": "selector", "selector": "#never"},
            "timeoutMs": 300,
        }, ok=False)
        elapsed_wall = time.monotonic() - started
        check("F25 missing selector -> WAIT_TIMEOUT",
              timed_out.get("code") == "WAIT_TIMEOUT" and "300" in timed_out.get("message", ""), timed_out)
        check("F25 timeout respects the deadline", 0.25 <= elapsed_wall <= 3, elapsed_wall)
        unsupported = call("wait", {"space": space, "condition": {"kind": "response"}, "timeoutMs": 300}, ok=False)
        check("F25 response -> UNSUPPORTED_CONDITION",
              unsupported.get("code") == "UNSUPPORTED_CONDITION", unsupported)
        invalid_selector = call("wait", {"space": space, "condition": {"kind": "selector", "selector": "#bad["}, "timeoutMs": 1000}, ok=False)
        check("F25 invalid selector -> INVALID_ARGUMENT",
              invalid_selector.get("code") == "INVALID_ARGUMENT", invalid_selector)

        # ---- F54 act and observe
        call("navigate", {"space": space, "url": base + "/act"})
        wait_status(space, lambda s: s["phase"] == "loaded" and s["url"] == base + "/act")
        act_clicks = len(events_with("actclick"))
        act_inputs = len(events_with("actinput"))
        no_target = call("act", {"space": space, "action": {"kind": "click", "x": 600, "y": 500}, "timeoutMs": 2000}, ok=False)
        check("F54 act click NO_TARGET", no_target.get("code") == "NO_TARGET", no_target)
        no_focus = call("act", {"space": space, "action": {"kind": "type", "text": "x"}, "timeoutMs": 2000}, ok=False)
        check("F54 act type NO_FOCUS", no_focus.get("code") == "NO_FOCUS", no_focus)
        time.sleep(0.4)
        check("F54 failed act sends no input",
              len(events_with("actclick")) == act_clicks and len(events_with("actinput")) == act_inputs,
              (events_with("actclick"), events_with("actinput")))

        baseline = call("status", {"space": space})["frameGeneration"]
        acted = call("act", {
            "space": space,
            "action": {"kind": "click", "x": 80, "y": 100},
            "wait": {"kind": "text", "text": "Saved"},
            "timeoutMs": 5000,
            "include": {"snapshot": True},
        })
        check("F54 click+wait action result",
              acted["action"]["kind"] == "click" and acted["action"]["result"]["target"]["tag"] == "button", acted["action"])
        check("F54 click+wait condition", acted["wait"]["kind"] == "text" and acted["wait"]["matched"] is True, acted["wait"])
        check("F54 act returns status/navigation",
              acted["status"]["url"] == base + "/act" and acted["navigationId"] == acted["status"]["navigationId"], acted["status"])
        check("F54 snapshot observes the wait effect",
              acted["snapshot"]["derivation"] == "dom-js" and find_node(acted["snapshot"], name="Saved") is not None, acted["snapshot"])
        check("F54 act frame is fresh", acted["frameGeneration"] >= baseline, (acted["frameGeneration"], baseline))

        call("navigate", {"space": space, "url": base + "/form"})
        wait_status(space, lambda s: s["phase"] == "loaded" and s["url"] == base + "/form")
        call("click", {"space": space, "x": 100, "y": 40})
        baseline = call("status", {"space": space})["frameGeneration"]
        typed = call("act", {
            "space": space,
            "action": {"kind": "type", "text": "x"},
            "timeoutMs": 4000,
            "include": {"snapshot": True},
        })
        check("F54 act without wait returns a fresh frame",
              typed["wait"]["kind"] == "frameFresh" and typed["frameGeneration"] > baseline,
              {"wait": typed["wait"], "frameGeneration": typed["frameGeneration"], "baseline": baseline})
        check("F54 act includes bounded snapshot", typed["snapshot"]["count"] > 0,
              {"snapshot": typed["snapshot"], "status": typed["status"], "wait": typed["wait"]})

        call("navigate", {"space": space, "url": base + "/form-nav"})
        wait_status(space, lambda s: s["phase"] == "loaded" and s["url"] == base + "/form-nav")
        call("click", {"space": space, "x": 100, "y": 40})
        filled = call("act", {"space": space, "action": {"kind": "fill", "text": "nav2"}, "timeoutMs": 4000})
        check("F54 act fill", filled["action"]["kind"] == "fill" and filled["action"]["result"]["target"]["tag"] == "input", filled["action"])
        nav_before = call("status", {"space": space})["navigationId"]
        pressed = call("act", {
            "space": space,
            "action": {"kind": "press", "key": "Enter"},
            "wait": {"kind": "url", "url": "/submitted", "mode": "contains"},
            "timeoutMs": 8000,
            "include": {"screenshot": True},
        })
        check("F54 press+wait navigation",
              pressed["action"]["kind"] == "press" and pressed["wait"]["matched"] is True
              and pressed["status"]["url"] == base + "/submitted?v=nav2", pressed["status"])
        check("F54 act navigation id advanced", pressed["navigationId"] > nav_before, (pressed["navigationId"], nav_before))
        shot = pressed["screenshot"]
        image = pathlib.Path(shot["path"]).read_bytes()
        check("F54 act screenshot is a real PNG",
              image[:8] == b"\x89PNG\r\n\x1a\n" and struct.unpack(">II", image[16:24]) == (800, 600)
              and shot["cursorIncluded"] is False, shot)

        navigated = call("act", {
            "space": space,
            "action": {"kind": "navigate", "url": base + "/two"},
            "wait": {"kind": "url", "url": "/two", "mode": "contains"},
            "timeoutMs": 5000,
        })
        check("F54 act navigate",
              navigated["action"]["kind"] == "navigate" and navigated["wait"]["matched"] is True
              and navigated["status"]["url"] == base + "/two" and navigated["status"]["title"] == "Two",
              navigated["status"])

        call("navigate", {"space": space, "url": base + "/act"})
        wait_status(space, lambda s: s["phase"] == "loaded" and s["url"] == base + "/act")
        act_timeout = call("act", {
            "space": space,
            "action": {"kind": "click", "x": 80, "y": 100},
            "wait": {"kind": "text", "text": "Never appears"},
            "timeoutMs": 400,
        }, ok=False)
        check("F54 act wait timeout -> ACT_TIMEOUT", act_timeout.get("code") == "ACT_TIMEOUT", act_timeout)

        # ---- F54 act by ref (F22)
        call("navigate", {"space": space, "url": base + "/act"})
        wait_status(space, lambda s: s["phase"] == "loaded" and s["url"] == base + "/act")
        act_snapshot = call("snapshot", {"space": space})
        act_revision = act_snapshot["revision"]
        save_node = find_node(act_snapshot, path="button#save")
        act_clicks_before = len(events_with("actclick"))
        acted_ref = call("act", {
            "space": space,
            "action": {"kind": "click", "ref": save_node["ref"], "revision": act_revision},
            "wait": {"kind": "text", "text": "Saved"},
            "timeoutMs": 5000,
        })
        check("F54 act click by ref",
              acted_ref["action"]["result"]["target"]["ref"] == save_node["ref"]
              and acted_ref["action"]["result"]["target"]["tag"] == "button", acted_ref["action"])
        check("F54 act click by ref effect",
              wait_event("actclick", "BUTTON", after=act_clicks_before), events_with("actclick"))

        stale_mutation_act = call("act", {
            "space": space,
            "action": {"kind": "click", "ref": save_node["ref"], "revision": act_revision},
            "timeoutMs": 2000,
        }, ok=False)
        check("F54 act ref stale after DOM mutation",
              stale_mutation_act.get("code") == "STALE_REFERENCE", stale_mutation_act)

        call("navigate", {"space": space, "url": base + "/two"})
        wait_status(space, lambda s: s["phase"] == "loaded" and s["url"] == base + "/two")
        stale_nav_act = call("act", {
            "space": space,
            "action": {"kind": "click", "ref": save_node["ref"], "revision": act_revision},
            "timeoutMs": 2000,
        }, ok=False)
        check("F54 act ref stale after navigation", stale_nav_act.get("code") == "STALE_REFERENCE", stale_nav_act)
        stale_nav_act_page = call("act", {
            "space": space,
            "action": {"kind": "click", "ref": save_node["ref"]},
            "timeoutMs": 2000,
        }, ok=False)
        check("F54 act page registry rejects another document ref",
              stale_nav_act_page.get("code") == "STALE_REFERENCE", stale_nav_act_page)

        # ---- F22 actionable refs and revision staleness
        call("navigate", {"space": space, "url": base + "/form"})
        wait_status(space, lambda s: s["phase"] == "loaded" and s["url"] == base + "/form")
        ref_snapshot = call("snapshot", {"space": space})
        revision = ref_snapshot["revision"]
        ref_navigation = ref_snapshot["navigationId"]
        input_node = find_node(ref_snapshot, name="Value")
        check("F22 snapshot returns revision/navigationId",
              isinstance(revision, int) and ref_navigation == call("status", {"space": space})["navigationId"], ref_snapshot)
        check("F22 snapshot ref is actionable and path is informational",
              input_node is not None and input_node["ref"].startswith("r") and input_node["path"] == "input#n", input_node)
        input_ref = input_node["ref"]

        clicked = call("click", {"space": space, "ref": input_ref, "revision": revision})
        check("F22 click by ref",
              clicked["target"]["ref"] == input_ref and clicked["target"]["tag"] == "input"
              and clicked["focus"]["after"]["tag"] == "input", clicked)
        typed = call("type", {"space": space, "ref": input_ref, "revision": revision, "text": "ab"})
        check("F22 type by ref", typed["target"]["ref"] == input_ref, typed)
        check("F22 type by ref effect", wait_event("input", "ab"), events_with("input"))
        filled = call("fill", {"space": space, "ref": input_ref, "revision": revision, "text": "cd"})
        check("F22 fill by ref", filled["target"]["ref"] == input_ref, filled)
        check("F22 fill by ref effect", wait_event("input", "cd"), events_with("input"))
        clear_before = len(events_with("input"))
        cleared = call("clear", {"space": space, "ref": input_ref, "revision": revision})
        check("F22 clear by ref", cleared["target"]["ref"] == input_ref, cleared)
        check("F22 clear by ref effect", wait_event("input", "", after=clear_before), events_with("input"))

        call("navigate", {"space": space, "url": base + "/nested"})
        wait_status(space, lambda s: s["phase"] == "loaded" and s["url"] == base + "/nested")
        stale_nav = call("click", {"space": space, "ref": input_ref, "revision": revision}, ok=False)
        check("F22 ref stale after navigation", stale_nav.get("code") == "STALE_REFERENCE", stale_nav)
        stale_nav_page = call("click", {"space": space, "ref": input_ref}, ok=False)
        check("F22 page registry rejects ref from another document",
              stale_nav_page.get("code") == "STALE_REFERENCE", stale_nav_page)

        call("navigate", {"space": space, "url": base + "/controls"})
        wait_status(space, lambda s: s["phase"] == "loaded" and s["url"] == base + "/controls")
        controls = call("snapshot", {"space": space})
        controls_revision = controls["revision"]
        hover_node = find_node(controls, path="div#hover")
        hover_ref = hover_node["ref"]
        hovered = call("hover", {"space": space, "ref": hover_ref, "revision": controls_revision})
        check("F23 hover by ref", hovered["target"]["ref"] == hover_ref and wait_event("hover", "enter"), hovered)
        time.sleep(0.3)
        clicks_before_stale = len(events_with("pageclick"))
        stale_mutation = call("click", {"space": space, "ref": hover_ref, "revision": controls_revision}, ok=False)
        check("F22 ref stale after DOM mutation",
              stale_mutation.get("code") == "STALE_REFERENCE", stale_mutation)
        check("F22 stale ref sends no click",
              len(events_with("pageclick")) == clicks_before_stale, events_with("pageclick"))

        # ---- F23 select, hover, drag
        refreshed_controls = call("snapshot", {"space": space})
        check("F22 DOM mutation bumps snapshot revision",
              refreshed_controls["revision"] > controls_revision,
              {"before": controls_revision, "after": refreshed_controls["revision"]})
        controls = refreshed_controls
        controls_revision = controls["revision"]
        select_ref = find_node(controls, path="select#sel")["ref"]
        selected = call("select", {"space": space, "ref": select_ref, "revision": controls_revision, "value": "b"})
        check("F23 select by value",
              selected["selectedValue"] == "b" and wait_event("select", "b"), selected)
        selected = call("select", {"space": space, "ref": select_ref, "revision": controls_revision, "label": "Gamma"})
        check("F23 select by label",
              selected["selectedValue"] == "c" and wait_event("select", "c"), selected)
        missing_option = call("select", {"space": space, "ref": select_ref, "revision": controls_revision, "label": "Nope"}, ok=False)
        check("F23 select missing option", missing_option.get("code") == "OPTION_NOT_FOUND", missing_option)

        hover_count = len(events_with("hover"))
        hovermove_count = len(events_with("hovermove"))
        call("scrollTo", {"space": space, "x": 0, "y": 0})
        call("mouseMove", {"space": space, "x": 500, "y": 150})
        hover_point = call("hover", {"space": space, "x": 100, "y": 230})
        check("F23 hover by point",
              hover_point["accepted"] is True
              and wait_event("hovermove", "1", after=hovermove_count),
              {"response": hover_point, "events": events_with("hover"), "moves": events_with("hovermove")})

        controls = call("snapshot", {"space": space})
        controls_revision = controls["revision"]
        drag_ref = find_node(controls, path="div#drag")["ref"]
        drop_ref = find_node(controls, path="div#drop")["ref"]
        dragged = call("drag", {
            "space": space,
            "from": {"ref": drag_ref},
            "to": {"ref": drop_ref},
            "steps": 8,
            "revision": controls_revision,
        })
        check("F23 drag refs accepted", dragged["accepted"] is True, dragged)
        check("F23 drag reaches drop target",
              wait_until(lambda: any(value.startswith("up:") for value in events_with("drag")), 5)
              and events_with("drag")[-1] == "up:drop", events_with("drag"))
        check("F23 drag sends intermediate moves", len(events_with("dragmove")) >= 2, len(events_with("dragmove")))
        drag_before = len(events_with("drag"))
        point_drag = call("drag", {
            "space": space,
            "from": {"x": 60, "y": 330},
            "to": {"x": 360, "y": 340},
            "steps": 4,
        })
        check("F23 drag by points",
              point_drag["accepted"] is True
              and wait_until(lambda: len(events_with("drag")) >= drag_before + 2, 5)
              and events_with("drag")[-1].startswith("up:"), events_with("drag"))

        # ---- F51 controlled scroll (positive Y = down)
        scrolled = call("scrollTo", {"space": space, "x": 0, "y": 500})
        check("F51 scrollTo absolute",
              scrolled["scrollY"] == 500 and scrolled["scrollX"] == 0, scrolled)
        check("F51 scroll metrics are present",
              all(key in scrolled for key in ("scrollWidth", "scrollHeight", "clientWidth", "clientHeight")), scrolled)
        scrolled = call("scrollBy", {"space": space, "dx": 0, "dy": 300})
        check("F51 scrollBy positive Y goes down", scrolled["scrollY"] == 800, scrolled)
        scrolled = call("scrollTo", {"space": space, "edge": "bottom"})
        check("F51 scrollTo bottom edge", scrolled["scrollY"] > 1000 and scrolled["scrollHeight"] > 2000, scrolled)
        controls = call("snapshot", {"space": space})
        drop_ref = find_node(controls, path="div#drop")["ref"]
        scrolled = call("scrollTo", {"space": space, "ref": drop_ref})
        check("F51 scrollTo ref", 0 <= scrolled["scrollY"] <= 500 and scrolled["target"]["ref"] == drop_ref, scrolled)
        scrolled = call("scrollTo", {"space": space, "x": 0, "y": 0})
        check("F51 scrollTo top", scrolled["scrollY"] == 0, scrolled)
        check("F51 scroll event reported", wait_until(lambda: len(events_with("scroll")) > 0), events_with("scroll"))
        click_after_scroll = call("click", {"space": space, "x": 80, "y": 440})
        check("F51 coordinates remain viewport-relative after scroll",
              click_after_scroll["target"]["tag"] == "button" and click_after_scroll["point"] == {"x": 80, "y": 440},
              click_after_scroll)
        legacy_scroll = call("scroll", {"space": space, "delta_y": 100})
        check("F51 legacy scroll stays positive-up and documented",
              legacy_scroll.get("positiveDelta") == "up", legacy_scroll)

        # ---- F52 full mouse
        call("scrollTo", {"space": space, "x": 0, "y": 0})
        right = call("click", {"space": space, "x": 80, "y": 440, "button": "right"})
        check("F52 right click",
              right["button"] == "right" and right["target"]["tag"] == "button"
              and wait_event("right", "context"), right)
        double = call("click", {"space": space, "x": 80, "y": 500, "clickCount": 2})
        check("F52 double click",
              double["clickCount"] == 2 and wait_event("dbl", "2")
              and "1:2" in events_with("dblclick"), {"response": double, "dblclick": events_with("dblclick")})
        middle = call("click", {"space": space, "x": 80, "y": 440, "button": "middle"})
        check("F52 middle click", middle["button"] == "middle" and wait_event("aux", "1"), middle)
        modified = call("click", {
            "space": space,
            "x": 80,
            "y": 560,
            "modifiers": {"control": True, "shift": True},
        })
        check("F52 modifier click", modified["accepted"] is True and wait_event("mod", "ctrlshift"), modified)
        moved = call("mouseMove", {"space": space, "x": 500, "y": 150})
        check("F52 mouse move at point", moved["point"] == {"x": 500, "y": 150}, moved)
        wheel = call("wheel", {"space": space, "x": 400, "y": 200, "deltaX": 5, "deltaY": -120})
        wheel_values = wait_until(lambda: events_with("wheel") or None, 5) or []
        check("F52 wheel at point",
              wheel["accepted"] is True and wheel_values
              and int(wheel_values[-1].split(",")[1]) != 0,
              {"response": wheel, "events": wheel_values})

        # ---- F24 same-origin iframes and open shadow DOM
        call("navigate", {"space": space, "url": base + "/frames"})
        wait_status(space, lambda s: s["phase"] == "loaded" and s["url"] == base + "/frames")

        def frames_snapshot():
            snap = call("snapshot", {"space": space})
            return snap if find_node(snap, name="Inner save") else None

        frames = wait_until(frames_snapshot, 10)
        frames_revision = frames["revision"]
        inner_save = find_node(frames, name="Inner save")
        check("F24 snapshot includes same-origin iframe content",
              inner_save is not None and inner_save.get("frame") == "iframe#same", inner_save)
        check("F24 iframe node path carries the frame chain",
              inner_save is not None and inner_save["path"].startswith("frame(iframe#same)>"), inner_save)
        inner_saves = [node for node in frames["nodes"] if node.get("name") == "Inner save"]
        check("F24 cross-origin iframe is not traversed", len(inner_saves) == 1,
              [node.get("frame") for node in inner_saves])
        shadow_button = find_node(frames, name="Shadow")
        check("F24 snapshot includes open shadow DOM",
              shadow_button is not None and shadow_button.get("shadow") is True, shadow_button)
        check("F24 shadow path carries the host chain",
              shadow_button is not None and "::shadow>" in shadow_button["path"], shadow_button)

        inner_input = find_node(frames, name="Inner value")
        frame_inputs_before = len(events_with("frameinput"))
        filled_frame = call("fill", {
            "space": space,
            "ref": inner_input["ref"],
            "revision": frames_revision,
            "text": "inside",
        })
        check("F24 fill by ref inside an iframe",
              filled_frame["target"]["ref"] == inner_input["ref"], filled_frame)
        check("F24 iframe input receives the text",
              wait_event("frameinput", "inside", after=frame_inputs_before), events_with("frameinput"))

        frame_clicks_before = len(events_with("frameclick"))
        clicked_frame = call("click", {
            "space": space,
            "ref": inner_save["ref"],
            "revision": frames_revision,
        })
        check("F24 click by ref inside an iframe",
              clicked_frame["target"]["ref"] == inner_save["ref"], clicked_frame)
        check("F24 iframe click reaches the button",
              wait_event("frameclick", "1", after=frame_clicks_before), events_with("frameclick"))
        time.sleep(0.5)
        stale_frame = call("click", {
            "space": space,
            "ref": inner_save["ref"],
            "revision": frames_revision,
        }, ok=False)
        check("F24 iframe DOM mutation invalidates refs",
              stale_frame.get("code") == "STALE_REFERENCE", stale_frame)

        refreshed_frames = call("snapshot", {"space": space})
        shadow_button = find_node(refreshed_frames, name="Shadow")
        shadow_clicks_before = len(events_with("shadowclick"))
        clicked_shadow = call("click", {
            "space": space,
            "ref": shadow_button["ref"],
            "revision": refreshed_frames["revision"],
        })
        check("F24 click by ref in open shadow DOM",
              clicked_shadow["target"]["ref"] == shadow_button["ref"], clicked_shadow)
        check("F24 shadow click reaches the button",
              wait_event("shadowclick", "1", after=shadow_clicks_before), events_with("shadowclick"))
        time.sleep(0.3)
        stale_shadow = call("click", {
            "space": space,
            "ref": shadow_button["ref"],
            "revision": refreshed_frames["revision"],
        }, ok=False)
        check("F24 shadow DOM mutation invalidates refs",
              stale_shadow.get("code") == "STALE_REFERENCE", stale_shadow)

        fail_before = call("status", {"space": space})["navigationId"]
        call("navigate", {"space": space, "url": "http://127.0.0.1:1/unreachable"})
        failed_status = wait_until(
            lambda: (lambda s: s if s["phase"] == "failed" else None)(call("status", {"space": space})),
            15,
        )
        check("F50 failed load allocates one id",
              failed_status is not None and failed_status["navigationId"] == fail_before + 1, failed_status)
        fail_events = [
            event for event in (failed_status or {}).get("navigationEvents", [])
            if event["navigationId"] == (failed_status or {}).get("navigationId")
        ]
        check("F50 failed load records fail event",
              bool(fail_events) and fail_events[-1]["type"] == "fail" and fail_events[-1].get("error"), fail_events)
        time.sleep(1)
        failed_again = call("status", {"space": space})
        check("F50 error page keeps failed id",
              failed_again["phase"] == "failed" and failed_again["navigationId"] == fail_before + 1, failed_again)

        call("shutdown")
        app.wait(timeout=15)
        check("clean shutdown (exit 0)", app.returncode == 0, app.returncode)
    finally:
        if app is not None:
            if app.poll() is None:
                try:
                    app.stdin.close()
                except Exception:
                    pass
            terminate(app, "nautaz")
        server.shutdown()
        server.server_close()
        server_cross.shutdown()
        server_cross.server_close()
        if xephyr is not None:
            terminate(xephyr, "Xephyr")
        for pid_file in ("app.pid", "xephyr.pid"):
            path = session / pid_file
            if path.exists():
                path.unlink()

    failed = [name for name, ok in results if not ok]
    print(f"\n{len(results) - len(failed)}/{len(results)} checks passed")
    if failed:
        print("evidence kept at", session)
        sys.exit(1)
    print("PASS S2 Slices A+B+C+D (control, observation, refs, scroll, mouse)")
    shutil.rmtree(session, ignore_errors=True)
    sys.exit(0)


if __name__ == "__main__":
    main()
