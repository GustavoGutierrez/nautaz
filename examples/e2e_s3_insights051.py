#!/usr/bin/env python3
"""Spec 051 E2E: insights, errors with source maps and heap snapshots (real CEF, headless,
local fixtures, no external network).

  N1  capabilities: insights, heap (policy deny by default), console stacks/source maps.
  N2  metrics attribution (I01): the LCP is the hero image, its four phases add up to the
      LCP (± 1 ms) and the load time dominates.
  N3  insights on a slow page (I04): lcpBreakdown, renderBlocking (CSS before FCP),
      imageDelivery (image larger than its box), cacheHeaders; the page fixed → `fixed`.
  N4  CLS (I02): the banner that pushes the content names `#content`; reserved → `fixed`.
  N5  INP (I03): a slow click handler gives INP with its target and processing dominant;
      with a trace, longTaskAttribution names its script; quick handler → `fixed`.
  N6  crux:true (I05): the field block from the mock endpoint next to the lab values; a
      daemon without the key answers CRUX_NO_API_KEY in that block and keeps the rest.
  N7  errors (E01–E03): uncaught exception with three frames resolved to `cart/total.ts`
      with a snippet; unhandled rejection; missing map → notFound; map on another origin →
      crossOrigin; map and source in a local folder (`console {sourceMaps:{dir}}`); the
      stack reaches the evidence timeline.
  N8  heap (H01, H02, H04): POLICY_DENY by default; snapshot 0600 that opens as a heap
      snapshot; a leak of `Listener` objects and detached nodes is the top growth; the
      fixed page shows none; a secret typed with `fill` is in no response; D3 timings.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s3_insights051.py $PWD/target/debug/nautaz
"""
import argparse
import http.server
import json
import os
import pathlib
import random
import shutil
import stat
import struct
import sys
import tempfile
import threading
import time
import zlib

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from e2e_s3_canopy import App, Results, code, navigate, ok, result  # noqa: E402

ROOT = pathlib.Path(__file__).resolve().parent.parent
SPEC051 = ROOT / "crates/nautaz-protocol/tests/fixtures/spec051"
SECRET = "Heap-S3cret-7731"
FIX = {"perf": False, "cls": False, "inp": False, "leak": False}


def png(width, height, noise):
    """An RGB PNG; with `noise` it does not compress (a heavy image)."""
    rng = random.Random(51)
    rows = []
    for y in range(height):
        if noise:
            rows.append(b"\x00" + bytes(rng.getrandbits(8) for _ in range(width * 3)))
        else:
            rows.append(b"\x00" + bytes([40, 110, 122]) * width)
    raw = b"".join(rows)

    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)

    header = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(raw, 1)) + chunk(b"IEND", b"")


HEAVY = png(1000, 750, True)
LIGHT = png(300, 225, False)

PERF_SLOW = """<!doctype html><html lang=en><head><meta charset=utf-8><title>perf</title>
<link rel=stylesheet href="/slow.css"></head><body>
<h1>Shop</h1><img id=hero alt="Hero banner" src="/img/hero.png" width=300 height=225>
<p>Copy text.</p></body></html>"""
PERF_FIXED = """<!doctype html><html lang=en><head><meta charset=utf-8><title>perf</title>
<style>body{font:15px Arial}</style></head><body>
<h1>Shop</h1><img id=hero alt="Hero banner" src="/img/hero.png" width=300 height=225>
<p>Copy text.</p></body></html>"""
SLOW_CSS = "body{font:15px Arial;color:#172a30}"

CLS_PAGE = """<!doctype html><html lang=en><head><meta charset=utf-8><title>cls</title>
<style>body{margin:0;font:15px Arial} #slot{%s} .banner{height:160px;background:#e7eef0}
#content{height:560px;background:#f6f8f9;border:1px solid #c9d4d8}</style></head><body>
<div id=slot></div><div id=content><h1>Article</h1><p>Body text of the article.</p></div>
<script>setTimeout(() => { const b = document.createElement('div'); b.className = 'banner';
b.textContent = 'Sale!'; document.getElementById('slot').appendChild(b); }, 400);</script>
</body></html>"""

