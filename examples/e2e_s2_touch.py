#!/usr/bin/env python3
"""F23 touch OSR E2E.

Sends real CEF touch events (BrowserHost::SendTouchEvent, no mouse fallback) and
verifies what the page receives: TouchEvent/PointerEvent(pointerType "touch"),
the synthesized click of a tap, the contextmenu of a long press, touchmove and
scrolling of a swipe, two touch points of a pinch, tap by ref, TARGET_OBSCURED
and STALE_REFERENCE, viewport/limit validation, act/plan integration, and the
difference between F29 touch emulation off and on.

Usage (existing display, no window is opened):
  export LD_LIBRARY_PATH=$PWD/target/debug
  export DISPLAY=${DISPLAY:-:1}
  python3 examples/e2e_s2_touch.py $PWD/target/debug/nautaz
"""
import argparse
import http.server
import json
import os
import pathlib
import queue
import shutil
import subprocess
import sys
import threading
import time

PAGE = """<!doctype html><meta charset="utf-8"><title>touch</title>
<style>
body{margin:0;height:3000px;font:14px sans-serif}
#pad{position:absolute;left:20px;top:20px;width:200px;height:100px;background:#ddd}
#sc{position:absolute;left:300px;top:20px;width:200px;height:300px;overflow:auto;background:#eef}
#sc div{height:2000px}
#refbtn{position:absolute;left:20px;top:150px;width:150px;height:50px}
#under{position:absolute;left:20px;top:250px;width:150px;height:50px}
#veil{position:absolute;left:10px;top:240px;width:200px;height:80px;background:rgba(0,0,0,.3);z-index:5}
#pinch{position:absolute;left:20px;top:380px;width:500px;height:150px;background:#efe}
</style>
<div id="pad">pad</div>
<div id="sc"><div>scroll</div></div>
<button id="refbtn" type="button">Ref target</button>
<button id="under" type="button">Covered</button>
<div id="veil"></div>
<div id="pinch">pinch</div>
<script>
const st = {c: {}, pt: {}, order: [], hold: 0, maxTouches: 0};
let touchStartedAt = 0;
const types = ['touchstart','touchmove','touchend','touchcancel','pointerdown','pointermove',
               'pointerup','pointercancel','mousedown','click','contextmenu'];
for (const type of types) {
  document.addEventListener(type, event => {
    const owner = event.target.closest ? event.target.closest('[id]') : null;
    const key = type + '@' + (owner ? owner.id : event.target.tagName);
    st.c[key] = (st.c[key] || 0) + 1;
    st.c[type] = (st.c[type] || 0) + 1;
    if (event.pointerType) st.pt[type] = event.pointerType;
    if (type === 'touchstart' && event.touches.length === 1) touchStartedAt = performance.now();
    if (event.touches) st.maxTouches = Math.max(st.maxTouches, event.touches.length);
    if (type === 'touchend' && event.touches.length === 0) st.hold = Math.round(performance.now() - touchStartedAt);
    st.order.push(type);
    if (st.order.length > 16) st.order.shift();
  }, {capture: true, passive: true});
}
// The title is the report channel. It only changes after input/scroll, so the DOM is
// quiet (and snapshot revisions stable) while nothing happens.
function report() {
  const next = JSON.stringify({
    st, ot: 'ontouchstart' in window, mtp: navigator.maxTouchPoints,
    sy: Math.round(scrollY), sc: Math.round(document.getElementById('sc').scrollTop)
  });
  if (document.title !== next) document.title = next;
}
let pending = 0;
function schedule() {
  clearTimeout(pending);
  report();
  pending = setTimeout(report, 120);
}
for (const type of types) document.addEventListener(type, schedule, {capture: true, passive: true});
document.addEventListener('scroll', schedule, {capture: true, passive: true});
report();
</script>"""


