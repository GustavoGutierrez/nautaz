#!/usr/bin/env python3
"""Gate UC14: two parallel instances with distinct profiles do not leak state.

Two `nautaz serve` daemons start at the same time with distinct persistent profiles and
visit the SAME origin (one local fixture). Instance A writes a cookie (HTTP + JS),
localStorage, IndexedDB, Cache API and registers a service worker, and fetches an
HTTP-cacheable resource. Instance B must see none of it (page probe + server-side
evidence: request cookies, cache hits, service-worker script fetches). Positive
controls prove A really persisted each item. Finally, a third daemon on A's busy
persistent profile must fail with PROFILE_BUSY naming the profile path.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug DISPLAY=${DISPLAY:-:1}
  python3 examples/gate_s2_parallel.py $PWD/target/debug/nautaz
"""
import subprocess
import time

from gate_common import Daemon, Fixture, run_gate, wait_until

WRITE = """<!doctype html><meta charset="utf-8"><title>Write</title><p id="s">writing</p>
<script>
const report = (tag, value) => fetch('/report?tag=' + tag + '&value=' + encodeURIComponent(value));
(async () => {
  document.cookie = 'jscookie=A; max-age=3600; path=/';
  localStorage.setItem('ls', 'A');
  await new Promise((ok, fail) => {
    const req = indexedDB.open('gate', 1);
    req.onupgradeneeded = () => req.result.createObjectStore('kv');
    req.onsuccess = () => { const tx = req.result.transaction('kv', 'readwrite');
      tx.objectStore('kv').put('A', 'k'); tx.oncomplete = ok; tx.onerror = fail; };
    req.onerror = fail;
  });
  try { const c = await caches.open('gate'); await c.put('/cached-item', new Response('A')); report('cacheapi', 'ok'); }
  catch (e) { report('cacheapi', 'error:' + e.name); }
  try { await navigator.serviceWorker.register('/sw.js'); await navigator.serviceWorker.ready; report('sw', 'registered'); }
  catch (e) { report('sw', 'error:' + e.name); }
  await fetch('/cacheable.js');
  report('written', 'A');
  document.getElementById('s').textContent = 'written';
})();
</script>"""

PROBE = """<!doctype html><meta charset="utf-8"><title>Probe</title><p id="s">probing</p>
<script>
const report = (tag, value) => fetch('/report?tag=' + tag + '&value=' + encodeURIComponent(value));
(async () => {
  const who = new URLSearchParams(location.search).get('who');
  const out = {};
  out.cookie = document.cookie;
  out.ls = localStorage.getItem('ls');
  out.idb = await new Promise(ok => {
    const req = indexedDB.open('gate', 1);
    req.onupgradeneeded = () => req.result.createObjectStore('kv');
    req.onsuccess = () => { try { const g = req.result.transaction('kv').objectStore('kv').get('k');
      g.onsuccess = () => ok(g.result === undefined ? null : g.result); g.onerror = () => ok('err'); } catch (e) { ok('err:' + e.name); } };
    req.onerror = () => ok('openerr');
  });
  try { const c = await caches.open('gate'); const m = await c.match('/cached-item'); out.cache = m ? await m.text() : null; }
  catch (e) { out.cache = 'error:' + e.name; }
  try { const regs = await navigator.serviceWorker.getRegistrations(); out.sw = regs.length; }
  catch (e) { out.sw = 'error:' + e.name; }
  out.controlled = !!navigator.serviceWorker.controller;
  await fetch('/cacheable.js');
  report('probe-' + who, JSON.stringify(out));
  document.getElementById('s').textContent = 'probed';
})();
</script>"""

SW = "self.addEventListener('install', e => self.skipWaiting()); self.addEventListener('activate', e => e.waitUntil(clients.claim()));"


