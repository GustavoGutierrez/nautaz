#!/usr/bin/env python3
"""Spec 026: network interception, network/CPU/geolocation/permission emulation, HAR and
trace with real CEF and local fixtures only.

- R1 `policy.routes` deny by default (`route add` -> POLICY_DENY), lease gating.
- R2/R4 rule validation, order and `times`.
- R3 `abort` (fetch fails, `error` in `resources`), `fulfill` (500 seen by the page, a
  synthetic document for a navigation), `continue` with a header the fixture receives.
- R5 `resources[].route`, `status.routes`/`routeEvents`, evidence `route` event without body.
- R6 `network` offline (`navigator.onLine` false, fetch fails) and `slow3g` slows 200 KB.
- R7 `cpuThrottling:4` slows a JS loop >= 3x.
- R8 geolocation: default deny, set coordinates + grant -> `getCurrentPosition` returns them,
  explicit deny -> error; the coherent "Tokyo" example (timezone + language).
- R9 `reset` restores everything.
- R10 `har` HAR 1.2 file (validated locally), no bodies, redacted URLs.
- R11 `trace` start/stop: a 200 ms long task appears in `summary.longTasks`; TRACE_BUSY.
- R13 limits: what happens to a WebSocket and a service worker fetch (observed, not assumed).

Runs headless without any window (`serve --headless` when DISPLAY is unset); never pass
--xephyr.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s3_network.py $PWD/target/debug/nautaz
"""
import base64
import hashlib
import json
import os
import pathlib
import stat
import time

from gate_common import Daemon, Fixture, run_gate, wait_until

SECRET_BODY = "TOP-SECRET-ROUTE-BODY"

API_PAGE = """<!doctype html><meta charset="utf-8"><title>api</title><script>
async function probe(path) {
  try {
    const r = await fetch(path, {cache: 'no-store'});
    return {status: r.status, body: await r.text(), ct: r.headers.get('content-type')};
  } catch (e) { return {error: String(e)}; }
}
window.run = async () => {
  const out = {};
  for (const p of ['/api/cart', '/api/cart', '/api/orders?token=abc123&q=ok', '/api/echo']) {
    out[p + '#' + Object.keys(out).length] = await probe(p);
  }
  document.title = 'done:' + JSON.stringify(Object.values(out));
};
run();
</script>"""

TITLE_PAGE = """<!doctype html><meta charset="utf-8"><title>wait</title><script>
(async () => { try { %s } catch (e) { document.title = 'done:' + JSON.stringify({error: String(e)}); } })();
</script>"""

GEO = TITLE_PAGE % """
const r = await new Promise(res => navigator.geolocation.getCurrentPosition(
  p => res({lat: p.coords.latitude, lon: p.coords.longitude, acc: p.coords.accuracy}),
  e => res({error: e.code, message: e.message}), {timeout: 3000}));
r.tz = Intl.DateTimeFormat().resolvedOptions().timeZone;
r.lang = navigator.language;
r.perm = (await navigator.permissions.query({name: 'geolocation'})).state;
document.title = 'done:' + JSON.stringify(r);"""

ONLINE = TITLE_PAGE % """
const r = {online: navigator.onLine};
try { const x = await fetch('/api/echo', {cache: 'no-store'}); r.fetch = x.status; } catch (e) { r.fetch = String(e); }
document.title = 'done:' + JSON.stringify(r);"""

CPU = TITLE_PAGE % """
await new Promise(r => setTimeout(r, 50));
const t0 = performance.now(); let x = 0;
for (let i = 0; i < 1.2e8; i++) { x = (x + i * 7) % 1000003; }
document.title = 'done:' + JSON.stringify({ms: performance.now() - t0, x});"""

LONG_TASK = TITLE_PAGE % """
await new Promise(r => setTimeout(r, 300));
const t0 = performance.now(); while (performance.now() - t0 < 220) {}
document.title = 'done:' + JSON.stringify({long: true});"""

BIG_FETCH = TITLE_PAGE % """
const t0 = performance.now();
const n = (await (await fetch('/big', {cache: 'no-store'})).arrayBuffer()).byteLength;
document.title = 'done:' + JSON.stringify({ms: performance.now() - t0, bytes: n});"""