class Fixture(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        body = PAGE.encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.end_headers()
        self.wfile.write(body)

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


def find_node(snapshot, path):
    for node in snapshot.get("nodes", []):
        if node.get("path") == path:
            return node
    return None


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    parser.add_argument("--display")
    args = parser.parse_args()

    binary = pathlib.Path(args.binary).resolve()
    session = pathlib.Path(f"/tmp/nautaz-e2e-touch-{os.getpid()}")
    session.mkdir(mode=0o700)
    for name in ("home", "tmp", "artifacts"):
        (session / name).mkdir()
    print(f"session: {session}")

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Fixture)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    base = f"http://127.0.0.1:{server.server_port}"
    app = None
    results = []

    def check(name, condition, detail=""):
        results.append((name, bool(condition)))
        print(("PASS " if condition else "FAIL ") + name + (f"  [{detail}]" if detail and not condition else ""))

    try:
        display = args.display or os.environ.get("DISPLAY")
        if not display:
            raise SystemExit("no display: set DISPLAY or pass --display")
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
        (session / "app.pid").write_text(f"{app.pid}\n")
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

        def page(space):
            try:
                return json.loads(call("status", {"space": space})["title"])
            except (TypeError, ValueError):
                return None

        def settled(space):
            """Page state once two consecutive reads agree (events and fling settled)."""
            last = None
            for _ in range(40):
                time.sleep(0.15)
                current = page(space)
                if current is not None and current == last:
                    return current
                last = current
            return last

        def count(state, key):
            return state["st"]["c"].get(key, 0)

        def open_page(space):
            call("navigate", {"space": space, "url": base + "/touch"})
            assert wait_until(lambda: call("status", {"space": space})["phase"] == "loaded", 20), "load timeout"
            assert wait_until(lambda: page(space), 10), "page did not report"
            time.sleep(0.3)

        caps = call("capabilities")
        touch_caps = caps.get("touch", {})
        check("capabilities advertises touch command and gestures",
              "touch" in caps["commands"]
              and touch_caps.get("gestures") == ["tap", "longPress", "swipe", "pinch"]
              and touch_caps.get("mouseFallback") is False
              and touch_caps.get("pointerType") == "touch", caps.get("touch"))

        space = call("space.create", {"viewport": {"width": 800, "height": 600}})["space"]
        open_page(space)
        before = settled(space)
        check("emulation off: touch feature detection is off",
              before["ot"] is False and before["mtp"] == 0, before)

        # ---- tap by point
        tap = call("touch", {"space": space, "gesture": {"kind": "tap", "x": 100, "y": 60}})
        after = settled(space)
        check("tap result reports touch delivery and target like click",
              tap["gesture"] == "tap" and tap["pointerType"] == "touch"
              and tap["mouseFallback"] is False and tap["touchIds"] == [0]
              and tap["events"] == 2 and tap["point"] == {"x": 100, "y": 60}
              and tap["target"]["path"] == "div#pad" and tap["touchEmulation"] is False, tap)
        check("emulation off: tap fires touchstart/touchend on the target",
              count(after, "touchstart@pad") == 1 and count(after, "touchend@pad") == 1, after["st"])
        check("tap fires pointerdown/pointerup with pointerType touch",
              count(after, "pointerdown@pad") == 1 and count(after, "pointerup@pad") == 1
              and after["st"]["pt"].get("pointerdown") == "touch"
              and after["st"]["pt"].get("pointerup") == "touch", after["st"])
        order = after["st"]["order"]
        check("tap synthesizes a click (pointerType touch) after touchend",
              count(after, "click@pad") == 1 and after["st"]["pt"].get("click") == "touch"
              and "touchend" in order and "click" in order
              and order.index("touchend") < order.index("click"), after["st"])

        # ---- long press
        state0 = after
        long_press = call("touch", {"space": space, "gesture": {"kind": "longPress", "x": 100, "y": 60, "ms": 900}})
        after = settled(space)
        check("longPress holds the requested duration",
              long_press["holdMs"] == 900 and long_press["durationMs"] >= 900
              and after["st"]["hold"] >= 850, {"result": long_press, "hold": after["st"]["hold"]})
        check("longPress fires contextmenu and no click",
              count(after, "contextmenu@pad") == count(state0, "contextmenu@pad") + 1
              and count(after, "click@pad") == count(state0, "click@pad"), after["st"])

        # ---- swipe on a scrollable element and on the page
        state0 = after
        swipe = call("touch", {"space": space, "gesture": {
            "kind": "swipe", "from": {"x": 400, "y": 280}, "to": {"x": 400, "y": 80},
            "durationMs": 300, "steps": 10}})
        after = settled(space)
        check("swipe result reports geometry and every event sent",
              swipe["from"] == {"x": 400, "y": 280} and swipe["to"] == {"x": 400, "y": 80}
              and swipe["events"] == 12 and swipe["steps"] == 10
              and swipe["durationMs"] >= 300 and swipe["target"]["name"] == "scroll"
              and swipe["target"]["rect"]["x"] == 300, swipe)
        moves = count(after, "touchmove@sc") - count(state0, "touchmove@sc")
        check("swipe delivers a touchmove sequence to the element",
              moves >= 2 and count(after, "touchend@sc") == count(state0, "touchend@sc") + 1,
              {"touchmoves": moves, "st": after["st"]})
        check("swipe scrolls the scrollable element", after["sc"] > 0 and after["sy"] == 0, after)
        page_swipe = call("touch", {"space": space, "gesture": {
            "kind": "swipe", "from": {"x": 650, "y": 500}, "to": {"x": 650, "y": 200}}})
        after = settled(space)
        check("swipe on the document scrolls the page",
              page_swipe["accepted"] is True and page_swipe["target"] is None
              and after["sy"] > 0, {"result": page_swipe, "page": after})
        call("scrollTo", {"space": space, "x": 0, "y": 0})
        wait_until(lambda: (page(space) or {}).get("sy") == 0, 5)

        # ---- pinch with two touch ids
        pinch = call("touch", {"space": space, "gesture": {
            "kind": "pinch", "x": 270, "y": 455, "startDistance": 100, "endDistance": 300,
            "durationMs": 200, "steps": 5}})
        after = settled(space)
        check("pinch uses two tracked touch ids",
              pinch["touchIds"] == [0, 1] and pinch["events"] == 14, pinch)
        check("pinch delivers two simultaneous touches to the page",
              after["st"]["maxTouches"] == 2, after["st"])
        # A pinch may zoom the visual viewport; start the ref checks from a fresh document.
        open_page(space)

        # ---- tap by ref, stale revision, obscured target
        snapshot = call("snapshot", {"space": space})
        revision = snapshot["revision"]
        ref_node = find_node(snapshot, "button#refbtn")
        under_node = find_node(snapshot, "button#under")
        state0 = settled(space)
        by_ref = call("touch", {"space": space, "gesture": {
            "kind": "tap", "ref": ref_node["ref"], "revision": revision}})
        after = settled(space)
        check("tap by ref returns the ref target",
              by_ref["target"]["ref"] == ref_node["ref"] and by_ref["target"]["path"] == "button#refbtn", by_ref)
        check("tap by ref clicks the element with touch",
              count(after, "touchstart@refbtn") == 1 and count(after, "click@refbtn") == 1
              and after["st"]["pt"].get("click") == "touch", after["st"])
        stale = call("touch", {"space": space, "gesture": {
            "kind": "tap", "ref": ref_node["ref"], "revision": revision + 1000}}, ok=False)
        check("stale revision -> STALE_REFERENCE", stale["code"] == "STALE_REFERENCE", stale)
        state0 = settled(space)
        snapshot = call("snapshot", {"space": space})
        revision = snapshot["revision"]
        under_node = find_node(snapshot, "button#under")
        obscured = call("touch", {"space": space, "gesture": {
            "kind": "tap", "ref": under_node["ref"], "revision": revision}}, ok=False)
        after = settled(space)
        obscured_by = obscured.get("obscuredBy") or (obscured.get("details") or {}).get("obscuredBy") or {}
        check("covered ref -> TARGET_OBSCURED naming the overlay",
              obscured["code"] == "TARGET_OBSCURED" and obscured_by.get("path") == "div#veil", obscured)
        check("obscured tap sends no touch input",
              count(after, "touchstart") == count(state0, "touchstart")
              and count(after, "pointerdown") == count(state0, "pointerdown"), after["st"])

        # ---- validation and limits
        outside = call("touch", {"space": space, "gesture": {"kind": "tap", "x": 800, "y": 10}}, ok=False)
        check("point outside the viewport -> OUT_OF_VIEWPORT", outside["code"] == "OUT_OF_VIEWPORT", outside)
        finger_out = call("touch", {"space": space, "gesture": {
            "kind": "pinch", "x": 100, "y": 300, "startDistance": 50, "endDistance": 400}}, ok=False)
        check("pinch finger leaving the viewport -> OUT_OF_VIEWPORT", finger_out["code"] == "OUT_OF_VIEWPORT", finger_out)
        bad_steps = call("touch", {"space": space, "gesture": {
            "kind": "swipe", "from": {"x": 1, "y": 1}, "to": {"x": 2, "y": 2}, "steps": 101}}, ok=False)
        bad_hold = call("touch", {"space": space, "gesture": {"kind": "longPress", "x": 1, "y": 1, "ms": 0}}, ok=False)
        check("steps and duration limits -> INVALID_ARGUMENT",
              bad_steps["code"] == "INVALID_ARGUMENT" and bad_hold["code"] == "INVALID_ARGUMENT",
              {"steps": bad_steps, "hold": bad_hold})
        check("rejected gestures send no touch input",
              count(settled(space), "touchstart") == count(after, "touchstart"))

        # ---- act and plan
        state0 = settled(space)
        acted = call("act", {"space": space, "action": {"kind": "touch", "gesture": {"kind": "tap", "x": 100, "y": 60}}})
        check("act accepts a touch gesture",
              acted["action"]["kind"] == "touch"
              and acted["action"]["result"]["target"]["path"] == "div#pad"
              and acted["wait"]["matched"] is True, acted)
        fresh_ref = find_node(call("snapshot", {"space": space}), "button#refbtn")["ref"]
        planned = call("plan", {"space": space, "variables": {"btn": fresh_ref}, "steps": [
            {"op": "touch", "gesture": {"kind": "tap", "ref": "${btn}"}},
            {"op": "wait", "condition": {"kind": "load"}},
        ]})
        after = settled(space)
        check("plan runs a touch step with a ref variable",
              all(step["ok"] for step in planned["steps"]) and len(planned["steps"]) == 2
              and count(after, "click@pad") == count(state0, "click@pad") + 1
              and count(after, "click@refbtn") == count(state0, "click@refbtn") + 1, planned)

        # ---- emulation on
        call("emulation", {"space": space, "touch": True})
        open_page(space)
        state0 = settled(space)
        check("emulation on: touch feature detection is on",
              state0["ot"] is True and state0["mtp"] > 0, state0)
        tap_on = call("touch", {"space": space, "gesture": {"kind": "tap", "x": 100, "y": 60}})
        after = settled(space)
        check("emulation on: tap delivers the same touch/pointer/click events",
              tap_on["touchEmulation"] is True
              and count(after, "touchstart@pad") == 1 and count(after, "touchend@pad") == 1
              and count(after, "click@pad") == 1 and after["st"]["pt"].get("pointerdown") == "touch", after["st"])

        call("shutdown")
        app.wait(timeout=20)
        check("clean shutdown", app.returncode == 0, app.returncode)
        app = None
    finally:
        terminate(app, "nautaz")
        server.shutdown()
        server.server_close()
        for pid_file in session.glob("*.pid"):
            pid_file.unlink()

    failed = [name for name, ok in results if not ok]
    print(f"\n{len(results) - len(failed)}/{len(results)} checks passed")
    if failed:
        print("evidence kept at", session)
        sys.exit(1)
    print("PASS F23 touch")
    shutil.rmtree(session, ignore_errors=True)
    sys.exit(0)


if __name__ == "__main__":
    main()
