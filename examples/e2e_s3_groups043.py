#!/usr/bin/env python3
"""Spec 043-A E2E: review groups, viewport presets and scroll/URL sync (real CEF,
headless, local fixtures only, no network).

  G1  capabilities: `group` command and its limits; presets list with the defaults.
  G2  one `group create` from the three presets opens three spaces; each page sees its own
      CSS viewport, devicePixelRatio and touch (in the page and in `status`).
  G3  an edited preset is saved (`viewports.json` 0600), survives a restart of the daemon
      and the next group reproduces it; `resetPresets` brings the defaults back.
  G4  over the 8-space limit the group is refused before creating anything (how many fit).
  G5  `group navigate` with a lease held on one member: per-member results, the leased one
      fails with LEASE_REQUIRED and passes with its token.
  G6  URL sync: a link followed in the leader is repeated in the others; page input
      (typing) stays in its own space.
  G7  scroll sync by anchor: pages with ids, different section heights per viewport; the
      followers show the same section at the same offset.
  G8  scroll sync by fraction: no ids, different document heights; followers land on the
      same fraction of their own range. No bounce: the positions stay put afterwards.
  G9  a scroll before sync was on is not replayed (generation bump resets baselines);
      turning sync off restores independent control (scroll and URL).
  G11 SPA shell (the document does not scroll, a `main` with overflow:auto does): the
      dominant container is synced by anchor (same section, same offset from the
      container's top) and by fraction without ids; the documents never move; no bounce.
  G12 measured limit: a scroller inside an iframe (same-origin app shell) is not synced.
  G13 input on the leader while scroll and URL sync are on (`scrollBy`, `touch` swipe,
      `click`): none fails with PROBE_FAILED (the sync probes and the command's own probe
      each keep their reply; the window variant, where it was seen, is U7 in
      `e2e_s3_groups_ui.py`).
  G10 closing the leader promotes the next member; closing down to one dissolves the group
      and leaves the last space open. `dissolve` keeps or closes the spaces.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s3_groups043.py $PWD/target/debug/nautaz
"""
import argparse
import http.server
import json
import os
import pathlib
import shutil
import stat
import sys
import tempfile
import threading
import time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from e2e_s3_canopy import App, Results, code, ok, result  # noqa: E402

PROBE = """<!doctype html><html lang=es><meta charset=utf-8>
<meta name=viewport content='width=device-width'><title>probe</title>
<body style="margin:0;font:16px sans-serif">
<p>Probe __PAGE__</p><a id=next href="/probe?page=__NEXT__">Siguiente</a>
<input id=field>
<script>
const show = () => { document.title = 'w=' + innerWidth + ';h=' + innerHeight + ';dpr=' +
  devicePixelRatio + ';touch=' + navigator.maxTouchPoints + ';coarse=' +
  matchMedia('(pointer: coarse)').matches + ';page=__PAGE__;field=' +
  document.getElementById('field').value; };
show(); addEventListener('resize', show);
document.getElementById('field').addEventListener('input', show);
</script>"""

# Sections with ids; their height depends on the viewport width, so the same section sits
# at a different document position in every member.
ANCHORS = """<!doctype html><html lang=es><meta charset=utf-8>
<meta name=viewport content='width=device-width'><title>anchors</title>
<style>body{margin:0;font:16px sans-serif} section{height:calc(40vw + 300px);
border-bottom:1px solid #ccc}</style><body>
__SECTIONS__
<script>
const show = () => {
  // The section closest to the top of the viewport (the rule of the sync anchor).
  let anchor = '-', off = 0, best = Infinity;
  for (const s of document.querySelectorAll('section')) {
    const r = s.getBoundingClientRect();
    if (r.bottom <= 0 || r.top >= innerHeight) continue;
    if (Math.abs(r.top) < best) { best = Math.abs(r.top); anchor = s.id; off = Math.round(r.top); }
  }
  document.title = 'y=' + Math.round(scrollY) + ';anchor=' + anchor + ';off=' + off +
    ';max=' + (document.documentElement.scrollHeight - document.documentElement.clientHeight);
};
show(); addEventListener('scroll', show);
</script>"""

