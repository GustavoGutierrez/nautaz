#!/usr/bin/env python3
"""Spec 005 control gaps closed after the S2 audit, with real CEF and local fixtures.

- B05 `wait networkQuiet`: no request started/answered/finished for `idleMs`, with at most
  `maxInflight` requests waiting for response headers. Checked against a slow fetch, a
  hanging long-poll (tolerated only through an explicit `maxInflight`), `act` and `plan`.
- B06/F23 scroll-into-view: a ref outside the viewport is scrolled to the centre before the
  click/hover instead of failing with "Point outside viewport".
- Ref click after scroll-into-view waits for frames painted after the scroll: a row link
  (anchor with a `::before` overlay, last row of a long table) that sits, before the scroll,
  where a cross-origin iframe was must get the click and navigate on the first try (before
  the fix the browser routed the input into the iframe with the pre-scroll frame).
- B16 request ids: two concurrent socket requests with the same id each get their own reply.
- Benchmark findings (docs/benchmarks-s2.md): E1 snapshot marks cut `value`/`name`
  (`valueTruncated`/`valueLength`/`nameTruncated`, `fieldsTruncated`) and `valueMaxChars`
  reads a long value in full; E3 a ref that stays off-viewport after scrolling fails with a
  typed `OUT_OF_VIEWPORT`; E4 `wait load` + immediate `screenshot` never gets `NO_FRAME`.

Effects are verified from the fixture (`/report`) and the page, not inferred from the reply.
Runs on the existing display with `serve` (no window); never pass --xephyr.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  export DISPLAY=${DISPLAY:-:1}
  python3 examples/e2e_s2_gaps005.py $PWD/target/debug/nautaz
"""
import json
import socket
import threading
import time

from gate_common import Daemon, Fixture, find_node, run_gate, wait_until

NET = """<!doctype html><meta charset="utf-8"><title>Net</title>
<p id="state">idle</p><button id="go" style="position:absolute;left:20px;top:60px;width:160px;height:40px">Load data</button>
<script>
window.addEventListener('load', () => {
  setTimeout(() => {
    fetch('/slow?ms=1200&tag=boot').then(r => r.text()).then(() => {
      document.getElementById('state').textContent = 'fetched';
    });
  }, 100);
});
document.getElementById('go').addEventListener('click', () => {
  fetch('/slow?ms=800&tag=click').then(r => r.text()).then(() => {
    document.getElementById('state').textContent = 'clicked-data';
  });
});
</script>"""

LONGPOLL = """<!doctype html><meta charset="utf-8"><title>LongPoll</title>
<p id="state">polling</p>
<script>fetch('/slow?ms=9000&tag=poll').then(() => {});</script>"""

LONG = """<!doctype html><meta charset="utf-8"><title>Long</title>
<style>body{margin:0;font:18px sans-serif} .b{position:absolute;left:40px;width:160px;height:40px}</style>
<div style="height:3200px"></div>
<button id="near" class="b" style="top:40px">Near</button>
<button id="far" class="b" style="top:2400px">Far</button>
<button id="hov" class="b" style="top:2900px">Hover far</button>
<button id="stuck" style="position:fixed;left:40px;top:900px;width:160px;height:40px">Stuck</button>
<script>
const report = (tag, value) => fetch('/report?tag=' + tag + '&value=' + encodeURIComponent(value));
document.getElementById('near').addEventListener('click', () => report('near', 'clicked'));
document.getElementById('far').addEventListener('click', e => report('far', 'clicked:' + Math.round(window.scrollY)));
document.getElementById('hov').addEventListener('mouseenter', () => report('hov', 'enter'));
</script>"""


LONG_VALUE = "".join(chr(97 + i % 26) for i in range(1200))
FIELDS = f"""<!doctype html><meta charset="utf-8"><title>Fields</title>
<textarea id="area" aria-label="Area" style="width:400px;height:100px">{LONG_VALUE}</textarea>
<button id="wide" aria-label="{'L' * 300}">wide</button>
<input id="pw" type="password" aria-label="Password" value="{'s' * 700}">"""


def rowlink_page(frame_url):
    rows = "".join(
        f"<tr><td class='cell'><a class='ov' href='/dest?i={i}'><h4>Product {i}</h4></a></td><td>$ {i}</td></tr>"
        for i in range(40))
    return f"""<!doctype html><meta charset="utf-8"><title>Rows</title>
<style>html{{scroll-behavior:smooth}} body{{margin:0;font:16px sans-serif}} table{{border-collapse:collapse;width:100%}}
td{{padding:12px;border-bottom:1px solid #ddd}} .cell{{position:relative}} .ov{{text-decoration:none}}
.ov::before{{content:'';position:absolute;inset:0}} h4{{margin:0}}</style>
<iframe src="{frame_url}" style="display:block;width:100%;height:900px;border:0"></iframe>
<table><tbody>{rows}</tbody></table>
<script>document.addEventListener('click', e => fetch('/report?tag=rowclick&value=' + (e.target.closest('a') ? 'a' : e.target.tagName)), true);</script>"""