def body(session, r):
    pages = {
        "/write": lambda h, q: (200, {"Content-Type": "text/html; charset=utf-8",
                                      "Set-Cookie": "httpcookie=A; Max-Age=3600; Path=/"}, WRITE),
        "/probe": PROBE,
        "/sw.js": lambda h, q: (200, {"Content-Type": "text/javascript", "Cache-Control": "no-store"}, SW),
        "/cacheable.js": lambda h, q: (200, {"Content-Type": "text/javascript", "Cache-Control": "public, max-age=3600"},
                                       "/* cacheable */"),
    }
    fx = Fixture(pages)
    profile_a = session.root / "profile-a"
    profile_b = session.root / "profile-b"
    started = time.monotonic()
    a = Daemon(session, "a", profile=profile_a)
    b = Daemon(session, "b", profile=profile_b)
    ready_a, ready_b = a.ready(), b.ready()
    r.check("UC14 two daemons started simultaneously are both ready",
            ready_a and ready_b, {"a": a.stderr_path.read_text()[-400:], "b": b.stderr_path.read_text()[-400:]})
    print(f"timing: both ready in {time.monotonic() - started:.2f}s")
    try:
        caps_a, caps_b = a.call("capabilities"), b.call("capabilities")
        r.check("UC14 both report persistent profiles with distinct names",
                caps_a["profileMode"] == caps_b["profileMode"] == "persistent"
                and caps_a.get("profileName") != caps_b.get("profileName"),
                {"a": caps_a.get("profileName"), "b": caps_b.get("profileName")})
        sa, sb = a.create_space(), b.create_space()

        # Instance A writes everything.
        a.goto(sa, fx.base + "/write")
        written = wait_until(lambda: fx.events("written"), 15)
        r.check("UC14 A wrote cookie/localStorage/IndexedDB/cache/SW", bool(written), fx.reports)
        r.check("UC14 A Cache API available", fx.events("cacheapi") == ["ok"], fx.events("cacheapi"))
        r.check("UC14 A service worker registered", fx.events("sw") == ["registered"], fx.events("sw"))
        sw_fetches_after_a = len(fx.hits("/sw.js"))
        cacheable_after_a = len(fx.hits("/cacheable.js"))

        # Positive control: A sees its own state.
        a.goto(sa, fx.base + "/probe?who=a")
        probe_a = wait_until(lambda: fx.events("probe-a"), 15)
        import json as _json
        pa = _json.loads(probe_a[0]) if probe_a else {}
        r.check("UC14 control: A sees its cookies", "jscookie=A" in pa.get("cookie", "") and "httpcookie=A" in pa.get("cookie", ""), pa)
        r.check("UC14 control: A sees localStorage", pa.get("ls") == "A", pa)
        r.check("UC14 control: A sees IndexedDB", pa.get("idb") == "A", pa)
        r.check("UC14 control: A sees Cache API entry", pa.get("cache") == "A", pa)
        r.check("UC14 control: A sees its SW registration", pa.get("sw") == 1, pa)
        probe_req_a = [h for h in fx.hits("/probe") if h["query"].get("who") == "a"]
        r.check("UC14 control: A sends its cookie to the server",
                probe_req_a and "httpcookie=A" in probe_req_a[-1]["headers"].get("Cookie", ""), probe_req_a[-1:] )
        r.check("UC14 control: A reuses its HTTP cache for /cacheable.js",
                len(fx.hits("/cacheable.js")) == cacheable_after_a, len(fx.hits("/cacheable.js")) - cacheable_after_a)

        # Instance B, same origin, distinct profile, running in parallel.
        cacheable_before_b = len(fx.hits("/cacheable.js"))
        b.goto(sb, fx.base + "/probe?who=b")
        probe_b = wait_until(lambda: fx.events("probe-b"), 15)
        pb = _json.loads(probe_b[0]) if probe_b else {}
        r.check("UC14 B probe ran", bool(probe_b), fx.reports)
        r.check("UC14 B sees no cookie", pb.get("cookie") == "", pb)
        r.check("UC14 B sees no localStorage", pb.get("ls") is None, pb)
        r.check("UC14 B sees no IndexedDB value", pb.get("idb") is None, pb)
        r.check("UC14 B sees no Cache API entry", pb.get("cache") is None, pb)
        r.check("UC14 B has no SW registration and is not controlled",
                pb.get("sw") == 0 and pb.get("controlled") is False, pb)
        probe_req_b = [h for h in fx.hits("/probe") if h["query"].get("who") == "b"]
        r.check("UC14 B sends no cookie to the server",
                probe_req_b and "Cookie" not in probe_req_b[-1]["headers"], probe_req_b[-1:])
        r.check("UC14 B does not hit A's HTTP cache (server sees a new request)",
                len(fx.hits("/cacheable.js")) == cacheable_before_b + 1,
                len(fx.hits("/cacheable.js")) - cacheable_before_b)
        r.check("UC14 B did not fetch/run A's service worker script",
                len(fx.hits("/sw.js")) == sw_fetches_after_a, len(fx.hits("/sw.js")))

        # A busy persistent profile -> PROFILE_BUSY naming the path.
        third = subprocess.run(
            [str(session.binary), "serve", "--socket", str(session.root / "sockets" / "c.sock"),
             "--profile", str(profile_a)],
            capture_output=True, text=True, timeout=40, env=session.env(),
        )
        r.check("UC14 busy profile -> PROFILE_BUSY", third.returncode != 0 and "PROFILE_BUSY" in third.stderr,
                {"rc": third.returncode, "stderr": third.stderr[-500:]})
        r.check("UC14 PROFILE_BUSY names the profile path", str(profile_a) in third.stderr, third.stderr[-500:])
        r.check("UC14 A survives the rejected third instance", a.call("capabilities")["engine"] == "cef")
    finally:
        a.shutdown()
        b.shutdown()
        fx.close()


if __name__ == "__main__":
    run_gate("uc14-parallel", body)