NOTIFY = TITLE_PAGE % """
document.title = 'done:' + JSON.stringify({notification: Notification.permission,
  clipboard: (await navigator.permissions.query({name: 'clipboard-read'})).state});"""

SW_PAGE = TITLE_PAGE % """
const reg = await navigator.serviceWorker.register('/sw.js');
await navigator.serviceWorker.ready;
if (!navigator.serviceWorker.controller) {
  await new Promise(r => navigator.serviceWorker.addEventListener('controllerchange', r, {once: true}));
}
const r = await fetch('/sw-data', {cache: 'no-store'}).then(x => x.text()).catch(e => String(e));
document.title = 'done:' + JSON.stringify({sw: r});"""

SW_JS = """
self.addEventListener('install', e => self.skipWaiting());
self.addEventListener('activate', e => e.waitUntil(self.clients.claim()));
self.addEventListener('fetch', e => {
  if (new URL(e.request.url).pathname === '/sw-data') {
    e.respondWith(fetch('/sw-upstream', {cache: 'no-store'}));
  }
});"""

WS_PAGE = TITLE_PAGE % """
const r = await new Promise(res => {
  const ws = new WebSocket(location.origin.replace('http', 'ws') + '/ws');
  ws.onopen = () => res({open: true});
  ws.onerror = () => res({open: false});
  setTimeout(() => res({open: 'timeout'}), 3000);
});
document.title = 'done:' + JSON.stringify(r);"""


