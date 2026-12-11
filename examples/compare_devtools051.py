#!/usr/bin/env python3
"""Spec 051: compare Nautaz with Google Chrome's DevTools Protocol on the fixtures of
`e2e_s3_insights051.py` (LCP element, CLS culprits, heap Summary constructors).

Chrome is an independent, installed Google Chrome driven through its own DevTools
Protocol over `--remote-debugging-pipe` (a throwaway profile, `--headless=new`, no helper
scripts injected); none of Nautaz's code runs on that side. The heap is summarized here in Python with the rules of
the DevTools "Summary" view (devtools-frontend `HeapSnapshot.ts`: class name by node
type, nodes with self size 0 left out, count and self size per class), not with Nautaz's
summarizer. Nautaz runs headless (`serve --service`) on the same fixtures.

Checks:
  C1  LCP element: same element (id, tag) and same image URL.
  C2  CLS culprits: the same set of shifted elements; same CLS (± 0.01).
  C3  heap Summary: the page constructors (`Listener`, detached `<div>`) with the same
      count (± 1 %), and the top constructors by self size are the same set.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/compare_devtools051.py $PWD/target/debug/nautaz \
      [--chrome /usr/bin/google-chrome] [--json OUT.json]
"""
import argparse
import http.server
import json
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile
import threading
import time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from e2e_s3_canopy import App, Results  # noqa: E402
import e2e_s3_insights051 as fx  # noqa: E402

TOP = 10  # top constructors by self size compared
JS_TOP = 5  # top JavaScript constructors compared across engines
UA_PAGE = b"<!doctype html><title>ua</title><body><script>document.body.textContent = navigator.userAgent;</script>"


