#!/usr/bin/env python3
"""F24 cross-origin/OOPIF frames E2E with real CEF.

Serves two sites (127.0.0.1 and localhost on different ports, so Chromium site isolation
puts the child in its own renderer process) and covers: `frames` enumeration, opt-in
`snapshot.crossOriginFrames` merge, fill and click by frame ref with the effect verified
inside the child, STALE_REFERENCE after a mutation inside it, unchanged `window.origin`
on both sides, the top level still unable to read the child document, and the explicit
UNSUPPORTED_FRAME rejection. Runs on the existing display with --service (no window);
never pass --xephyr in automated runs.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  export DISPLAY=${DISPLAY:-:1}
  python3 examples/e2e_s2_frames.py $PWD/target/debug/nautaz
"""
import argparse
import http.server
import json
import os
import pathlib
import queue
import subprocess
import sys
import threading
import time
import urllib.parse

CHILD = """<!doctype html><meta charset="utf-8"><title>child</title>
<style>
body{margin:0;font:16px sans-serif}
button{position:absolute;left:20px;top:20px;width:150px;height:40px;font:inherit}
input{position:absolute;left:20px;top:80px;width:240px;height:40px;font:inherit}
#out{position:absolute;left:20px;top:140px}
</style>
<button id="pay">Pay now</button>
<input id="nick" aria-label="Nickname" autocomplete="off">
<p id="out">Idle</p>
<script>
document.getElementById('pay').addEventListener('click', () => {
  fetch('/report?tag=childclick&value=' + encodeURIComponent(window.origin));
  setTimeout(() => { document.getElementById('out').textContent = 'Paid'; }, 150);
});
document.getElementById('nick').addEventListener('input', event =>
  fetch('/report?tag=childinput&value=' + encodeURIComponent(event.target.value)));
</script>"""

SAME = """<!doctype html><meta charset="utf-8"><title>same</title>
<button style="position:absolute;left:10px;top:10px">Same button</button>"""

TOP = """<!doctype html><meta charset="utf-8"><title>top</title>
<style>
body{margin:0;font:16px sans-serif}
iframe{position:absolute;border:0}
#same{left:20px;top:20px;width:200px;height:80px}
#cross{left:300px;top:120px;width:420px;height:260px;border:5px solid #888;padding:7px}
#check{position:absolute;left:20px;top:420px;width:200px;height:40px}
</style>
<iframe id="same" src="/same"></iframe>
<iframe id="cross" src="__CROSS__/child"></iframe>
<button id="check">Check origin</button>
<script>
document.getElementById('check').addEventListener('click', () => {
  let access = 'blocked';
  try {
    const doc = document.getElementById('cross').contentDocument;
    if (doc && doc.body) access = 'open';
  } catch (_) { access = 'blocked'; }
  document.title = 'origin:' + window.origin + '|access:' + access;
});
</script>"""

events = []
lock = threading.Lock()
CROSS = ""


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
        body = {"/top": TOP.replace("__CROSS__", CROSS), "/child": CHILD, "/same": SAME}.get(url.path)
        if body is None:
            self.send_response(404)
            self.end_headers()
            return
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.end_headers()
        self.wfile.write(body.encode())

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


def events_with(tag):
    with lock:
        return [value for name, value in events if name == tag]


def renderer_processes(root_pid):
    """Count renderer processes of the app: on Linux they are forked from the sandboxed
    zygote, so they appear as `--type=zygote` processes whose grandparent is a zygote too."""
    info = {}
    for proc in pathlib.Path("/proc").iterdir():
        if not proc.name.isdigit():
            continue
        try:
            stat = (proc / "stat").read_text()
            ppid = int(stat[stat.rindex(")") + 2:].split()[1])
            cmdline = (proc / "cmdline").read_bytes().replace(b"\0", b" ").decode(errors="replace")
        except (OSError, ValueError):
            continue
        info[int(proc.name)] = (ppid, cmdline)

    def descends(pid):
        for _ in range(8):
            if pid == root_pid:
                return True
            pid = info.get(pid, (0, ""))[0]
        return False

    def zygote(pid):
        return "--type=zygote" in info.get(pid, (0, ""))[1]

    return sum(
        1
        for pid, (ppid, _) in info.items()
        if zygote(pid) and zygote(ppid) and zygote(info.get(ppid, (0, ""))[0]) and descends(pid)
    )


def terminate(process, name, timeout=5):
    if process is None or process.poll() is not None:
        return
    process.terminate()
    try:
        process.wait(timeout=timeout)
    except subprocess.TimeoutExpired:
        print(f"{name} did not stop; killing PID {process.pid}", file=sys.stderr)
        process.kill()
        process.wait()