def dest(_handler, query):
    return 200, {"Content-Type": "text/html; charset=utf-8"}, f"<!doctype html><title>dest {query.get('i')}</title><p>dest"


def slow(_handler, query):
    time.sleep(int(query.get("ms", "500")) / 1000)
    return 200, {"Content-Type": "text/plain", "Cache-Control": "no-store"}, "ok " + query.get("tag", "")


def raw_with_id(socket_path, request_id, method, params, timeout=20):
    request = {"id": request_id, "method": method, "params": params}
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as sock:
        sock.settimeout(timeout)
        sock.connect(str(socket_path))
        sock.sendall((json.dumps(request) + "\n").encode())
        data = b""
        while not data.endswith(b"\n"):
            chunk = sock.recv(65536)
            if not chunk:
                break
            data += chunk
    return json.loads(data.decode())


def ref_of(d, space, name):
    snap = d.call("snapshot", {"space": space, "role": "button", "limit": 20})
    node = find_node(snap, name=name)
    assert node is not None, (name, [n.get("name") for n in snap["nodes"]])
    return node["ref"], snap["revision"]


def body(session, r):
    fx = Fixture({"/net": NET, "/longpoll": LONGPOLL, "/long": LONG, "/slow": slow,
                  "/fields": FIELDS, "/dest": dest})
    frame_base = fx.base.replace("127.0.0.1", "localhost")
    fx.pages["/frame"] = ("<!doctype html><body style='background:#eef'><p>frame</p><script>"
                          "document.addEventListener('click', () => fetch('" + fx.base
                          + "/report?tag=frameclick&value=x', {mode: 'no-cors'}));</script>")
    fx.pages["/rows"] = rowlink_page(frame_base + "/frame")
    d = Daemon(session)
    assert d.ready(), d.stderr_path.read_text()
    try:
        space = d.create_space(800, 600)

        # --- B05 networkQuiet -------------------------------------------------------
        d.goto(space, fx.base + "/net")
        loaded = d.call("wait", {"space": space, "condition": {"kind": "load"}, "timeoutMs": 5000})
        early = d.call("snapshot", {"space": space, "text": "fetched", "limit": 5})
        r.check("B05 load matches before the deferred fetch finishes",
                loaded["matched"] is True and early["count"] == 0, {"wait": loaded, "count": early["count"]})
        started = time.monotonic()
        quiet = d.call("wait", {"space": space, "condition": {"kind": "networkQuiet", "idleMs": 300},
                                "timeoutMs": 8000})
        elapsed = time.monotonic() - started
        r.check("B05 networkQuiet matched with network details",
                quiet["matched"] is True and quiet["kind"] == "networkQuiet"
                and quiet["network"]["inflight"] == 0 and quiet["network"]["idleForMs"] >= 300
                and quiet["network"]["idleMs"] == 300 and quiet["network"]["maxInflight"] == 0, quiet)
        r.check("B05 networkQuiet waited for the slow fetch (>= ~1.2 s)", elapsed >= 1.1, elapsed)
        after = d.call("wait", {"space": space, "condition": {"kind": "text", "text": "fetched"}, "timeoutMs": 300})
        r.check("B05 page already rendered the fetched data when quiet", after["matched"] is True, after)
        r.check("B05 the fixture served the boot fetch", len(fx.hits("/slow")) == 1, fx.hits("/slow"))

        # act + networkQuiet: click starts a fetch; act returns only after it settled.
        ref, revision = ref_of(d, space, "Load data")
        acted = d.call("act", {"space": space, "action": {"kind": "click", "ref": ref, "revision": revision},
                               "wait": {"kind": "networkQuiet", "idleMs": 200}, "timeoutMs": 8000})
        r.check("B05 act click + wait networkQuiet", acted["wait"]["matched"] is True
                and acted["wait"]["kind"] == "networkQuiet", acted.get("wait"))
        data = d.call("wait", {"space": space, "condition": {"kind": "text", "text": "clicked-data"}, "timeoutMs": 300})
        r.check("B05 act returned after the click fetch completed", data["matched"] is True, data)

        # plan step + all(load, networkQuiet)
        plan = d.call("plan", {"space": space, "deadlineMs": 15000, "variables": {"base": fx.base}, "steps": [
            {"op": "navigate", "url": "${base}/net"},
            {"op": "wait", "condition": {"kind": "url", "url": "/net"}},
            {"op": "wait", "condition": {"kind": "all", "conditions": [
                {"kind": "load"}, {"kind": "networkQuiet", "idleMs": 300}]}, "timeoutMs": 8000},
            {"op": "wait", "condition": {"kind": "text", "text": "fetched"}, "timeoutMs": 300},
        ]})
        r.check("B05 plan with all(load, networkQuiet) completes", plan.get("completed") is True,
                plan.get("planError") or plan.get("steps"))

        # Long-poll: never quiet with maxInflight 0; explicit maxInflight 1 tolerates it.
        d.goto(space, fx.base + "/longpoll")
        timeout = d.call("wait", {"space": space, "condition": {"kind": "networkQuiet", "idleMs": 200},
                                  "timeoutMs": 1500}, ok=False)
        r.check("B05 hanging request blocks networkQuiet (WAIT_TIMEOUT)", timeout["code"] == "WAIT_TIMEOUT", timeout)
        tolerant = d.call("wait", {"space": space, "condition": {"kind": "networkQuiet", "idleMs": 200, "maxInflight": 1},
                                   "timeoutMs": 3000})
        r.check("B05 maxInflight 1 tolerates the long-poll",
                tolerant["matched"] is True and tolerant["network"]["inflight"] == 1, tolerant)

        bad = d.call("wait", {"space": space, "condition": {"kind": "networkQuiet", "idleMs": 50}}, ok=False)
        r.check("B05 idleMs below 100 -> INVALID_ARGUMENT", bad["code"] == "INVALID_ARGUMENT", bad)
        bad = d.call("wait", {"space": space, "condition": {"kind": "networkQuiet", "maxInflight": 9}}, ok=False)
        r.check("B05 maxInflight above 8 -> INVALID_ARGUMENT", bad["code"] == "INVALID_ARGUMENT", bad)
        unsupported = d.call("wait", {"space": space, "condition": {"kind": "response"}, "timeoutMs": 300}, ok=False)
        r.check("B05 response condition stays UNSUPPORTED_CONDITION",
                unsupported["code"] == "UNSUPPORTED_CONDITION", unsupported)

        # --- B06/F23 scroll-into-view for refs --------------------------------------
        d.goto(space, fx.base + "/long")
        ref, revision = ref_of(d, space, "Near")
        near = d.call("click", {"space": space, "ref": ref, "revision": revision})
        r.check("F23 visible ref click does not scroll",
                "scrolledIntoView" not in near["target"] and wait_until(lambda: fx.events("near"), 5), near)
        ref, revision = ref_of(d, space, "Far")
        far = d.call("click", {"space": space, "ref": ref, "revision": revision})
        r.check("F23 off-viewport ref click is scrolled into view",
                far.get("accepted") is True and far["target"].get("scrolledIntoView") is True
                and far["target"]["ref"] == ref, far)
        events = wait_until(lambda: fx.events("far"), 5)
        r.check("F23 the far button received the click after scrolling",
                bool(events) and int(events[0].split(":")[1]) > 1500, events)
        metrics = d.call("scrollBy", {"space": space, "dx": 0, "dy": 0})
        r.check("F23 page stays scrolled near the target", metrics["scrollY"] > 1500, metrics)

        d.call("scrollTo", {"space": space, "edge": "top"})
        ref, revision = ref_of(d, space, "Hover far")
        hovered = d.call("hover", {"space": space, "ref": ref, "revision": revision})
        r.check("F23 off-viewport ref hover is scrolled into view",
                hovered["target"].get("scrolledIntoView") is True and wait_until(lambda: fx.events("hov"), 5),
                hovered)

        d.call("scrollTo", {"space": space, "edge": "top"})
        ref, revision = ref_of(d, space, "Far")
        before = len(fx.events("far"))
        acted = d.call("act", {"space": space, "action": {"kind": "click", "ref": ref, "revision": revision},
                               "timeoutMs": 5000})
        r.check("F23 act click by off-viewport ref",
                acted["action"]["result"]["target"].get("scrolledIntoView") is True
                and wait_until(lambda: len(fx.events("far")) > before, 5), acted["action"])

        d.call("scrollTo", {"space": space, "edge": "top"})
        ref, revision = ref_of(d, space, "Stuck")
        stuck = d.call("click", {"space": space, "ref": ref, "revision": revision}, ok=False)
        r.check("E3 ref still off-viewport after scrolling -> OUT_OF_VIEWPORT",
                stuck["code"] == "OUT_OF_VIEWPORT" and stuck.get("viewport") == {"width": 800, "height": 600},
                stuck)
        point = d.call("click", {"space": space, "x": 900, "y": 10}, ok=False)
        r.check("E3 click by point outside the viewport -> OUT_OF_VIEWPORT", point["code"] == "OUT_OF_VIEWPORT", point)

        # --- ref click after scroll-into-view over a (pre-scroll) cross-origin iframe -----
        for attempt in range(3):
            d.goto(space, fx.base + "/rows")
            snap = d.call("snapshot", {"space": space, "limit": 400})
            row = next((n for n in snap["nodes"] if n.get("tag") == "a" and "Product 39" in (n.get("name") or "")), None)
            before = len(fx.hits("/dest"))
            frame_clicks = len(fx.events("frameclick"))
            started = time.monotonic()
            clicked = d.call("click", {"space": space, "ref": row["ref"]})
            took_ms = (time.monotonic() - started) * 1000
            navigated = wait_until(lambda: len(fx.hits("/dest")) > before, 5)
            r.check(f"scrolled row link navigates on the first click (#{attempt + 1})",
                    bool(navigated) and clicked["target"].get("scrolledIntoView") is True
                    and clicked["target"].get("scrollSettled") is True
                    and len(fx.events("frameclick")) == frame_clicks,
                    {"click": clicked, "frameClicks": fx.events("frameclick"), "ms": round(took_ms)})
            print(f"  row click after scroll: {took_ms:.0f} ms, navigated={bool(navigated)}, "
                  f"iframe clicks={len(fx.events('frameclick')) - frame_clicks}", flush=True)

        # --- E1 truncated snapshot fields -------------------------------------------
        d.goto(space, fx.base + "/fields")
        snap = d.call("snapshot", {"space": space, "includeValues": True, "limit": 20})
        area = find_node(snap, tag="textarea") or {}
        wide = find_node(snap, tag="button") or {}
        pw = find_node(snap, tag="input") or {}
        r.check("E1 long value is cut and marked with its full length",
                len(area.get("value", "")) == 500 and area.get("valueTruncated") is True
                and area.get("valueLength") == 1200 and LONG_VALUE.startswith(area.get("value", "-")), area)
        r.check("E1 long name is cut and marked", len(wide.get("name", "")) == 200 and wide.get("nameTruncated") is True,
                wide)
        r.check("E1 redacted value never carries truncation or length",
                pw.get("value") == "[redacted]" and "valueTruncated" not in pw and "valueLength" not in pw, pw)
        r.check("E1 snapshot counts nodes with cut fields", snap.get("fieldsTruncated") == 2, snap.get("fieldsTruncated"))
        full = d.call("snapshot", {"space": space, "scope": "#area", "includeValues": True, "valueMaxChars": 5000,
                                   "limit": 1})
        node = full["nodes"][0] if full["nodes"] else {}
        r.check("E1 valueMaxChars reads the whole value of one node",
                node.get("value") == LONG_VALUE and "valueTruncated" not in node and full["fieldsTruncated"] == 0, node)
        bad = d.call("snapshot", {"space": space, "valueMaxChars": 20001}, ok=False)
        r.check("E1 valueMaxChars above 20000 -> INVALID_ARGUMENT", bad["code"] == "INVALID_ARGUMENT", bad)

        # --- E4 first frame after wait load -----------------------------------------
        no_frame = 0
        for _ in range(8):
            fresh = d.create_space(800, 600)
            d.call("navigate", {"space": fresh, "url": fx.base + "/fields"})
            d.call("wait", {"space": fresh, "condition": {"kind": "load"}, "timeoutMs": 8000})
            ok, shot = d.try_call("screenshot", {"space": fresh})
            no_frame += 0 if ok else 1
            d.call("space.close", {"space": fresh})
        r.check("E4 wait load + immediate screenshot never NO_FRAME (8 fresh spaces)", no_frame == 0, no_frame)

        # --- B16 duplicate request ids over the daemon ------------------------------
        replies = {}

        def slow_wait():
            replies["wait"] = raw_with_id(d.socket_path, "dup", "wait", {
                "space": space, "condition": {"kind": "text", "text": "never-there"}, "timeoutMs": 1200})

        worker = threading.Thread(target=slow_wait)
        worker.start()
        time.sleep(0.2)
        replies["status"] = raw_with_id(d.socket_path, "dup", "status", {"space": space})
        worker.join(10)
        r.check("B16 same id: each connection gets its own reply",
                replies.get("status", {}).get("ok") is True and "phase" in replies["status"]["result"]
                and replies.get("wait", {}).get("ok") is False
                and replies["wait"]["error"]["code"] == "WAIT_TIMEOUT"
                and replies["status"]["id"] == replies["wait"]["id"] == "dup", replies)
    finally:
        d.shutdown()
        fx.close()


if __name__ == "__main__":
    run_gate("gaps005", body)