def ua_server():
    class Handler(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            self.send_response(200)
            self.send_header("Content-Type", "text/html")
            self.send_header("Content-Length", str(len(UA_PAGE)))
            self.end_headers()
            self.wfile.write(UA_PAGE)

        def log_message(self, *_):
            pass

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server


# ---- heap: the DevTools "Summary" grouping, computed here ----

def devtools_summary(snapshot):
    """Class name → [count, self size] as the DevTools Summary lists it (all objects).

    devtools-frontend HeapSnapshot.ts: hidden → (system); object/native → node name
    (`<tag attrs>` trimmed to `<tag>`); code → (compiled code); closure → Function;
    regexp → RegExp; any other type → (type). Nodes with self size 0 are skipped.
    """
    meta = snapshot["snapshot"]["meta"]
    fields = meta["node_fields"]
    nf = len(fields)
    f_type, f_name, f_size = fields.index("type"), fields.index("name"), fields.index("self_size")
    f_detached = fields.index("detachedness") if "detachedness" in fields else None
    types = meta["node_types"][f_type]
    strings = snapshot["strings"]
    nodes = snapshot["nodes"]
    out = {}
    detached = {}
    for i in range(0, len(nodes), nf):
        size = nodes[i + f_size]
        if not size:
            continue
        kind = types[nodes[i + f_type]]
        if kind == "synthetic":
            name = "(" + kind + ")"
        elif kind == "hidden":
            name = "(system)"
        elif kind in ("object", "native"):
            name = strings[nodes[i + f_name]]
            if name.startswith("<") and " " in name:
                name = name[: name.index(" ")] + ">"
        elif kind == "code":
            name = "(compiled code)"
        elif kind == "closure":
            name = "Function"
        elif kind == "regexp":
            name = "RegExp"
        else:
            name = "(" + kind + ")"
        row = out.setdefault(name, [0, 0])
        row[0] += 1
        row[1] += size
        if f_detached is not None and nodes[i + f_detached] == 2:
            d = detached.setdefault(name, [0, 0])
            d[0] += 1
            d[1] += size
    return out, detached


def js_constructors(summary, n):
    """Top `n` by self size among the page's own constructors: engine groups such as
    `(string)`, `(compiled code)`, `system / …`, `blink::…` or `V8…` are left out (their
    sizes follow the engine version, not the page)."""
    def own(name):
        return not (name.startswith("(") or name.startswith("system /") or "::" in name
                    or name.startswith("V8") or name.startswith("<") or name.startswith("Detached "))
    return top_by_size({k: v for k, v in summary.items() if own(k)}, n)


def top_by_size(summary, n):
    return [name for name, _ in sorted(summary.items(), key=lambda kv: (-kv[1][1], kv[0]))[:n]]


# ---- Chrome side ----

LCP_JS = """() => new Promise((resolve) => {
  new PerformanceObserver((list) => {
    const e = list.getEntries().at(-1);
    resolve({id: e.element ? e.element.id : null, tag: e.element ? e.element.tagName.toLowerCase() : null,
             url: e.url, startTime: e.startTime});
  }).observe({type: 'largest-contentful-paint', buffered: true});
  setTimeout(() => resolve(null), 3000);
})"""

CLS_JS = """() => new Promise((resolve) => {
  new PerformanceObserver((list) => {
    const per = {}; let cls = 0;
    for (const e of list.getEntries()) {
      if (e.hadRecentInput) continue;
      cls += e.value;
      for (const s of e.sources || []) {
        const n = s.node; if (!n || n.nodeType !== 1) continue;
        const key = n.id ? '#' + n.id : n.tagName.toLowerCase();
        per[key] = (per[key] || 0) + e.value;
      }
    }
    resolve({cls, culprits: per});
  }).observe({type: 'layout-shift', buffered: true});
  setTimeout(() => resolve({cls: 0, culprits: {}}), 3000);
})"""


class Cdp:
    """Chrome DevTools Protocol over --remote-debugging-pipe (fd 3 in, fd 4 out,
    NUL-terminated JSON), flat sessions. No helper scripts are injected into the page."""

    def __init__(self, chrome, profile):
        to_chrome_r, self._w = os.pipe()
        self._r, from_chrome_w = os.pipe()

        def fds():
            # Through spare descriptors first, in case a pipe end already sits on 3 or 4.
            a, b = os.dup(to_chrome_r), os.dup(from_chrome_w)
            os.dup2(a, 3)
            os.dup2(b, 4)

        self.proc = subprocess.Popen(
            [chrome, "--headless=new", "--remote-debugging-pipe", f"--user-data-dir={profile}",
             "--no-first-run", "--no-default-browser-check", "--window-size=1280,800", "about:blank"],
            preexec_fn=fds, close_fds=False,
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        os.close(to_chrome_r)
        os.close(from_chrome_w)
        self._id = 0
        self._lock = threading.Lock()
        self._replies = {}
        self._cond = threading.Condition()
        self.events = []
        self.listeners = {}
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self):
        buf = b""
        while True:
            data = os.read(self._r, 1 << 20)
            if not data:
                return
            buf += data
            while b"\0" in buf:
                raw, buf = buf.split(b"\0", 1)
                msg = json.loads(raw)
                with self._cond:
                    if "id" in msg:
                        self._replies[msg["id"]] = msg
                    else:
                        handler = self.listeners.get(msg.get("method"))
                        if handler:
                            handler(msg["params"])
                        else:
                            self.events.append(msg)
                    self._cond.notify_all()

    def send(self, method, params=None, session=None, timeout=120):
        with self._lock:
            self._id += 1
            mid = self._id
        msg = {"id": mid, "method": method, "params": params or {}}
        if session:
            msg["sessionId"] = session
        os.write(self._w, json.dumps(msg).encode() + b"\0")
        with self._cond:
            if not self._cond.wait_for(lambda: mid in self._replies, timeout):
                raise TimeoutError(method)
            reply = self._replies.pop(mid)
        if "error" in reply:
            raise RuntimeError(f"{method}: {reply['error']}")
        return reply["result"]

    def wait_event(self, method, session, timeout=60):
        with self._cond:
            def found():
                return next((e for e in self.events if e.get("method") == method
                             and e.get("sessionId") == session), None)
            if not self._cond.wait_for(found, timeout):
                raise TimeoutError(method)
            event = found()
            self.events.remove(event)
            return event

    def close(self):
        try:
            self.send("Browser.close", timeout=10)
        except Exception:
            pass
        try:
            self.proc.wait(timeout=10)
        except subprocess.TimeoutExpired:
            self.proc.kill()


def chrome_side(chrome, base, ua_base, work):
    cdp = Cdp(chrome, work / "chrome-profile")
    out = {}
    try:
        out["version"] = cdp.send("Browser.getVersion")["product"]
        state = {}

        def send(method, params=None, timeout=120):
            return cdp.send(method, params, state["session"], timeout)

        def open_tab():
            """A fresh tab per fixture, as Nautaz uses a fresh space: no earlier document
            (back/forward cache) stays in the heap."""
            if state.get("target"):
                cdp.send("Target.closeTarget", {"targetId": state["target"]})
            state["target"] = cdp.send("Target.createTarget", {"url": "about:blank"})["targetId"]
            state["session"] = cdp.send("Target.attachToTarget", {"targetId": state["target"],
                                                                   "flatten": True})["sessionId"]
            send("Page.enable")
            send("Emulation.setDeviceMetricsOverride", {"width": 1280, "height": 800, "deviceScaleFactor": 1,
                                                        "mobile": False})

        def goto(url):
            open_tab()
            cdp.events.clear()
            send("Page.navigate", {"url": url})
            cdp.wait_event("Page.loadEventFired", state["session"], 60)

        def evaluate(expression):
            reply = send("Runtime.evaluate", {"expression": expression, "awaitPromise": True,
                                               "returnByValue": True})
            return reply["result"].get("value")

        def click(selector):
            box = evaluate(f"(() => {{ const r = document.querySelector('{selector}').getBoundingClientRect();"
                           " return [r.x + r.width / 2, r.y + r.height / 2]; })()")
            for kind in ("mousePressed", "mouseReleased"):
                send("Input.dispatchMouseEvent", {"type": kind, "x": box[0], "y": box[1], "button": "left",
                                                  "clickCount": 1})

        goto(ua_base + "/")
        out["userAgent"] = evaluate("document.body.textContent")

        fx.FIX.update(perf=False, cls=False, inp=False, leak=False)
        goto(base + "/perf")
        time.sleep(0.5)
        out["lcp"] = evaluate(f"({LCP_JS})()")

        goto(base + "/cls")
        time.sleep(1.5)
        out["cls"] = evaluate(f"({CLS_JS})()")

        goto(base + "/leak")
        click("#pin")
        send("Input.insertText", {"text": fx.SECRET})
        click("#leak")
        time.sleep(0.3)
        chunks = []
        cdp.listeners["HeapProfiler.addHeapSnapshotChunk"] = lambda p: chunks.append(p["chunk"])
        send("HeapProfiler.enable")
        send("HeapProfiler.takeHeapSnapshot", {"reportProgress": False}, timeout=300)
        text = "".join(chunks)
        (work / "chrome.heapsnapshot").write_text(text)
        out["heap"] = json.loads(text)
    finally:
        cdp.close()
    return out


# ---- Nautaz side ----

def nautaz_side(app, base, ua_base):
    def call(method, params=None, timeout=90):
        reply = app.raw(method, params, timeout)
        assert reply["ok"], (method, params, reply)
        return reply["result"]

    def open_page(url):
        space = call("space.create", {"viewport": {"width": 1280, "height": 800}})["space"]
        call("navigate", {"space": space, "url": url})
        call("wait", {"space": space, "condition": {"kind": "load"}, "timeoutMs": 30000}, timeout=40)
        return space

    out = {}
    space = open_page(ua_base + "/")
    out["userAgent"] = call("text", {"space": space})["text"].strip()
    call("space.close", {"space": space})

    fx.FIX.update(perf=False, cls=False, inp=False, leak=False)
    space = open_page(base + "/perf")
    time.sleep(0.5)
    out["lcp"] = call("metrics", {"space": space, "scope": "page"})["attribution"]["lcp"]
    call("space.close", {"space": space})

    space = open_page(base + "/cls")
    time.sleep(1.5)
    out["clsMetrics"] = call("metrics", {"space": space, "scope": "page"})["attribution"]["cls"]
    out["clsInsights"] = [f for f in call("insights", {"space": space})["findings"] if f["rule"] == "clsCulprits"]
    call("space.close", {"space": space})

    space = open_page(base + "/leak")
    call("policy", {"space": space, "heap": "allow"})
    ref = call("find", {"space": space, "locator": {"selector": "#pin"}})["matches"][0]["ref"]
    call("fill", {"space": space, "ref": ref, "text": fx.SECRET})
    ref = call("find", {"space": space, "locator": {"selector": "#leak"}})["matches"][0]["ref"]
    call("click", {"space": space, "ref": ref})
    time.sleep(0.3)
    heap = call("heap", {"space": space, "action": "snapshot", "name": "compare", "top": 100}, timeout=200)
    out["heapSummary"] = heap["summary"]
    out["heapFile"] = json.loads(pathlib.Path(heap["path"]).read_text())
    call("space.close", {"space": space})
    return out


def within(a, b, tolerance=0.01):
    return a == b or (max(a, b) > 0 and abs(a - b) / max(a, b) <= tolerance)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    parser.add_argument("--chrome", default=shutil.which("google-chrome") or "/usr/bin/google-chrome")
    parser.add_argument("--json", help="write the compared values here")
    options = parser.parse_args()
    binary = str(pathlib.Path(options.binary).resolve())
    work = pathlib.Path(tempfile.mkdtemp(prefix="nautaz-compare-051-", dir=os.environ.get("TMPDIR")))
    state = {"crux": []}
    server = fx.serve(state)
    ua = ua_server()
    base = f"http://127.0.0.1:{state['port']}"
    ua_base = f"http://127.0.0.1:{ua.server_address[1]}"
    r = Results()
    try:
        chrome = chrome_side(options.chrome, base, ua_base, work)
        env = dict(os.environ, LD_LIBRARY_PATH=str(pathlib.Path(binary).parent),
                   NAUTAZ_ARTIFACTS=str(work / "artifacts"), NAUTAZ_CONFIG_DIR=str(work / "config"))
        env.pop("NAUTAZ_CRUX_API_KEY", None)
        app = App(binary, work, env)
        try:
            if not r.check("C0 nautaz ready", app.wait_ready()):
                return 1
            nautaz = nautaz_side(app, base, ua_base)
        finally:
            app.stop()
    finally:
        server.shutdown()
        ua.shutdown()

    print(f"Chrome: {chrome['version']} | {chrome['userAgent']}")
    print(f"Nautaz: {nautaz['userAgent']}")

    # C1: LCP element.
    c_lcp, n_lcp = chrome["lcp"] or {}, nautaz["lcp"]
    n_sel = (n_lcp.get("element") or {}).get("selector")
    print(f"C1 LCP  Chrome: #{c_lcp.get('id')} <{c_lcp.get('tag')}> {c_lcp.get('url')} at {c_lcp.get('startTime', 0):.0f} ms"
          f" | Nautaz: {n_sel} {n_lcp.get('url')} at {n_lcp.get('lcpMs')} ms")
    r.check("C1 the LCP element is the same (id and image URL)",
            c_lcp.get("id") and n_sel == f"#{c_lcp['id']}" and c_lcp.get("url") == n_lcp.get("url"),
            {"chrome": c_lcp, "nautaz": n_lcp})

    # C2: CLS culprits.
    c_cls = chrome["cls"]
    c_set = set(c_cls["culprits"])
    n_metric_set = {(e["element"] or {}).get("selector") for e in nautaz["clsMetrics"].get("elements", [])}
    n_insight_set = {(f.get("element") or {}).get("selector") for f in nautaz["clsInsights"]}
    print(f"C2 CLS  Chrome: {c_cls['cls']:.4f} {c_cls['culprits']} | Nautaz: {nautaz['clsMetrics'].get('value')} "
          f"metrics {sorted(map(str, n_metric_set))} insights {sorted(map(str, n_insight_set))}")
    r.check("C2 the CLS culprits are the same elements (metrics and insights)",
            c_set and c_set == n_metric_set == n_insight_set, {"chrome": c_set, "metrics": n_metric_set,
                                                               "insights": n_insight_set})
    r.check("C2 the CLS value matches (± 0.01)",
            abs(c_cls["cls"] - (nautaz["clsMetrics"].get("value") or 0)) <= 0.01, (c_cls["cls"], nautaz["clsMetrics"]))

    # C3: heap Summary.
    c_heap, c_detached = devtools_summary(chrome["heap"])
    nf_heap, nf_detached = devtools_summary(nautaz["heapFile"])
    n_rows = {c["name"]: [c["count"], c["selfSize"]] for c in nautaz["heapSummary"]["constructors"]}
    print(f"C3 heap top {TOP} by self size (DevTools Summary rules):")
    c_top, nf_top, n_top = top_by_size(c_heap, TOP), top_by_size(nf_heap, TOP), list(n_rows)[:TOP]
    for i in range(TOP):
        def cell(top, rows):
            if i >= len(top):
                return "-"
            name = top[i]
            return f"{name} ({rows[name][0]} / {rows[name][1]} B)"
        print(f"  {i + 1:2}. Chrome {cell(c_top, c_heap):45} | Nautaz file {cell(nf_top, nf_heap):45} | "
              f"Nautaz summary {cell(n_top, n_rows)}")
    for name in ("Listener",):
        print(f"  {name}: Chrome {c_heap.get(name)} | Nautaz file {nf_heap.get(name)} | Nautaz summary {n_rows.get(name)}")
    print(f"  detached: Chrome {c_detached} | Nautaz file {nf_detached} | Nautaz summary "
          f"{nautaz['heapSummary']['detached']['count']} {nautaz['heapSummary']['detached']['groups']}")
    listener_ok = all(rows.get("Listener") and within(rows["Listener"][0], c_heap["Listener"][0])
                      for rows in (nf_heap, n_rows)) and c_heap.get("Listener", [0])[0] >= 6000
    r.check("C3 Listener: same count (± 1 %) in Chrome and in Nautaz", listener_ok,
            {"chrome": c_heap.get("Listener"), "file": nf_heap.get("Listener"), "summary": n_rows.get("Listener")})
    c_div = sum(v[0] for k, v in c_detached.items() if "div" in k.lower())
    n_div = sum(g["count"] for g in nautaz["heapSummary"]["detached"]["groups"] if "div" in g["name"].lower())
    r.check("C3 detached <div> nodes: same count (± 1 %)", c_div >= 300 and within(c_div, n_div),
            {"chrome": c_detached, "nautaz": nautaz["heapSummary"]["detached"]})
    same_rules = nf_top == n_top and all(within(nf_heap[n][0], n_rows[n][0]) and within(nf_heap[n][1], n_rows[n][1])
                                         for n in n_top)
    r.check(f"C3 Nautaz summary = DevTools Summary rules on the same snapshot: top {TOP} in order, ± 1 %",
            same_rules, {"devtoolsRules": [[n, *nf_heap[n]] for n in nf_top], "nautaz": [[n, *n_rows[n]] for n in n_top]})
    c_js, n_js = js_constructors(c_heap, JS_TOP), js_constructors(nf_heap, JS_TOP)
    print(f"  (wider: Chrome {js_constructors(c_heap, 8)} | Nautaz {js_constructors(nf_heap, 8)})")
    print(f"  JS constructors top {JS_TOP}: Chrome {c_js} | Nautaz {n_js}")
    r.check(f"C3 Chrome vs Nautaz: the top {JS_TOP} JavaScript constructors are the same set",
            set(c_js) == set(n_js), {"chrome": c_js, "nautaz": n_js})
    if options.json:
        pathlib.Path(options.json).write_text(json.dumps({
            "chrome": {"version": chrome["version"], "userAgent": chrome["userAgent"], "lcp": c_lcp, "cls": c_cls,
                       "heapTop": [[n, *c_heap[n]] for n in c_top], "listener": c_heap.get("Listener"),
                       "detached": c_detached},
            "nautaz": {"userAgent": nautaz["userAgent"], "lcp": n_lcp, "cls": nautaz["clsMetrics"],
                       "clsInsights": sorted(map(str, n_insight_set)),
                       "heapTop": [[n, *n_rows[n]] for n in n_top], "heapFileTop": [[n, *nf_heap[n]] for n in nf_top],
                       "listener": n_rows.get("Listener"), "detached": nautaz["heapSummary"]["detached"]["groups"]},
        }, indent=1))
    print(f"\n{r.passed} PASS / {r.failed} FAIL", flush=True)
    if r.failed == 0:
        shutil.rmtree(work, ignore_errors=True)
    else:
        print(f"work dir kept: {work}", flush=True)
    return 0 if r.failed == 0 else 1


if __name__ == "__main__":
    raise SystemExit(main())