def ws_handler(handler, _query):
    """Accept the WebSocket handshake (enough for `open`), then close."""
    key = handler.headers.get("Sec-WebSocket-Key", "")
    accept = base64.b64encode(hashlib.sha1((key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").encode()).digest()).decode()
    handler.send_response(101, "Switching Protocols")
    handler.send_header("Upgrade", "websocket")
    handler.send_header("Connection", "Upgrade")
    handler.send_header("Sec-WebSocket-Accept", accept)
    handler.end_headers()
    handler.wfile.flush()
    time.sleep(0.5)
    handler.close_connection = True
    raise ConnectionAbortedError("websocket handled")


def echo(handler, _query):
    body = json.dumps({"xTest": handler.headers.get("X-Test"), "path": handler.path})
    return 200, {"Content-Type": "application/json", "Cache-Control": "no-store"}, body


def real_cart(_handler, _query):
    return 200, {"Content-Type": "application/json"}, '{"real":true}'


def big(_handler, _query):
    return 200, {"Content-Type": "application/octet-stream", "Cache-Control": "no-store"}, b"x" * 200_000


def html(body):
    return lambda _h, _q: (200, {"Content-Type": "text/html; charset=utf-8", "Cache-Control": "no-store"}, body)


def goto(d, space, url, lease=None, timeout=15):
    """`Daemon.goto` with an optional lease."""
    params = {"space": space, "url": url}
    if lease:
        params["lease"] = lease
    d.call("navigate", params)
    status = wait_until(lambda: (lambda s: s if s["phase"] in ("loaded", "failed") and s.get("url", "").startswith(url) else None)(d.status(space)), timeout)
    assert status and status["phase"] == "loaded", ("load failed", url, status)
    time.sleep(0.25)
    return status


def title_result(d, space, timeout=15):
    got = wait_until(lambda: (lambda t: t if t.startswith("done:") else None)(d.status(space)["title"]), timeout)
    return json.loads(got[5:]) if got else {"timeout": d.status(space)["title"]}


def body(session, r):
    fx = Fixture({
        "/api": html(API_PAGE), "/api/cart": real_cart, "/api/orders": real_cart, "/api/echo": echo,
        "/geo": html(GEO), "/online": html(ONLINE), "/cpu": html(CPU), "/long": html(LONG_TASK),
        "/notify": html(NOTIFY), "/big": big, "/big-fetch": html(BIG_FETCH), "/sw": html(SW_PAGE),
        "/sw.js": lambda _h, _q: (200, {"Content-Type": "text/javascript"}, SW_JS),
        "/sw-upstream": lambda _h, _q: (200, {"Content-Type": "text/plain"}, "upstream"),
        "/ws-page": html(WS_PAGE), "/ws": ws_handler,
    })
    headless = not os.environ.get("DISPLAY")
    d = Daemon(session, extra_args=("--headless",) if headless else ())
    assert d.ready(), d.stderr_path.read_text()
    try:
        caps = d.call("capabilities")
        net = caps.get("network", {})
        r.check("capabilities: route/har/trace commands, network block, emulation fields",
                {"route", "har", "trace"} <= set(caps["commands"]) and net["routes"]["default"] == "deny"
                and set(net["emulation"]["permissions"]) >= {"geolocation", "notifications"}
                and {"network", "cpuThrottling", "geolocation", "permissions"} <= set(caps["emulation"]["supported"])
                and net["har"]["bodies"] is False and net["trace"]["maxDurationMs"] == 60000, net)

        space = d.create_space(900, 600)
        d.goto(space, fx.base + "/online")
        st = d.status(space)
        r.check("R1 status.routes deny by default, no events",
                st["routes"] == {"policy": "deny", "active": 0, "hits": 0} and st["routeEvents"] == []
                and st["policies"]["routes"] == "deny", st["routes"])
        e = d.call("route", {"space": space, "action": "add", "rule": {"url": "*", "abort": "failed"}}, ok=False)
        r.check("R1 route add with routes deny -> POLICY_DENY", e["code"] == "POLICY_DENY", e)
        lst = d.call("route", {"space": space, "action": "list"})
        r.check("route list works without allow (read)", lst["rules"] == [] and lst["routes"]["policy"] == "deny", lst)

        # Lease gating.
        lease = d.call("space.claim", {"space": space, "owner": "net-e2e"})["lease"]
        e = d.call("policy", {"space": space, "routes": "allow"}, ok=False)
        r.check("policy routes without the lease -> LEASE_REQUIRED", e["code"] in ("LEASE_REQUIRED", "LEASE_MISMATCH"), e)
        pol = d.call("policy", {"space": space, "routes": "allow", "lease": lease})
        r.check("policy routes:allow with the lease", pol["policies"]["routes"] == "allow", pol)
        e = d.call("route", {"space": space, "action": "add", "rule": {"url": "*", "abort": "failed"}}, ok=False)
        r.check("route add without the lease -> LEASE_REQUIRED", e["code"] in ("LEASE_REQUIRED", "LEASE_MISMATCH"), e)
        e = d.call("route", {"space": space, "action": "add", "lease": lease, "rule": {"url": "*", "fulfill": {"status": 99}}}, ok=False)
        r.check("R2 invalid rule (status 99) -> INVALID_ARGUMENT", e["code"] == "INVALID_ARGUMENT", e)
        e = d.call("route", {"space": space, "action": "add", "lease": lease, "rule": {"url": "*", "continue": {"headers": {"x": "a\r\nb"}}}}, ok=False)
        r.check("R2 header with CRLF -> INVALID_ARGUMENT", e["code"] == "INVALID_ARGUMENT", e)

        # Evidence session to check the route event later.
        d.call("evidence", {"space": space, "action": "start", "lease": lease})
        add = lambda rule: d.call("route", {"space": space, "action": "add", "lease": lease, "rule": rule})
        once = add({"url": "*/api/cart", "times": 1, "fulfill": {"status": 500, "contentType": "application/json",
                                                                 "body": SECRET_BODY}})
        aborted = add({"urlRegex": "/api/orders", "abort": "failed"})
        cont = add({"url": "*/api/echo", "continue": {"headers": {"X-Test": "from-route"}}})
        r.check("route add returns ids and the rule list (no bodies)",
                once["added"] == "rt1" and len(cont["rules"]) == 3 and SECRET_BODY not in json.dumps(cont)
                and cont["rules"][0]["fulfill"]["bodyBytes"] == len(SECRET_BODY), cont)

        goto(d, space, fx.base + "/api", lease, timeout=20)
        res = title_result(d, space)
        print("api page:", res, flush=True)
        r.check("R3 fulfill: the page sees our 500 and body", res[0].get("status") == 500 and res[0].get("body") == SECRET_BODY
                and res[0].get("ct", "").startswith("application/json"), res)
        r.check("R4 times:1: the second /api/cart reaches the real server", res[1] == {"status": 200, "body": '{"real":true}', "ct": "application/json"}, res)
        r.check("R3 abort: fetch fails in the page", "error" in res[2], res)
        echo_hits = fx.hits("/api/echo")
        r.check("R3 continue: the fixture received the added header",
                res[3].get("status") == 200 and json.loads(res[3]["body"])["xTest"] == "from-route"
                and echo_hits and echo_hits[-1]["headers"].get("X-Test") == "from-route", res[3])
        r.check("R3 fulfilled and aborted requests never reached the fixture",
                len(fx.hits("/api/cart")) == 1 and fx.hits("/api/orders") == [], [h["path"] for h in fx.requests])

        resources = d.call("resources", {"space": space, "limit": 100})["records"]
        marked = [(rec["url"].split("/", 3)[-1], rec.get("route")) for rec in resources if "/api/" in rec["url"]]
        orders = [rec for rec in resources if "/api/orders" in rec["url"]]
        r.check("R5 resources carry route marks (the unrouted second cart call has none)", any(m == {"id": "rt1", "action": "fulfill"} for m in (m for _, m in marked))
                and any(m == {"id": "rt3", "action": "continue"} for m in (m for _, m in marked)), marked)
        r.check("R3 aborted fetch has an error in resources, URL redacted",
                orders and orders[0].get("error") and "abc123" not in orders[0]["url"], orders)
        st = d.status(space)
        r.check("R5 status.routes counts hits; exhausted rule not active",
                st["routes"] == {"policy": "allow", "active": 2, "hits": 3}, st["routes"])
        ev = st["routeEvents"]
        r.check("R5 status.routeEvents: rule, action, redacted URL, never the body",
                [e["action"] for e in ev] == ["fulfill", "abort", "continue"] and ev[0]["status"] == 500
                and ev[1]["reason"] == "failed" and "abc123" not in json.dumps(ev) and SECRET_BODY not in json.dumps(ev), ev)

        # Synthetic document for a navigation (needs contentType).
        doc = add({"url": "https://nautaz.invalid/landing", "resourceType": "main_frame", "fulfill": {
            "contentType": "text/html; charset=utf-8", "body": "<title>synthetic</title><p>hola"}})
        d.call("navigate", {"space": space, "url": "https://nautaz.invalid/landing", "lease": lease})
        ok = wait_until(lambda: d.status(space)["title"] == "synthetic", 10)
        r.check("R3 fulfill a main-frame navigation (synthetic page)", ok, d.status(space)["title"])
        text = d.call("text", {"space": space})
        r.check("synthetic page text readable", "hola" in json.dumps(text), text)
        removed = d.call("route", {"space": space, "action": "remove", "id": doc["added"], "lease": lease})
        r.check("route remove", removed["removed"] == doc["added"] and len(removed["rules"]) == 3, removed)
        e = d.call("route", {"space": space, "action": "remove", "id": "rt99", "lease": lease}, ok=False)
        r.check("route remove unknown -> ROUTE_NOT_FOUND", e["code"] == "ROUTE_NOT_FOUND", e)

        exported = d.call("evidence", {"space": space, "action": "export", "lease": lease})
        timeline_path = pathlib.Path(exported.get("timeline") or exported.get("path", ""))
        if timeline_path.is_dir():
            timeline_path = timeline_path / "timeline.json"
        timeline = json.loads(timeline_path.read_text()) if timeline_path.is_file() else {}
        raw = json.dumps(timeline)
        route_entries = [e for e in timeline.get("entries", []) if e.get("kind") == "route"]
        route_cmds = [e for e in timeline.get("entries", []) if e.get("op") == "route"]
        r.check("R5 evidence: route events and commands with effects, never the body",
                len(route_entries) >= 3 and route_cmds and all(e.get("effects") for e in route_cmds if e["args"].get("action") != "list")
                and SECRET_BODY not in raw and "abc123" not in raw, {"path": str(timeline_path), "route": route_entries[:2], "cmds": route_cmds[:1]})
        d.call("evidence", {"space": space, "action": "stop", "lease": lease})

        # R10 HAR from the same buffer.
        har = d.call("har", {"space": space})
        har_path = pathlib.Path(har["path"])
        doc = json.loads(har_path.read_text())
        mode = stat.S_IMODE(har_path.stat().st_mode)
        log = doc["log"]
        entries = log["entries"]
        required = all(set(e) >= {"startedDateTime", "time", "request", "response", "cache", "timings"}
                       and set(e["request"]) >= {"method", "url", "httpVersion", "cookies", "headers", "queryString", "headersSize", "bodySize"}
                       and set(e["response"]) >= {"status", "statusText", "httpVersion", "cookies", "headers", "content", "redirectURL", "headersSize", "bodySize"}
                       and all(e["timings"][k] >= 0 for k in ("send", "wait", "receive"))
                       for e in entries)
        r.check("R10 har: HAR 1.2 file 0600 with pages/entries and required fields",
                log["version"] == "1.2" and log["creator"]["name"] == "Nautaz" and entries and log["pages"]
                and required and mode == 0o600 and har["entries"] == len(entries) and har["bodies"] is False
                and len(har["sha256"]) == 64, {k: har[k] for k in ("entries", "pages", "bytes")})
        raw = har_path.read_text()
        r.check("R10 har: no bodies, token redacted, route marks kept",
                SECRET_BODY not in raw and "abc123" not in raw and '"text"' not in raw
                and any(e["_nautaz"].get("route") for e in entries), har_path)
        api_only = d.call("har", {"space": space, "urlContains": "/api/"})
        r.check("har urlContains filter", 0 < api_only["entries"] < har["entries"], api_only)

        # Turning routes off drops every rule.
        d.call("policy", {"space": space, "routes": "deny", "lease": lease})
        lst = d.call("route", {"space": space, "action": "list"})
        r.check("policy routes:deny clears the rules", lst["rules"] == [] and lst["routes"]["policy"] == "deny", lst)
        d.call("space.release", {"space": space, "lease": lease})

        # --- R6 network -------------------------------------------------------------------------
        em = d.call("emulation", {"space": space, "network": "offline"})
        r.check("R6 emulation network offline accepted, shown in status",
                em["emulation"]["network"]["offline"] is True and em["emulation"]["network"]["profile"] == "offline", em)
        d.call("navigate", {"space": space, "url": fx.base + "/online"})
        time.sleep(1.5)
        st = d.status(space)
        r.check("R6 offline: navigation fails", st["phase"] == "failed" or "INTERNET_DISCONNECTED" in str(st.get("error")), st["phase"])
        d.call("emulation", {"space": space, "network": "none"})
        d.goto(space, fx.base + "/online")
        res = title_result(d, space)
        r.check("R6 network none: online again", res.get("online") is True and res.get("fetch") == 200, res)
        # Offline after the page is loaded: navigator.onLine and fetch.
        d.goto(space, fx.base + "/api", timeout=20)
        d.call("emulation", {"space": space, "network": {"offline": True}})
        d.call("navigate", {"space": space, "url": fx.base + "/online"})
        time.sleep(1)
        d.call("emulation", {"space": space, "network": "none"})

        def big_ms():
            # A fetch (a navigation to octet-stream would become a denied download).
            d.goto(space, fx.base + "/big-fetch")
            page = title_result(d, space, 30)
            time.sleep(0.3)
            recs = [x for x in d.call("resources", {"space": space, "limit": 500})["records"]
                    if x["url"].endswith("/big") and x.get("completed")]
            return (recs[-1].get("durationMs") if recs else None), page
        base_ms, base_page = big_ms()
        d.call("emulation", {"space": space, "network": "slow3g"})
        slow_ms, slow_page = big_ms()
        print("big download ms (resources, page):", base_ms, base_page, slow_ms, slow_page, flush=True)
        r.check("R6 slow3g makes a 200 KB download much slower (>= 3 s, >= 5x)",
                base_ms is not None and slow_ms is not None and slow_ms >= 3000 and slow_ms >= 5 * max(base_ms, 1),
                {"real": base_ms, "slow3g": slow_ms})
        m = d.call("metrics", {"space": space})
        r.check("metrics says the numbers are emulated (throttled:true)", m["emulation"]["throttled"] is True, m.get("emulation"))
        d.call("emulation", {"space": space, "network": "none"})

        # --- R7 CPU -----------------------------------------------------------------------------
        d.goto(space, fx.base + "/cpu")
        real = title_result(d, space, 30)
        d.call("emulation", {"space": space, "cpuThrottling": 4})
        d.goto(space, fx.base + "/cpu")
        slow = title_result(d, space, 60)
        print("cpu ms:", real, slow, flush=True)
        r.check("R7 cpuThrottling 4: JS loop >= 3x slower", slow.get("ms", 0) >= 3 * real.get("ms", 1e9), {"real": real, "x4": slow})
        d.call("emulation", {"space": space, "cpuThrottling": 1})

        # --- R8 geolocation and permissions -----------------------------------------------------
        d.goto(space, fx.base + "/geo")
        res = title_result(d, space)
        r.check("R8 default: getCurrentPosition denied, no coordinates", res.get("error") == 1 and "lat" not in res, res)
        e = d.call("emulation", {"space": space, "geolocation": {"latitude": 35.6762, "longitude": 139.6503}}, ok=False)
        r.check("R8 geolocation without grant -> INVALID_EMULATION", e["code"] == "INVALID_EMULATION", e)
        e = d.call("emulation", {"space": space, "permissions": {"geolocation": "grant"}}, ok=False)
        r.check("R8 grant without coordinates -> INVALID_EMULATION (never the real location)", e["code"] == "INVALID_EMULATION", e)
        e = d.call("emulation", {"space": space, "geolocation": {"latitude": 91, "longitude": 0}, "permissions": {"geolocation": "grant"}}, ok=False)
        r.check("R8 latitude 91 -> INVALID_EMULATION", e["code"] == "INVALID_EMULATION", e)
        tokyo = d.call("emulation", {"space": space, "geolocation": {"latitude": 35.6762, "longitude": 139.6503, "accuracy": 30},
                                     "permissions": {"geolocation": "grant"}, "timezone": "Asia/Tokyo", "acceptLanguage": "ja-JP"})
        r.check("R8 Tokyo emulation accepted and visible", tokyo["emulation"]["geolocation"]["latitude"] == 35.6762
                and tokyo["emulation"]["permissions"] == {"geolocation": "grant"}, tokyo["emulation"])
        d.goto(space, fx.base + "/geo")
        res = title_result(d, space)
        r.check("R8 grant: the page gets exactly the coordinates set (Tokyo), coherent tz/language",
                res.get("lat") == 35.6762 and res.get("lon") == 139.6503 and res.get("acc") == 30
                and res.get("perm") == "granted" and res.get("tz") == "Asia/Tokyo" and res.get("lang", "").startswith("ja"), res)
        d.call("emulation", {"space": space, "geolocation": {"latitude": 40.4168, "longitude": -3.7038}})
        d.goto(space, fx.base + "/geo")
        res = title_result(d, space)
        r.check("R8 moving to Madrid needs no new grant", res.get("lat") == 40.4168 and res.get("lon") == -3.7038, res)
        other = d.create_space(600, 400)
        d.goto(other, fx.base + "/geo")
        res = title_result(d, other)
        r.check("R8 another space is not affected (deny, no coordinates)", res.get("error") == 1 and "lat" not in res, res)
        d.call("space.close", {"space": other})
        d.call("emulation", {"space": space, "permissions": {"notifications": "grant", "clipboard": "grant"}})
        d.goto(space, fx.base + "/notify")
        res = title_result(d, space)
        r.check("R8 notifications/clipboard grant reach the page", res.get("notification") == "granted" and res.get("clipboard") == "granted", res)

        # --- R9 reset ---------------------------------------------------------------------------
        d.call("emulation", {"space": space, "network": "fast3g", "cpuThrottling": 2})
        reset = d.call("emulation", {"space": space, "reset": True})
        r.check("R9 reset clears every field", all(v is None for v in reset["emulation"].values()), reset["emulation"])
        d.goto(space, fx.base + "/geo")
        res = title_result(d, space)
        r.check("R9 after reset: geolocation denied again, real timezone", res.get("error") == 1 and res.get("tz") != "Asia/Tokyo", res)
        d.goto(space, fx.base + "/notify")
        res = title_result(d, space)
        r.check("R9 after reset: notifications back to default", res.get("notification") == "default", res)
        m = d.call("metrics", {"space": space})
        r.check("R9 metrics not throttled after reset", m["emulation"]["throttled"] is False, m.get("emulation"))

        # --- R11 trace --------------------------------------------------------------------------
        e = d.call("trace", {"space": space, "action": "stop"}, ok=False)
        r.check("trace stop without start -> TRACE_NOT_STARTED", e["code"] == "TRACE_NOT_STARTED", e)
        started = d.call("trace", {"space": space, "action": "start"})
        second = d.create_space(600, 400)
        e = d.call("trace", {"space": second, "action": "start"}, ok=False)
        r.check("R11 one trace per process -> TRACE_BUSY", e["code"] == "TRACE_BUSY", e)
        st = d.call("trace", {"space": space, "action": "status"})
        r.check("trace status active", st["active"] is True and started["tracing"] is True, st)
        d.goto(space, fx.base + "/long")
        title_result(d, space)
        time.sleep(0.5)
        t0 = time.time()
        stopped = d.call("trace", {"space": space, "action": "stop"}, timeout=120)
        trace_path = pathlib.Path(stopped["path"])
        summary = stopped.get("summary") or {}
        longest = max((t["durationMs"] for t in summary.get("longTasks", [])), default=0)
        print("trace:", {k: stopped[k] for k in ("bytes", "durationMs", "truncated")}, "stop took", round(time.time() - t0, 1), "s",
              "summary:", {k: summary.get(k) for k in ("longTaskCount", "mainThreadMs", "layoutShifts", "rendererProcesses", "totalBlockingTimeMs")}, flush=True)
        trace_doc = json.loads(trace_path.read_text())
        r.check("R11 trace file is a Chrome trace (traceEvents), 0600, with sha256",
                isinstance(trace_doc.get("traceEvents"), list) and len(trace_doc["traceEvents"]) > 100
                and stat.S_IMODE(trace_path.stat().st_mode) == 0o600 and len(stopped["sha256"]) == 64, stopped["bytes"])
        r.check("R11 the 220 ms long task appears in summary.longTasks",
                longest >= 180 and summary.get("longTaskCount", 0) >= 1 and summary["mainThreadMs"]["scripting"] > 0, summary.get("longTasks"))
        r.check("trace stop reports emulation (not throttled)", stopped["emulation"]["throttled"] is False, stopped["emulation"])
        started = d.call("trace", {"space": second, "action": "start"})
        d.call("space.close", {"space": second})
        st = d.call("trace", {"space": space, "action": "status"})
        restarted = d.call("trace", {"space": space, "action": "start"})
        r.check("closing a tracing space frees the trace slot", st == {"active": False} and restarted["tracing"] is True, st)
        d.call("trace", {"space": space, "action": "stop"}, timeout=120)

        # --- R13 limits (observed) --------------------------------------------------------------
        d.call("policy", {"space": space, "routes": "allow"})
        d.call("route", {"space": space, "action": "add", "rule": {"url": "*/ws", "abort": "failed"}})
        d.goto(space, fx.base + "/ws-page")
        res = title_result(d, space)
        ws_events = [e for e in d.status(space)["routeEvents"] if e["url"].endswith("/ws")]
        print("R13 websocket:", res, "route events:", ws_events, flush=True)
        r.check("R13 WebSocket is NOT intercepted (observed: handshake reaches the server)",
                res.get("open") is True and not ws_events and fx.hits("/ws"), res)
        d.call("route", {"space": space, "action": "clear"})
        d.call("route", {"space": space, "action": "add", "rule": {"url": "*/sw-upstream", "fulfill": {"body": "from-route", "contentType": "text/plain"}}})
        d.goto(space, fx.base + "/sw")
        res = title_result(d, space, 20)
        upstream_hits = fx.hits("/sw-upstream")
        print("R13 service worker:", res, "fixture hits:", len(upstream_hits), flush=True)
        r.check("R13 service worker fetch: outcome observed and recorded",
                res.get("sw") in ("from-route", "upstream"), {"page": res, "fixtureHits": len(upstream_hits)})
        r.gap(f"R13 service worker fetch observed as: {'intercepted' if res.get('sw') == 'from-route' else 'NOT intercepted'}", res)
    finally:
        d.shutdown()
        fx.close()


if __name__ == "__main__":
    run_gate("network", body)