# No ids at all: the document height depends on the width (fraction fallback).
PLAIN = """<!doctype html><html lang=es><meta charset=utf-8>
<meta name=viewport content='width=device-width'><title>plain</title>
<style>body{margin:0} div{height:400vw;background:linear-gradient(#fff,#ddd)}</style>
<body><div></div>
<script>
const show = () => { const max = document.documentElement.scrollHeight -
  document.documentElement.clientHeight;
  document.title = 'y=' + Math.round(scrollY) + ';max=' + max; };
show(); addEventListener('scroll', show);
</script>"""


# SPA shell: html/body do not scroll; <main> (flex:1, overflow:auto) is the scroller. The
# header height and the section heights depend on the width, like a real responsive app.
SPA = """<!doctype html><html lang=es><meta charset=utf-8>
<meta name=viewport content='width=device-width'><title>spa</title>
<style>html,body{margin:0;height:100%;overflow:hidden;font:16px sans-serif}
.shell{display:flex;flex-direction:column;height:100vh}
header{flex:none;height:calc(40px + 2vw);background:#103e48;color:#fff}
main{flex:1;overflow-y:auto}
section{height:calc(40vw + 300px);border-bottom:1px solid #ccc}
.plain{height:400vw;background:linear-gradient(#fff,#ddd)}</style>
<div class=shell><header>App</header><main>__SECTIONS__</main></div>
<script>
const main = document.querySelector('main');
const show = () => {
  const top = main.getBoundingClientRect().top;
  let anchor = '-', off = 0, best = Infinity;
  for (const s of main.querySelectorAll('section[id]')) {
    const r = s.getBoundingClientRect();
    if (r.bottom <= top || r.top >= innerHeight) continue;
    if (Math.abs(r.top - top) < best) { best = Math.abs(r.top - top); anchor = s.id; off = Math.round(r.top - top); }
  }
  document.title = 'y=' + Math.round(main.scrollTop) + ';anchor=' + anchor + ';off=' + off +
    ';max=' + (main.scrollHeight - main.clientHeight) + ';doc=' + Math.round(scrollY);
};
show(); main.addEventListener('scroll', show);
</script>"""


# Spec 043-A limit (measured): an app shell whose scroller is a same-origin iframe. The
# inner document reports its scroll in the top title (same origin, so it may).
SPAFRAME = """<!doctype html><html lang=es><meta charset=utf-8><title>y=0</title>
<style>html,body{margin:0;height:100%;overflow:hidden}
iframe{display:block;width:100%;height:100vh;border:0}</style>
<iframe src="/inner" title="app"></iframe>"""

INNER = """<!doctype html><html lang=es><meta charset=utf-8>
<style>body{margin:0;font:16px sans-serif}section{height:600px;border-bottom:1px solid #ccc}</style>
__SECTIONS__
<script>
const show = () => { parent.document.title = 'y=' + Math.round(scrollY) +
  ';max=' + (document.documentElement.scrollHeight - innerHeight); };
show(); addEventListener('scroll', show);
</script>"""