INP_PAGE = """<!doctype html><html lang=en><head><meta charset=utf-8><title>inp</title>
<style>button{position:absolute;left:40px;top:40px;width:160px;height:48px}</style></head><body>
<button id=slow>Add to cart</button><p id=out></p><script src="/inp.js"></script></body></html>"""
INP_SLOW = """document.getElementById('slow').addEventListener('click', function onAddToCart() {
  const end = performance.now() + 320; let n = 0; while (performance.now() < end) n++;
  document.getElementById('out').textContent = 'added ' + n;
});"""
INP_FIXED = """document.getElementById('slow').addEventListener('click', function onAddToCart() {
  document.getElementById('out').textContent = 'added';
});"""

ERR_PAGE = """<!doctype html><html lang=en><head><meta charset=utf-8><title>err</title></head><body>
<input id=card type=password><button id=go>Go</button>
<script src="/static/app.min.js"></script><script src="/static/nomap.min.js"></script>
<script src="/static/xo.min.js"></script><script src="/static/local.min.js"></script>
<script>
function checkout() { return t([{price: 2}, {}]); }
window.addEventListener('unhandledrejection', (e) => { if (String(e.reason).includes('quietly')) e.preventDefault(); });
document.getElementById('go').addEventListener('click', () => {
  setTimeout(checkout, 0);
  setTimeout(() => a([{}]), 10);
  setTimeout(() => c([{}]), 20);
  setTimeout(() => f([{}]), 30);
  setTimeout(() => { Promise.reject(new Error('payment declined')); }, 40);
  setTimeout(() => { Promise.reject(new Error('handled quietly')); }, 50);
});
</script></body></html>"""
APP_MIN = (SPEC051 / "app.min.js").read_text()


def renamed(outer, inner, mapping):
    """The fixture bundle with its two functions renamed to other single letters (every
    column stays where the map expects it) and its own sourceMappingURL."""
    body = APP_MIN.split("\n//#")[0]
    body = body.replace("function t(", f"function {outer}(").replace("p(", f"{inner}(")
    return body + f"\n//# sourceMappingURL={mapping}\n"


LEAK_PAGE = """<!doctype html><html lang=en><head><meta charset=utf-8><title>leak</title></head><body>
<input id=pin type=password><button id=leak>Open panel</button><div id=host></div>
<script>
class Listener {
  constructor(i) { this.id = i; this.kind = 'cart'; this.a = i; this.b = i; this.c = i; this.d = i; this.e = i; this.f = i; this.g = i; this.h = i; }
}
window.__registry = [];
document.getElementById('leak').addEventListener('click', () => {
  const host = document.getElementById('host');
  const kept = [];
  for (let i = 0; i < 300; i++) { const d = document.createElement('div'); d.className = 'row'; host.appendChild(d); kept.push(d); }
  host.textContent = '';
  const listeners = [];
  for (let i = 0; i < 6000; i++) listeners.push(new Listener(i));
  if (%s) { window.__registry.push({ kept, listeners }); }
});
</script></body></html>"""

BIG_HEAP = """<!doctype html><html><head><meta charset=utf-8><title>big</title></head><body><script>
class Record { constructor(i) { this.i = i; this.name = 'record-' + i; this.tags = [i, i + 1]; } }
window.__big = [];
for (let i = 0; i < %d; i++) window.__big.push(new Record(i));
</script></body></html>"""