def main():
    global CROSS
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    parser.add_argument("--display")
    args = parser.parse_args()

    binary = pathlib.Path(args.binary).resolve()
    session = pathlib.Path(f"/tmp/nautaz-e2e-frames-{os.getpid()}")
    session.mkdir(mode=0o700)
    for sub in ("home", "tmp", "artifacts"):
        (session / sub).mkdir()
    print(f"session: {session}")

    top_server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Fixture)
    cross_server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Fixture)
    for server in (top_server, cross_server):
        threading.Thread(target=server.serve_forever, daemon=True).start()
    base = f"http://127.0.0.1:{top_server.server_port}"
    # Different host name => different site => out-of-process iframe under site isolation.
    CROSS = f"http://localhost:{cross_server.server_port}"
    app = None
    results = []

    def check(name, condition, detail=""):
        results.append((name, bool(condition)))
        print(("PASS " if condition else "FAIL ") + name + (f"  [{detail}]" if detail and not condition else ""))

    try:
        display = args.display or os.environ.get("DISPLAY")
        if not display:
            raise SystemExit("no display: export DISPLAY or pass --display")
        env = os.environ.copy()
        env["DISPLAY"] = display
        env["LD_LIBRARY_PATH"] = str(binary.parent) + (
            ":" + env["LD_LIBRARY_PATH"] if env.get("LD_LIBRARY_PATH") else ""
        )
        env["HOME"] = str(session / "home")
        env["TMPDIR"] = str(session / "tmp")
        env["XDG_CONFIG_HOME"] = str(session / "home" / ".config")
        env["XDG_CACHE_HOME"] = str(session / "home" / ".cache")
        env["NAUTAZ_ARTIFACTS"] = str(session / "artifacts")

        log = open(session / "app.log", "wb")
        app = subprocess.Popen(
            [str(binary), "--service"],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=log,
            text=True,
            bufsize=1,
            env=env,
        )
        log.close()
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
            reply = responses.get(timeout=60)
            assert reply["id"] == str(counter), reply
            if ok:
                assert reply["ok"], reply
                return reply["result"]
            assert not reply["ok"], reply
            return reply["error"]

        def find(snapshot, name):
            return next((node for node in snapshot["nodes"] if node.get("name") == name), None)

        caps = call("capabilities")
        check(
            "capabilities advertise frames and opt-in cross-origin snapshot",
            "frames" in caps["commands"]
            and caps["frames"]["crossOriginSnapshot"] == "opt-in"
            and caps["frames"]["siteIsolation"] is True
            and caps["frames"]["closedShadowRoots"] is False,
            caps.get("frames"),
        )

        space = call("space.create", {"viewport": {"width": 800, "height": 600}})["space"]
        call("navigate", {"space": space, "url": base + "/same"})
        assert wait_until(lambda: call("status", {"space": space})["phase"] == "loaded"), "load timeout"
        time.sleep(1.0)
        single_site = renderer_processes(app.pid)
        call("navigate", {"space": space, "url": base + "/top"})
        assert wait_until(
            lambda: (lambda s: s["phase"] == "loaded" and s["url"] == base + "/top")(call("status", {"space": space}))
        ), "load timeout"

        def cross_snapshot():
            snap = call("snapshot", {"space": space, "crossOriginFrames": True})
            return snap if find(snap, "Pay now") else None

        snap = wait_until(cross_snapshot, 15)
        check("crossOriginFrames snapshot reaches the cross-origin frame", snap is not None)
        if snap is None:
            raise SystemExit("cross-origin frame never reported nodes")

        time.sleep(1.0)
        renderers = renderer_processes(app.pid)
        print(f"renderer processes: single-site={single_site} with-cross-site-iframe={renderers}")
        check("site isolation: the cross-site child runs in its own renderer process",
              renderers > single_site, {"singleSite": single_site, "crossSite": renderers})

        listing = call("frames", {"space": space})["frames"]
        main_frame = next((f for f in listing if f["isMain"]), None)
        cross = next((f for f in listing if f["crossOrigin"]), None)
        same = next((f for f in listing if not f["isMain"] and not f["crossOrigin"]), None)
        check("frames lists the main frame as f0",
              main_frame is not None and main_frame["id"] == "f0" and main_frame["parentId"] is None
              and main_frame["origin"] == base, main_frame)
        check("frames enumerates the cross-origin iframe with its own origin",
              cross is not None and cross["origin"] == CROSS and cross["parentId"] == "f0"
              and cross["id"].startswith("f") and cross["hosted"] is True, listing)
        check("frames marks the same-origin iframe as not cross-origin",
              same is not None and same["origin"] == base and same["probeRoot"] == "f0", listing)
        check("frames URLs are reported (redacted form)",
              cross is not None and cross["url"].startswith(CROSS + "/child"), cross)

        pay = find(snap, "Pay now")
        nick = find(snap, "Nickname")
        check("cross-origin nodes carry frameId/crossOrigin and a frame ref",
              pay["frameId"] == cross["id"] and pay["crossOrigin"] is True
              and pay["ref"].startswith(cross["id"] + ":r"), pay)
        check("cross-origin nodes are attributed to the host iframe",
              pay.get("frame") == "iframe#cross" and pay["path"].startswith("frame(iframe#cross)>"), pay)
        # Host content box = left 300 + border 5 + padding 7 = 312; top 120 + 12 = 132.
        check("cross-origin rects are in top-level coordinates",
              abs(pay["rect"]["x"] - 332) <= 2 and abs(pay["rect"]["y"] - 152) <= 2, pay["rect"])
        check("snapshot metadata lists frames",
              any(f["id"] == cross["id"] and f["hosted"] for f in snap.get("frames", [])), snap.get("frames"))
        same_buttons = [n for n in snap["nodes"] if n.get("name") == "Same button"]
        check("same-origin iframe nodes are not duplicated by the cross-origin pass",
              len(same_buttons) == 1 and same_buttons[0].get("crossOrigin") is not True, same_buttons)

        default = call("snapshot", {"space": space})
        check("default snapshot keeps cross-origin frames opaque", find(default, "Pay now") is None)

        before = len(events_with("childinput"))
        filled = call("fill", {"space": space, "ref": nick["ref"], "revision": snap["revision"], "text": "zorro"})
        check("fill by frame ref returns the qualified target",
              filled["target"]["ref"] == nick["ref"] and filled["target"].get("frameId") == cross["id"], filled)
        check("fill by frame ref reaches the cross-origin input",
              wait_until(lambda: "zorro" in events_with("childinput")[before:], 5), events_with("childinput"))
        check("fill focus-after is read from the cross-origin frame",
              (filled["focus"]["after"] or {}).get("ref") == nick["ref"], filled["focus"])

        before = len(events_with("childclick"))
        clicked = call("click", {"space": space, "ref": pay["ref"], "revision": snap["revision"]})
        check("click by frame ref targets the cross-origin button",
              clicked["target"]["ref"] == pay["ref"]
              and abs(clicked["point"]["x"] - (pay["rect"]["x"] + pay["rect"]["width"] // 2)) <= 2,
              clicked)
        clicks = wait_until(lambda: events_with("childclick")[before:], 5)
        check("click by frame ref reaches the button inside the frame", clicks, events_with("childclick"))
        check("child keeps its own window.origin", clicks and clicks[0] == CROSS, clicks)

        time.sleep(0.5)
        stale = call("click", {"space": space, "ref": pay["ref"], "revision": snap["revision"]}, ok=False)
        check("mutation inside the cross-origin frame yields STALE_REFERENCE",
              stale.get("code") == "STALE_REFERENCE", stale)

        refreshed = call("snapshot", {"space": space, "crossOriginFrames": True})
        paid = find(refreshed, "Pay now")
        # Spec 007: refs are bound to the element, so the same button keeps its frame ref.
        check("fresh snapshot keeps the same frame ref for the same element",
              paid is not None and paid["frameId"] == cross["id"] and paid["ref"] == pay["ref"], paid)

        gone = call("click", {"space": space, "ref": "f999:r1"}, ok=False)
        check("unknown frame ref is STALE_REFERENCE", gone.get("code") == "STALE_REFERENCE", gone)
        rejected = call("screenshot", {"space": space, "mode": "element", "ref": paid["ref"]}, ok=False)
        check("screenshot element rejects frame refs explicitly",
              rejected.get("code") == "UNSUPPORTED_FRAME", rejected)

        check_button = find(refreshed, "Check origin")
        call("click", {"space": space, "ref": check_button["ref"], "revision": refreshed["revision"]})
        title = wait_until(
            lambda: (lambda t: t if t.startswith("origin:") else None)(call("status", {"space": space})["title"]), 5
        )
        check("top-level window.origin is unchanged", title and title.startswith("origin:" + base + "|"), title)
        check("top level still cannot read the cross-origin document",
              title and title.endswith("|access:blocked"), title)
    finally:
        if app is not None and app.poll() is None:
            try:
                app.stdin.write(json.dumps({"id": "bye", "method": "shutdown"}) + "\n")
                app.stdin.flush()
                app.stdin.close()
            except (BrokenPipeError, OSError):
                pass
            try:
                app.wait(timeout=10)
            except subprocess.TimeoutExpired:
                pass
        terminate(app, "nautaz")
        top_server.shutdown()
        cross_server.shutdown()

    passed = sum(1 for _, ok in results if ok)
    print(f"{passed}/{len(results)} checks passed")
    sys.exit(0 if results and passed == len(results) else 1)


if __name__ == "__main__":
    main()