def serve():
    class Handler(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            path, _, query = self.path.partition("?")
            params = dict(p.split("=", 1) for p in query.split("&") if "=" in p)
            if path == "/probe":
                page = int(params.get("page", "1"))
                body = PROBE.replace("__PAGE__", str(page)).replace("__NEXT__", str(page + 1))
            elif path == "/anchors":
                sections = "\n".join(f"<section id=s{i}><h2>Sección {i}</h2></section>" for i in range(1, 21))
                body = ANCHORS.replace("__SECTIONS__", sections)
            elif path == "/plain":
                body = PLAIN
            elif path == "/spaframe":
                body = SPAFRAME
            elif path == "/inner":
                body = INNER.replace("__SECTIONS__", "\n".join(
                    f"<section id=s{i}><h2>Sección {i}</h2></section>" for i in range(1, 21)))
            elif path == "/spa":
                if params.get("ids") == "0":
                    sections = "<div class=plain></div>"
                else:
                    sections = "\n".join(f"<section id=s{i}><h2>Sección {i}</h2></section>"
                                         for i in range(1, 21))
                body = SPA.replace("__SECTIONS__", sections)
            else:
                self.send_response(404)
                self.end_headers()
                return
            data = body.encode()
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        def log_message(self, *_):
            pass

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server


def fields(title):
    return dict(part.split("=", 1) for part in (title or "").split(";") if "=" in part)


def title_of(app, space):
    return fields(app.call("status", {"space": space}).get("title"))


def wait_title(app, space, predicate, timeout=6.0):
    end = time.monotonic() + timeout
    last = {}
    while time.monotonic() < end:
        last = title_of(app, space)
        if predicate(last):
            return True, last
        time.sleep(0.15)
    return False, last


INPUT_WHILE_SYNCED = 45


def input_while_synced(app, space, count):
    """`scrollBy`, `touch` swipe and `click` in turn on one synced member; the PROBE_FAILED
    replies (a click on an empty point may answer NO_TARGET, that is the page)."""
    failures = []
    for i in range(count):
        kind = i % 3
        if kind == 0:
            method, params = "scrollBy", {"space": space, "deltaY": 300 if (i // 3) % 4 < 3 else -600}
        elif kind == 1:
            method, params = "touch", {"space": space, "gesture": {
                "kind": "swipe", "from": {"x": 200, "y": 600}, "to": {"x": 200, "y": 350},
                "durationMs": 200, "steps": 8}}
        else:
            method, params = "click", {"space": space, "x": 30, "y": 20}
        reply = app.raw(method, params)
        if (reply.get("error") or {}).get("code") == "PROBE_FAILED":
            failures.append((method, reply.get("error")))
    return failures


def group(app, **params):
    return app.raw("group", params, timeout=90)


def load(app, space):
    app.call("wait", {"space": space, "condition": {"kind": "load"}, "timeoutMs": 30000}, timeout=40)


def members(view):
    return [m["space"] for m in view["members"]]


def open_spaces(app):
    return len(app.call("space.list"))


def close_all(app):
    for space in app.call("space.list"):
        sid = space.get("id") or space.get("space")
        app.raw("space.close", {"space": sid})
    time.sleep(0.5)


def run(app, base, r, work):
    caps = app.call("capabilities")
    cap = caps.get("group", {})
    r.check("G1 capabilities: group command, 2-4 members, MCP split workspace/act without preset edits",
            "group" in caps.get("commands", []) and cap.get("minMembers") == 2
            and cap.get("maxMembers") == 4
            and cap.get("mcp") == {"workspace": ["create", "list", "status", "dissolve", "presets"],
                                   "act": ["navigate", "sync", "update"]}, json.dumps(cap)[:400])
    presets = result(group(app, action="presets")).get("presets", [])
    by_id = {p["id"]: p["preset"] for p in presets}
    r.check("G1 default presets mobile 390x844 dpr3 touch, tablet 820x1180 dpr2 touch, desktop 1440x900 dpr1",
            by_id.get("mobile") == {"width": 390, "height": 844, "dpr": 3.0, "touch": True}
            and by_id.get("tablet") == {"width": 820, "height": 1180, "dpr": 2.0, "touch": True}
            and by_id.get("desktop") == {"width": 1440, "height": 900, "dpr": 1.0, "touch": False}, presets)

    # G2: one click, three spaces with their own viewport, DPR and touch.
    reply = group(app, action="create", presets=["mobile", "tablet", "desktop"], url=f"{base}/probe?page=1")
    if not r.check("G2 group create from the three presets", ok(reply), reply):
        return
    view = result(reply)["group"]
    spaces = members(view)
    r.check("G2 three members, leader = first, sync off by default",
            len(spaces) == 3 and view["leader"] == spaces[0]
            and view["sync"] == {"scroll": False, "navigation": False, "mode": "independent"}, view)
    r.check("G2 navigation reported per member", [m["ok"] for m in result(reply).get("navigation", [])] == [True] * 3,
            result(reply).get("navigation"))
    for space in spaces:
        load(app, space)
    time.sleep(0.5)
    expected = [("mobile", 390, 844, 3, 1), ("tablet", 820, 1180, 2, 1), ("desktop", 1440, 900, 1, 0)]
    for space, (name, w, h, dpr, touch) in zip(spaces, expected):
        page = title_of(app, space)
        r.check(f"G2 [{name}] page sees {w}x{h} dpr{dpr} maxTouchPoints>0={bool(touch)}",
                page.get("w") == str(w) and page.get("h") == str(h) and float(page.get("dpr", 0)) == dpr
                and (int(page.get("touch", "0")) > 0) == bool(touch), page)
    st = result(group(app, action="status", group=view["id"]))
    r.check("G2 group status lists each member's viewport, DPR and touch",
            [(m["viewport"]["width"], m["dpr"], m["touch"]) for m in st.get("members", [])]
            == [(390, 3.0, True), (820, 2.0, True), (1440, 1.0, False)], st.get("members"))
    status = app.call("status", {"space": spaces[0]})
    r.check("G2 status of a member names its group and leadership",
            status.get("group") == {"id": view["id"], "leader": True}, status.get("group"))
    close_all(app)

    # G3: edit a preset, restart, reproduce.
    reply = group(app, action="setPreset", id="mobile",
                  preset={"width": 412, "height": 915, "dpr": 2.625, "touch": True})
    saved = work / "config" / "viewports.json"
    r.check("G3 setPreset saves viewports.json (0600)",
            ok(reply) and saved.exists() and stat.S_IMODE(saved.stat().st_mode) == 0o600, reply)
    app.call("shutdown")
    app.process.wait(timeout=30)
    app2 = App(app.binary, work, app.env)
    if not r.check("G3 daemon restarts", app2.wait_ready()):
        return app2
    app = app2
    presets = {p["id"]: p for p in result(group(app, action="presets")).get("presets", [])}
    r.check("G3 the edited preset survives the restart (saved:true)",
            presets["mobile"]["preset"]["width"] == 412 and presets["mobile"]["saved"] is True
            and presets["tablet"]["saved"] is False, presets.get("mobile"))
    reply = group(app, action="create", presets=["mobile", "desktop"], url=f"{base}/probe?page=1")
    spaces = members(result(reply)["group"]) if ok(reply) else []
    if spaces:
        load(app, spaces[0])
        time.sleep(0.4)
    page = title_of(app, spaces[0]) if spaces else {}
    r.check("G3 the next group reproduces the saved dimensions (412x915 dpr2.625)",
            page.get("w") == "412" and page.get("h") == "915" and float(page.get("dpr", 0)) == 2.625, page)
    reply = group(app, action="resetPresets")
    r.check("G3 resetPresets restores the defaults and removes the file",
            ok(reply) and not saved.exists()
            and result(reply)["presets"][0]["preset"]["width"] == 390, reply)
    close_all(app)

    # G4: over the limit nothing is created.
    for _ in range(6):
        app.call("space.create", {"viewport": {"width": 800, "height": 600}})
    before = open_spaces(app)
    reply = group(app, action="create", presets=["mobile", "tablet", "desktop"])
    details = reply.get("error") or {}
    r.check("G4 over the limit: SPACE_LIMIT says how many fit and what to close",
            code(reply) == "SPACE_LIMIT" and details.get("fits") == 2 and details.get("closeToFit") == 1
            and "2" in reply["error"]["message"], reply)
    r.check("G4 no space was created", open_spaces(app) == before == 6, (before, open_spaces(app)))
    close_all(app)

    # G5: group navigate with a lease on one member.
    view = result(group(app, action="create", presets=["mobile", "tablet", "desktop"]))["group"]
    spaces = members(view)
    lease = app.call("space.claim", {"space": spaces[1], "owner": "e2e"})
    token = lease.get("lease") or lease.get("token")
    reply = group(app, action="navigate", group=view["id"], url=f"{base}/probe?page=7")
    res = result(reply)
    per = {m["space"]: m for m in res.get("members", [])}
    r.check("G5 group navigate: per-member results, leased member LEASE_REQUIRED, others ok",
            ok(reply) and res.get("succeeded") == 2 and res.get("failed") == 1
            and per[spaces[1]]["ok"] is False and per[spaces[1]]["error"]["code"] == "LEASE_REQUIRED"
            and per[spaces[0]]["ok"] and per[spaces[2]]["ok"], res)
    reply = group(app, action="navigate", group=view["id"], url=f"{base}/probe?page=8",
                  leases={spaces[1]: token})
    r.check("G5 with the member's lease every member navigates", ok(reply) and result(reply).get("failed") == 0, reply)
    app.call("space.release", {"space": spaces[1], "lease": token})
    for space in spaces:
        load(app, space)

    # G6: URL sync by following a link in the leader; typing stays local.
    reply = group(app, action="sync", group=view["id"], navigation=True)
    r.check("G6 navigation sync on", ok(reply) and result(reply)["group"]["sync"]["navigation"] is True, reply)
    time.sleep(5.3)  # past the quiet window of our own `group navigate`
    app.call("click", {"space": spaces[0], "locator": {"selector": "#next"}})
    synced = [wait_title(app, s, lambda t: t.get("page") == "9", 8)[0] for s in spaces]
    r.check("G6 a link followed in the leader is repeated in the other members", all(synced), synced)
    app.call("click", {"space": spaces[0], "locator": {"selector": "#field"}})
    app.call("type", {"space": spaces[0], "text": "solo aquí"})
    time.sleep(0.6)
    r.check("G6 page input stays in its own space",
            title_of(app, spaces[0]).get("field") == "solo aquí"
            and all(title_of(app, s).get("field") == "" for s in spaces[1:]),
            [title_of(app, s) for s in spaces])
    reply = app.raw("navigate", {"space": spaces[2], "url": f"{base}/probe?page=20"})
    others = (result(reply).get("group") or {}).get("members", [])
    r.check("G6 a navigate on a member reports the propagation per member",
            ok(reply) and sorted(m["space"] for m in others) == sorted(spaces[:2])
            and all(m["ok"] for m in others), result(reply).get("group"))

    # G7: anchors. Turn URL sync off first so each member loads the fixture itself.
    group(app, action="sync", group=view["id"], navigation=False)
    for space in spaces:
        app.call("navigate", {"space": space, "url": f"{base}/anchors"})
        load(app, space)
    time.sleep(0.5)
    reply = group(app, action="sync", group=view["id"], scroll=True)
    r.check("G7 scroll sync on", ok(reply) and result(reply)["group"]["sync"]["scroll"] is True, reply)
    time.sleep(0.4)
    leader_top = title_of(app, spaces[0])
    app.call("scrollTo", {"space": spaces[0], "y": 2315})
    ok_leader, leader = wait_title(app, spaces[0], lambda t: t.get("anchor") not in (None, "-", "s1"), 3)
    followers = [wait_title(app, s, lambda t: t.get("anchor") == leader.get("anchor")
                            and abs(int(t["off"]) - int(leader.get("off", 0))) <= 2, 5)
                 for s in spaces[1:]]
    r.check("G7 followers show the same section at the same offset (anchor)",
            ok_leader and all(f[0] for f in followers),
            {"before": leader_top, "leader": leader, "followers": [f[1] for f in followers]})
    r.check("G7 the followers' document positions differ (anchor, not pixels)",
            len({f[1].get("y") for f in followers} | {leader.get("y")}) == 3, [f[1] for f in followers])
    stats = result(group(app, action="status", group=view["id"]))["group"]["stats"]["scroll"]
    r.check("G7 stats count anchor applies", stats.get("anchor", 0) >= 2 and stats.get("lastMethod") == "anchor", stats)

    # G8: fraction fallback with different heights; then no bounce.
    group(app, action="sync", group=view["id"], scroll=False)
    for space in spaces:
        app.call("navigate", {"space": space, "url": f"{base}/plain"})
        load(app, space)
    time.sleep(0.5)
    group(app, action="sync", group=view["id"], scroll=True)
    time.sleep(0.4)
    lead = title_of(app, spaces[0])
    app.call("scrollTo", {"space": spaces[0], "y": int(int(lead["max"]) * 0.5)})
    _, lead = wait_title(app, spaces[0], lambda t: int(t.get("y", 0)) > 0, 3)
    fraction = int(lead["y"]) / max(1, int(lead["max"]))

    def at_fraction(t):
        return "max" in t and abs(int(t["y"]) - fraction * int(t["max"])) <= 3

    followers = [wait_title(app, s, at_fraction, 5) for s in spaces[1:]]
    r.check("G8 followers land on the same fraction of their own range",
            all(f[0] for f in followers) and len({f[1]["max"] for f in followers} | {lead["max"]}) == 3,
            {"leader": lead, "followers": [f[1] for f in followers]})
    snapshot = [title_of(app, s).get("y") for s in spaces]
    time.sleep(1.5)
    r.check("G8 no bounce: every position stays put once followed",
            [title_of(app, s).get("y") for s in spaces] == snapshot, snapshot)
    stats = result(group(app, action="status", group=view["id"]))["group"]["stats"]["scroll"]
    r.check("G8 echoes of our own scrolls are suppressed, fraction used",
            stats.get("echoesSuppressed", 0) >= 2 and stats.get("lastMethod") == "fraction", stats)
    # A follower scrolled by the person leads too (any member can move the group).
    app.call("scrollTo", {"space": spaces[2], "y": 0})
    back = [wait_title(app, s, lambda t: t.get("y") == "0", 5)[0] for s in spaces[:2]]
    r.check("G8 a member that is not the leader also moves the group", all(back), back)

    # G9: scroll done while sync was off is not replayed; off = independent.
    group(app, action="sync", group=view["id"], scroll=False)
    app.call("scrollTo", {"space": spaces[0], "y": 700})
    time.sleep(0.8)
    r.check("G9 sync off: the others do not follow",
            all(title_of(app, s).get("y") == "0" for s in spaces[1:]), [title_of(app, s) for s in spaces])
    gen_before = result(group(app, action="status", group=view["id"]))["group"]["generation"]
    group(app, action="sync", group=view["id"], scroll=True)
    gen_after = result(group(app, action="status", group=view["id"]))["group"]["generation"]
    time.sleep(1.0)
    r.check("G9 turning sync on bumps the generation and replays nothing",
            gen_after > gen_before and all(title_of(app, s).get("y") == "0" for s in spaces[1:]),
            (gen_before, gen_after, [title_of(app, s) for s in spaces]))
    reply = group(app, action="sync", group=view["id"], scroll=False, navigation=False)
    nav = app.raw("navigate", {"space": spaces[0], "url": f"{base}/probe?page=30"})
    load(app, spaces[0])
    time.sleep(0.8)
    r.check("G9 navigation sync off: a member navigates alone",
            ok(nav) and "group" not in result(nav) and title_of(app, spaces[1]).get("page") is None,
            [title_of(app, s) for s in spaces])

    # G11: SPA shell, the dominant inner container is the scroller.
    for space in spaces:
        app.call("navigate", {"space": space, "url": f"{base}/spa"})
        load(app, space)
    time.sleep(0.5)
    group(app, action="sync", group=view["id"], scroll=True)
    time.sleep(0.4)
    app.call("scrollBy", {"space": spaces[0], "deltaY": 2300})
    ok_leader, leader = wait_title(app, spaces[0], lambda t: t.get("anchor") not in (None, "-", "s1"), 3)
    followers = [wait_title(app, s, lambda t: t.get("anchor") == leader.get("anchor")
                            and abs(int(t["off"]) - int(leader.get("off", 0))) <= 2, 5)
                 for s in spaces[1:]]
    r.check("G11 SPA: followers show the same section at the same offset in their main container",
            ok_leader and all(f[0] for f in followers),
            {"leader": leader, "followers": [f[1] for f in followers]})
    r.check("G11 SPA: the containers moved, the documents did not",
            all(int(f[1].get("y", 0)) > 0 and f[1].get("doc") == "0" for f in followers)
            and leader.get("doc") == "0", [f[1] for f in followers])
    stats = result(group(app, action="status", group=view["id"]))["group"]["stats"]["scroll"]
    r.check("G11 SPA: anchor method on the container", stats.get("lastMethod") == "anchor", stats)
    snapshot = [title_of(app, s).get("y") for s in spaces]
    time.sleep(1.5)
    r.check("G11 SPA: no bounce", [title_of(app, s).get("y") for s in spaces] == snapshot, snapshot)
    group(app, action="sync", group=view["id"], scroll=False)
    for space in spaces:
        app.call("navigate", {"space": space, "url": f"{base}/spa?ids=0"})
        load(app, space)
    time.sleep(0.5)
    group(app, action="sync", group=view["id"], scroll=True)
    time.sleep(0.4)
    lead = title_of(app, spaces[0])
    app.call("scrollBy", {"space": spaces[0], "deltaY": int(int(lead.get("max", 0)) * 0.4)})
    _, lead = wait_title(app, spaces[0], lambda t: int(t.get("y", 0)) > 0, 3)
    fraction = int(lead["y"]) / max(1, int(lead["max"]))
    followers = [wait_title(app, s, lambda t: "max" in t
                            and abs(int(t["y"]) - fraction * int(t["max"])) <= 3, 5) for s in spaces[1:]]
    r.check("G11 SPA without ids: followers land on the same fraction of their container",
            all(f[0] for f in followers), {"leader": lead, "followers": [f[1] for f in followers]})
    group(app, action="sync", group=view["id"], scroll=False)

    # G12 (documented limit): a scroller inside an iframe is not synced; measured here.
    for space in spaces:
        app.call("navigate", {"space": space, "url": f"{base}/spaframe"})
        load(app, space)
    time.sleep(0.8)
    group(app, action="sync", group=view["id"], scroll=True)
    time.sleep(0.4)
    for _ in range(6):
        app.raw("wheel", {"space": spaces[0], "x": 120, "y": 200, "deltaY": -400})  # wheel: positive = up
        time.sleep(0.15)
    moved, lead = wait_title(app, spaces[0], lambda t: int(t.get("y", 0)) > 0, 3)
    time.sleep(1.5)
    still = [title_of(app, s).get("y") for s in spaces[1:]]
    r.check("G12 iframe shell (measured limit): the leader's iframe scrolls, followers stay at 0",
            moved and all(y == "0" for y in still), {"leader": lead, "followers": still})
    group(app, action="sync", group=view["id"], scroll=False)

    # G13: page input on the leader while the group syncs it.
    for space in spaces:
        app.call("navigate", {"space": space, "url": f"{base}/anchors"})
        load(app, space)
    group(app, action="sync", group=view["id"], scroll=True, navigation=True)
    failures = input_while_synced(app, spaces[0], INPUT_WHILE_SYNCED)
    r.check(f"G13 {INPUT_WHILE_SYNCED} scrollBy/touch/click on the synced leader: 0 PROBE_FAILED",
            not failures, failures[:5])
    group(app, action="sync", group=view["id"], scroll=False, navigation=False)

    # G10: leader removal and dissolution.
    app.call("space.close", {"space": spaces[0]})
    time.sleep(0.5)
    st = group(app, action="status", group=view["id"])
    r.check("G10 closing the leader promotes the next member",
            ok(st) and result(st)["group"]["leader"] == spaces[1] and members(result(st)["group"]) == spaces[1:], st)
    app.call("space.close", {"space": spaces[1]})
    time.sleep(0.5)
    st = group(app, action="status", group=view["id"])
    remaining = [s.get("id") for s in app.call("space.list")]
    r.check("G10 one member left: the group is dissolved, the last space stays open",
            code(st) == "UNKNOWN_GROUP" and spaces[2] in remaining, (st, remaining))
    close_all(app)
    view = result(group(app, action="create", presets=["mobile", "desktop"]))["group"]
    reply = group(app, action="dissolve", group=view["id"])
    r.check("G10 dissolve keeps the spaces open", ok(reply) and open_spaces(app) == 2, reply)
    view = result(group(app, action="create", presets=["tablet", "desktop"]))["group"]
    reply = group(app, action="dissolve", group=view["id"], close=True)
    time.sleep(0.5)
    r.check("G10 dissolve close:true closes them", ok(reply) and open_spaces(app) == 2, (reply, open_spaces(app)))
    return app


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    args = parser.parse_args()
    binary = str(pathlib.Path(args.binary).resolve())
    work = pathlib.Path(tempfile.mkdtemp(prefix="nautaz-e2e-043a-"))
    env = dict(os.environ)
    env["NAUTAZ_ARTIFACTS"] = str(work / "artifacts")
    env["NAUTAZ_CONFIG_DIR"] = str(work / "config")
    env.setdefault("LD_LIBRARY_PATH", str(pathlib.Path(binary).parent))
    server = serve()
    base = f"http://127.0.0.1:{server.server_address[1]}"
    r = Results()
    app = App(binary, work, env)
    app.binary, app.env = binary, env
    try:
        if not r.check("G0 headless daemon ready", app.wait_ready()):
            print((work / "nautaz.err").read_text()[-3000:])
            return 1
        app = run(app, base, r, work) or app
    finally:
        app.stop()
        server.shutdown()
        shutil.rmtree(work, ignore_errors=True)
    print(f"\n{r.passed} PASS / {r.failed} FAIL")
    return 0 if r.failed == 0 else 1


if __name__ == "__main__":
    sys.exit(main())