def serve(state):
    class Handler(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            path = self.path.split("?")[0]
            headers = {}
            delay = 0
            if path == "/perf":
                body, kind = (PERF_FIXED if FIX["perf"] else PERF_SLOW), "text/html; charset=utf-8"
            elif path == "/slow.css":
                body, kind, delay = SLOW_CSS, "text/css", 0.4
            elif path == "/img/hero.png":
                if FIX["perf"]:
                    body = LIGHT
                    headers["Cache-Control"] = "public, max-age=31536000, immutable"
                else:
                    body, delay = HEAVY, 2.7
                kind = "image/png"
            elif path == "/cls":
                body = CLS_PAGE % ("min-height:160px" if FIX["cls"] else "")
                kind = "text/html; charset=utf-8"
            elif path == "/inp":
                body, kind = INP_PAGE, "text/html; charset=utf-8"
            elif path == "/inp.js":
                body, kind = (INP_FIXED if FIX["inp"] else INP_SLOW), "text/javascript"
            elif path == "/err":
                body, kind = ERR_PAGE, "text/html; charset=utf-8"
            elif path == "/static/app.min.js":
                body, kind = APP_MIN, "text/javascript"
            elif path == "/static/app.min.js.map":
                body, kind = (SPEC051 / "app.min.js.map").read_text(), "application/json"
            elif path == "/static/nomap.min.js":
                body, kind = renamed("a", "b", "missing.js.map"), "text/javascript"
            elif path == "/static/xo.min.js":
                body = renamed("c", "d", f"http://localhost:{state['port']}/static/app.min.js.map")
                kind = "text/javascript"
            elif path == "/static/local.min.js":
                body, kind = renamed("f", "g", "local.min.js.map"), "text/javascript"
            elif path == "/leak":
                body, kind = LEAK_PAGE % ("false" if FIX["leak"] else "true"), "text/html; charset=utf-8"
            elif path == "/big":
                body, kind = BIG_HEAP % state.get("big", 300000), "text/html; charset=utf-8"
            else:
                self.send_response(404)
                self.end_headers()
                return
            if delay:
                time.sleep(delay)
            if isinstance(body, str):
                body = body.encode()
            self.send_response(200)
            self.send_header("Content-Type", kind)
            self.send_header("Content-Length", str(len(body)))
            for key, value in headers.items():
                self.send_header(key, value)
            self.end_headers()
            self.wfile.write(body)

        def do_POST(self):  # the CrUX mock (NAUTAZ_CRUX_URL)
            length = int(self.headers.get("Content-Length", "0"))
            request = json.loads(self.rfile.read(length) or b"{}")
            state["crux"].append(request)
            metric = {"percentiles": {"p75": 2100},
                      "histogram": [{"start": 0, "end": 2500, "density": 0.8},
                                    {"start": 2500, "end": 4000, "density": 0.2}]}
            reply = {"record": {"key": {"url": request.get("url")},
                                "metrics": {"largest_contentful_paint": metric},
                                "collectionPeriod": {"firstDate": {"year": 2026, "month": 11, "day": 1},
                                                     "lastDate": {"year": 2026, "month": 11, "day": 28}}}}
            body = json.dumps(reply).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def log_message(self, *_):
            pass

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    state["port"] = server.server_address[1]
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server


class Recorder:
    """Every daemon answer, to look for the secret afterwards."""

    def __init__(self, app):
        self.app = app
        self.seen = []

    def raw(self, method, params=None, timeout=60):
        reply = self.app.raw(method, params, timeout)
        self.seen.append(json.dumps(reply))
        return reply

    def call(self, method, params=None, timeout=60):
        reply = self.raw(method, params, timeout)
        assert reply["ok"], (method, params, reply)
        return reply["result"]


def finding_rules(report):
    return sorted({f["rule"] for f in report.get("findings", [])})


def by_rule(report, rule):
    return [f for f in report.get("findings", []) if f["rule"] == rule]


def ref_of(app, space, selector):
    return app.call("find", {"space": space, "locator": {"selector": selector}})["matches"][0]["ref"]


def open_space(app, url, viewport=(1280, 800)):
    space = app.call("space.create", {"viewport": {"width": viewport[0], "height": viewport[1]}})["space"]
    navigate(app, space, url)
    return space


def checks(app, base, r, work, state):
    a = Recorder(app)
    caps = a.call("capabilities")
    r.check("N1 capabilities list insights and heap",
            "insights" in caps["commands"] and "heap" in caps["commands"], caps["commands"])
    r.check("N1 insights rules, heap policy deny by default, console source maps",
            len(caps["insights"]["rules"]) == 8 and caps["heap"]["policy"]["default"] == "deny"
            and caps["heap"]["policy"]["mcp"] is False
            and caps["console"]["sourceMaps"]["originalSourcesFetched"] is False,
            {k: caps.get(k) for k in ("insights", "heap", "console")})

    # ---- N2/N3: LCP, render-blocking CSS, oversized image, cache headers ----
    space = open_space(a, f"{base}/perf")
    time.sleep(0.5)
    metrics = a.call("metrics", {"space": space, "scope": "page"})
    lcp = metrics["attribution"]["lcp"]
    phases = lcp.get("phases", {})
    total = sum(phases.values()) if phases else -1
    r.check("N2 metrics attribution: LCP is the hero image",
            lcp.get("available") and (lcp.get("element") or {}).get("selector") == "#hero"
            and "hero.png" in (lcp.get("url") or "") and lcp.get("kind") == "image", lcp)
    r.check("N2 the four LCP phases add up to the LCP (± 1 ms), load time dominates",
            abs(total - lcp.get("lcpMs", 0)) <= 1.0 and lcp.get("dominantPhase") == "loadTime"
            and lcp.get("lcpMs", 0) > 2500, lcp)
    r.check("N2 metrics keeps its fields; INP still unavailable without interaction",
            any(m["name"] == "lcp" and m["available"] for m in metrics["metrics"])
            and any(m["name"] == "inp" and not m["available"] and m["reason"] == "no interaction"
                    for m in metrics["metrics"]), metrics["metrics"])
    slow = a.call("insights", {"space": space, "save": "perf-before"})
    rules = finding_rules(slow)
    r.check("N3 insights: lcpBreakdown, renderBlocking, imageDelivery, cacheHeaders",
            {"lcpBreakdown", "renderBlocking", "imageDelivery", "cacheHeaders"} <= set(rules), rules)
    blocking = by_rule(slow, "renderBlocking")
    r.check("N3 renderBlocking is the stylesheet, with savings measured before FCP",
            blocking and blocking[0]["evidence"]["url"].endswith("/slow.css")
            and blocking[0].get("estimatedSavingsMs", 0) > 0, blocking)
    image = by_rule(slow, "imageDelivery")
    r.check("N3 imageDelivery names the image element and the wasted bytes",
            image and (image[0].get("element") or {}).get("selector") == "#hero"
            and image[0].get("estimatedSavingsBytes", 0) > 100000, image)
    breakdown = by_rule(slow, "lcpBreakdown")
    r.check("N3 lcpBreakdown has no invented savings, a hint and the element",
            breakdown and "estimatedSavingsMs" not in breakdown[0] and breakdown[0]["hint"]
            and (breakdown[0].get("element") or {}).get("selector") == "#hero", breakdown)
    coverage = {c["rule"]: c["status"] for c in slow["coverage"]}
    r.check("N3 coverage names every rule; no trace → longTaskAttribution noData",
            len(coverage) == 8 and coverage.get("longTaskAttribution") == "noData"
            and slow.get("saved") == "perf-before" and slow.get("lab") is True, slow["coverage"])
    FIX["perf"] = True
    navigate(a, space, f"{base}/perf?v=2")
    time.sleep(0.5)
    fixed = a.call("insights", {"space": space, "against": "perf-before"})
    r.check("N3 fixed page: against → fixed, nothing new", fixed["against"]["verdict"] == "fixed"
            and not fixed["against"]["new"] and len(fixed["against"]["fixed"]) >= 4,
            {"verdict": fixed["against"], "rules": finding_rules(fixed)})
    missing = a.raw("insights", {"space": space, "against": "nope"})
    r.check("N3 against an unknown name → INSIGHTS_NOT_FOUND", code(missing) == "INSIGHTS_NOT_FOUND", missing)

    # ---- N6: crux ----
    with_crux = a.call("insights", {"space": space, "crux": True, "formFactor": "DESKTOP"})
    block = with_crux.get("crux", {})
    lcp_row = next((v for v in block.get("vitals", []) if v["vital"] == "lcp"), {})
    r.check("N6 crux:true adds the field block (mock) next to the lab value",
            block.get("available") and block.get("kind") == "field"
            and lcp_row.get("field", {}).get("p75") == 2100 and lcp_row.get("lab", {}).get("value") is not None
            and with_crux.get("lab") is True and "findings" in with_crux
            and state["crux"] and state["crux"][-1].get("formFactor") == "DESKTOP", block)
    a.call("space.close", {"space": space})

    # ---- N4: CLS ----
    space = open_space(a, f"{base}/cls")
    time.sleep(1.0)
    cls = a.call("insights", {"space": space, "save": "cls-before"})
    culprits = by_rule(cls, "clsCulprits")
    r.check("N4 clsCulprits names #content (the pushed container)",
            any((f.get("element") or {}).get("selector") == "#content" for f in culprits),
            {"culprits": culprits, "cls": cls["attribution"]["cls"]})
    metrics = a.call("metrics", {"space": space, "scope": "page"})
    elements = metrics["attribution"]["cls"]["elements"]
    r.check("N4 metrics attribution lists the shifted element with a ref",
            elements and elements[0]["element"].get("ref") and metrics["attribution"]["cls"]["value"] > 0.05,
            metrics["attribution"]["cls"])
    FIX["cls"] = True
    navigate(a, space, f"{base}/cls?v=2")
    time.sleep(1.0)
    cls_fixed = a.call("insights", {"space": space, "against": "cls-before", "rules": ["clsCulprits"]})
    r.check("N4 reserved space: against → fixed", cls_fixed["against"]["verdict"] == "fixed",
            cls_fixed["against"])
    a.call("space.close", {"space": space})

    # ---- N5: INP and long tasks ----
    space = open_space(a, f"{base}/inp")
    a.call("metrics", {"space": space, "scope": "page"})  # installs the session observer
    a.call("click", {"space": space, "x": 120, "y": 64})
    time.sleep(0.6)
    metrics = a.call("metrics", {"space": space, "scope": "page"})
    inp = metrics["attribution"]["inp"]
    inp_metric = next(m for m in metrics["metrics"] if m["name"] == "inp")
    r.check("N5 INP: the slow click, its target and processing dominant",
            inp.get("available") and inp.get("valueMs", 0) >= 300 and inp.get("event") in ("click", "pointerup", "pointerdown", "mousedown", "mouseup")
            and (inp.get("target") or {}).get("selector") == "#slow" and inp.get("dominantPhase") == "processing",
            inp)
    r.check("N5 metrics inp is now a number", inp_metric["available"] and inp_metric["value"] >= 300, inp_metric)
    a.call("trace", {"space": space, "action": "start"})
    a.call("click", {"space": space, "x": 120, "y": 64})
    time.sleep(0.6)
    trace = a.call("trace", {"space": space, "action": "stop"}, timeout=90)
    tasks = by_rule(a.call("insights", {"space": space, "save": "inp-before"}), "longTaskAttribution")
    r.check("N5 longTaskAttribution from the trace names the handler's script",
            tasks and any((f["evidence"].get("url") or "").endswith("/inp.js") and f["evidence"]["longestMs"] >= 300
                          for f in tasks),
            {"tasks": tasks, "trace": trace.get("summary", {}).get("longTasks")})
    FIX["inp"] = True
    navigate(a, space, f"{base}/inp?v=2")
    a.call("trace", {"space": space, "action": "start"})
    a.call("click", {"space": space, "x": 120, "y": 64})
    time.sleep(0.6)
    a.call("trace", {"space": space, "action": "stop"}, timeout=90)
    inp_fixed = a.call("insights", {"space": space, "against": "inp-before", "rules": ["longTaskAttribution"]})
    r.check("N5 quick handler: against → fixed", inp_fixed["against"]["verdict"] == "fixed"
            and inp_fixed["traced"] is True, inp_fixed["against"])
    a.call("space.close", {"space": space})

    # ---- N7: errors with source maps ----
    maps = work / "maps"
    (maps / "cart").mkdir(parents=True, exist_ok=True)
    shutil.copy(SPEC051 / "app.nocontent.js.map", maps / "local.min.js.map")
    shutil.copy(SPEC051 / "total.ts", maps / "cart" / "total.ts")
    space = open_space(a, f"{base}/err")
    a.call("evidence", {"space": space, "action": "start"})
    a.call("fill", {"space": space, "ref": ref_of(a, space, "#card"), "text": SECRET})
    a.call("click", {"space": space, "ref": ref_of(a, space, "#go")})
    time.sleep(1.5)
    console = a.call("console", {"space": space, "level": "error"})
    stacks = [m for m in console["records"] if m.get("stack")]
    first = next((m for m in stacks if any(f["function"] == "checkout" for f in m["stack"]["frames"])), None)
    frames = first["stack"]["frames"] if first else []
    r.check("E1 uncaught exception: three frames p → t → checkout",
            len(frames) >= 3 and [f["function"] for f in frames[:3]] == ["p", "t", "checkout"], console["records"])
    top = frames[0] if frames else {}
    original = top.get("original") or {}
    r.check("E2 the minified frame resolves to cart/total.ts line 9 with a snippet",
            original.get("source", "").endswith("cart/total.ts") and original.get("line") == 9
            and (original.get("snippet") or {}).get("highlight") == 9, top)
    r.check("E1 frames carry url, line and column; the inline caller has no map (notFound)",
            top.get("line") == 1 and top.get("column", 0) > 1 and top.get("url", "").endswith("/static/app.min.js")
            and frames[2].get("unresolved") == "notFound", frames)
    rejection = next((m for m in stacks if m["stack"]["kind"] == "unhandledRejection"), None)
    r.check("E1 unhandled rejection with its stack", rejection is not None
            and "payment declined" in rejection["stack"]["message"]
            and rejection["stack"]["frames"] and rejection["stack"]["frames"][0]["url"].endswith("/err"), stacks)
    def from_script(records, name):
        return next((m for m in records if m.get("stack") and m["stack"]["frames"]
                     and m["stack"]["frames"][0]["url"].endswith(name)), None)

    nomap = from_script(stacks, "/nomap.min.js")
    xo = from_script(stacks, "/xo.min.js")
    local = from_script(stacks, "/local.min.js")
    r.check("E2 map missing on the server → notFound",
            nomap and nomap["stack"]["frames"][0].get("unresolved") == "notFound", nomap)
    r.check("E2 map on another origin → crossOrigin",
            xo and xo["stack"]["frames"][0].get("unresolved") == "crossOrigin", xo)
    r.check("E2 local map not given yet → notFound",
            local and local["stack"]["frames"][0].get("unresolved") == "notFound", local)
    with_dir = a.call("console", {"space": space, "level": "error", "sourceMaps": {"dir": str(maps)}})
    local = from_script(with_dir["records"], "/local.min.js") or {}
    local_top = (local.get("stack") or {"frames": [{}]})["frames"][0]
    snippet = (local_top.get("original") or {}).get("snippet") or {}
    r.check("E3 local folder: map and original source read from disk, snippet ±3 lines",
            (local_top.get("original") or {}).get("source", "").endswith("cart/total.ts")
            and snippet.get("highlight") == 9 and any("no price" in line for line in snippet.get("lines", [])),
            local_top)
    time.sleep(2.2)  # past the pairing window: a handled rejection leaves nothing
    quiet = a.call("console", {"space": space})
    r.check("E1 a rejection the page handled (preventDefault) is not reported",
            not any("quietly" in json.dumps(m) for m in quiet["records"]), quiet["records"][-3:])
    bad_dir = a.raw("console", {"space": space, "sourceMaps": {"dir": "relative/maps"}})
    r.check("E2 sourceMaps.dir must be absolute", code(bad_dir) == "INVALID_ARGUMENT", bad_dir)
    export = a.call("evidence", {"space": space, "action": "export"}, timeout=90)
    timeline = json.loads((pathlib.Path(export["dir"]) / "timeline.json").read_text()) if export.get("dir") else {}
    console_entries = [e for e in timeline.get("entries", []) if e.get("kind") == "console"]
    r.check("E1 the evidence timeline keeps the stack (resolved, redacted)",
            any(any(f.get("original") for f in (e.get("data") or {}).get("stack", {}).get("frames", []))
                for e in console_entries)
            and all(SECRET not in json.dumps(e) for e in console_entries),
            {"export": export.get("dir"), "console": console_entries[:2]})
    a.call("space.close", {"space": space})

    # ---- N8: heap snapshots ----
    space = open_space(a, f"{base}/leak")
    denied = a.raw("heap", {"space": space, "action": "snapshot"})
    r.check("H4 heap snapshot is denied by default (POLICY_DENY)", code(denied) == "POLICY_DENY", denied)
    a.call("policy", {"space": space, "heap": "allow"})
    a.call("fill", {"space": space, "ref": ref_of(a, space, "#pin"), "text": SECRET})
    before = a.call("heap", {"space": space, "action": "snapshot", "name": "before"}, timeout=200)
    path = pathlib.Path(before["path"])
    mode = stat.S_IMODE(path.stat().st_mode) if path.exists() else None
    head = path.read_bytes()[:40] if path.exists() else b""
    r.check("H1 snapshot written 0600 as a .heapsnapshot DevTools can load",
            mode == 0o600 and path.suffix == ".heapsnapshot" and head.startswith(b'{"snapshot":')
            and before["bytes"] == path.stat().st_size, {"mode": oct(mode or 0), "head": head})
    summary = before["summary"]
    r.check("H1 summary: sizes, node count, constructors, detached, no retainers",
            summary["nodeCount"] > 1000 and summary["reachableSize"] > 0 and summary["constructors"]
            and "detached" in summary and summary["retainers"]["available"] is False, summary.get("constructors", [])[:5])
    a.call("click", {"space": space, "ref": ref_of(a, space, "#leak")})
    time.sleep(0.3)
    after = a.call("heap", {"space": space, "action": "snapshot", "name": "after"}, timeout=200)
    compare = a.call("heap", {"space": space, "action": "compare", "before": "before", "after": "after"})
    growth = compare["comparison"]["growth"]
    r.check("H2 compare: Listener is the constructor that grew the most (bytes)",
            growth and growth[0]["name"] == "Listener"
            and next(g for g in growth if g["name"] == "Listener")["objects"] >= 6000, growth[:5])
    r.check("H2 compare: new detached DOM nodes",
            compare["comparison"]["newDetached"]["count"] >= 300, compare["comparison"]["newDetached"])
    listing = a.call("heap", {"space": space, "action": "list"})
    r.check("H1 list keeps both snapshots by name",
            [s["name"] for s in listing["snapshots"]] == ["before", "after"], listing)
    unknown = a.raw("heap", {"space": space, "action": "compare", "before": "before", "after": "nope"})
    r.check("H2 compare with an unknown name → HEAP_NOT_FOUND", code(unknown) == "HEAP_NOT_FOUND", unknown)
    a.call("space.close", {"space": space})
    FIX["leak"] = True
    space = open_space(a, f"{base}/leak")
    a.call("policy", {"space": space, "heap": "allow"})
    a.call("heap", {"space": space, "action": "snapshot", "name": "fixed-before"}, timeout=200)
    a.call("click", {"space": space, "ref": ref_of(a, space, "#leak")})
    time.sleep(0.3)
    a.call("heap", {"space": space, "action": "snapshot", "name": "fixed-after"}, timeout=200)
    fixed = a.call("heap", {"space": space, "action": "compare", "before": "fixed-before", "after": "fixed-after"})
    leaked = next((g for g in fixed["comparison"]["growth"] if g["name"] == "Listener"), {"objects": 0})
    r.check("H2 fixed page: no Listener growth, no new detached nodes",
            leaked["objects"] < 100 and fixed["comparison"]["newDetached"]["count"] < 50,
            {"listener": leaked, "detached": fixed["comparison"]["newDetached"]})
    leaks = [text for text in a.seen if SECRET in text]
    r.check("H4 the secret typed with fill is in no response (heap, console, insights…)", not leaks,
            leaks[:1])
    a.call("space.close", {"space": space})

    # ---- D3: a large heap ----
    state["big"] = 600000
    space = open_space(a, f"{base}/big")
    a.call("policy", {"space": space, "heap": "allow"})
    big = a.call("heap", {"space": space, "action": "snapshot", "name": "big"}, timeout=300)
    print(f"D3 big heap: {big['bytes'] / 1e6:.1f} MB, nodes {big['summary']['nodeCount']}, "
          f"capture {big['captureMs']} ms, summary {big['summaryMs']} ms; "
          f"small: {before['bytes'] / 1e6:.2f} MB capture {before['captureMs']} ms summary {before['summaryMs']} ms",
          flush=True)
    r.check("D3 a large snapshot is summarized",
            big["summary"]["constructors"] and any(c["name"] == "Record" for c in big["summary"]["constructors"]),
            big["summary"]["constructors"][:3])
    a.call("space.close", {"space": space})


def no_key(binary, base, r, work):
    """I05: without the key the crux block carries the error and the rest stays."""
    sub = work / "nokey"
    sub.mkdir(mode=0o700)
    env = dict(os.environ, LD_LIBRARY_PATH=str(pathlib.Path(binary).parent),
               NAUTAZ_ARTIFACTS=str(sub / "artifacts"), NAUTAZ_CONFIG_DIR=str(sub / "config"))
    env.pop("NAUTAZ_CRUX_API_KEY", None)
    env["NAUTAZ_CRUX_URL"] = base + "/crux"
    app = App(binary, sub, env)
    try:
        if not r.check("N6 second daemon ready", app.wait_ready()):
            return
        space = open_space(app, f"{base}/cls")
        report = app.call("insights", {"space": space, "crux": True})
        block = report.get("crux", {})
        r.check("N6 without key: CRUX_NO_API_KEY in the crux block, findings kept",
                block.get("available") is False and block.get("error", {}).get("code") == "CRUX_NO_API_KEY"
                and "findings" in report and "coverage" in report, block)
    finally:
        app.stop()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    options = parser.parse_args()
    binary = str(pathlib.Path(options.binary).resolve())
    work = pathlib.Path(tempfile.mkdtemp(prefix="nautaz-e2e-insights-", dir=os.environ.get("TMPDIR")))
    state = {"crux": []}
    server = serve(state)
    base = f"http://127.0.0.1:{state['port']}"
    env = dict(os.environ, LD_LIBRARY_PATH=str(pathlib.Path(binary).parent), NAUTAZ_ARTIFACTS=str(work / "artifacts"),
               NAUTAZ_CONFIG_DIR=str(work / "config"), NAUTAZ_CRUX_URL=base + "/crux",
               NAUTAZ_CRUX_API_KEY="e2e-test-key")
    r = Results()
    app = App(binary, work, env)
    try:
        if not r.check("N0 nautaz ready", app.wait_ready()):
            return 1
        checks(app, base, r, work, state)
    finally:
        app.stop()
    try:
        no_key(binary, base, r, work)
    finally:
        server.shutdown()
    print(f"\n{r.passed} PASS / {r.failed} FAIL", flush=True)
    if r.failed == 0:
        shutil.rmtree(work, ignore_errors=True)
    else:
        print(f"work dir kept: {work}", flush=True)
    return 0 if r.failed == 0 else 1


if __name__ == "__main__":
    raise SystemExit(main())
