#!/usr/bin/env python3
"""Gate: stale refs, changing DOM, overlays covering the target, open shadow DOM.

- Stale refs: a ref whose element was removed/replaced, or whose snapshot revision is
  old, returns STALE_REFERENCE and sends no input.
- Changing DOM: an unrelated ticker mutates the page every 100 ms; refs to a stable
  button should stay actionable (page registry) and the click must land.
- Overlays: a button covered by a fixed overlay. A coordinate click is hit-tested; a
  ref click must not report success while the event lands on the overlay
  (expected: an actionability/hit-test error, or the click reaching the button).
  Hidden (display:none / visibility:hidden) refs must be NO_TARGET.
- Open shadow DOM: snapshot enumerates shadow nodes, click/type by ref inside the
  shadow root, wait by text sees shadow content.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug DISPLAY=${DISPLAY:-:1}
  python3 examples/gate_s2_dom.py $PWD/target/debug/nautaz
"""
import time

from gate_common import Daemon, Fixture, find_node, run_gate, wait_until

REPORT = "<script>const report=(t,v)=>fetch('/report?tag='+t+'&value='+encodeURIComponent(v));</script>"

STALE = """<!doctype html><meta charset="utf-8"><title>Stale</title>""" + REPORT + """
<div id="box"><button id="old" onclick="report('click','old')">Old</button></div>
<button id="swap" onclick="document.getElementById('box').innerHTML='<button id=&quot;fresh&quot; onclick=&quot;report(\\'click\\',\\'fresh\\')&quot;>Old</button>'">Swap</button>
<button id="stable" onclick="report('click','stable')">Stable</button>"""

TICKER = """<!doctype html><meta charset="utf-8"><title>Ticker</title>""" + REPORT + """
<p id="tick">0</p><ul id="feed"></ul>
<button id="target" onclick="report('click','target')">Target</button>
<script>
let n = 0;
setInterval(() => {
  n++; document.getElementById('tick').textContent = String(n);
  const li = document.createElement('li'); li.textContent = 'item ' + n;
  const feed = document.getElementById('feed'); feed.prepend(li);
  if (feed.children.length > 3) feed.lastChild.remove();
  if (n === 60) { const p = document.createElement('p'); p.textContent = 'Milestone reached'; document.body.appendChild(p); }
}, 100);
</script>"""

OVERLAY = """<!doctype html><meta charset="utf-8"><title>Overlay</title>""" + REPORT + """
<style>body{margin:0}#under{position:absolute;left:40px;top:40px;width:160px;height:50px}
#veil{position:fixed;inset:0;background:rgba(0,0,0,.3)}
#modal{position:fixed;left:300px;top:200px;width:200px;height:80px;background:#fff}
#hidden{display:none}#invisible{visibility:hidden}</style>
<button id="under" onclick="report('click','under')">Covered</button>
<button id="hidden" onclick="report('click','hidden')">Hidden</button>
<button id="invisible" onclick="report('click','invisible')">Invisible</button>
<div id="veil" onclick="report('click','veil')"></div>
<div id="modal"><button id="close" onclick="report('click','close');document.getElementById('veil').remove();this.parentNode.remove()">Close</button></div>
<script>document.addEventListener('click', e => report('any', e.target.id || e.target.tagName), true);</script>"""

SHADOW = """<!doctype html><meta charset="utf-8"><title>Shadow</title>""" + REPORT + """
<div id="host"></div>
<script>
const root = document.getElementById('host').attachShadow({mode: 'open'});
root.innerHTML = '<button id="sbtn">Shadow button</button><input id="sin" aria-label="Shadow input"><p id="sout">idle</p>';
root.getElementById('sbtn').addEventListener('click', () => { root.getElementById('sout').textContent = 'Shadow clicked'; report('click','shadow'); });
root.getElementById('sin').addEventListener('input', e => report('sinput', e.target.value));
setTimeout(() => { const p = document.createElement('p'); p.textContent = 'Late shadow text'; root.appendChild(p); }, 600);
</script>"""


def body(session, r):
    fx = Fixture({"/stale": STALE, "/ticker": TICKER, "/overlay": OVERLAY, "/shadow": SHADOW})
    d = Daemon(session)
    assert d.ready(), d.stderr_path.read_text()
    space = d.create_space(800, 600)
    try:
        # ---- stale refs
        d.goto(space, fx.base + "/stale")
        snap = d.call("snapshot", {"space": space})
        old = find_node(snap, path="button#old")
        swap = find_node(snap, path="button#swap")
        stable = find_node(snap, path="button#stable")
        d.call("click", {"space": space, "ref": swap["ref"], "revision": snap["revision"]})
        time.sleep(0.3)
        clicks = len(fx.events("click"))
        stale = d.call("click", {"space": space, "ref": old["ref"], "revision": snap["revision"]}, ok=False)
        r.check("stale: replaced element ref+revision -> STALE_REFERENCE", stale.get("code") == "STALE_REFERENCE", stale)
        stale_norev = d.call("click", {"space": space, "ref": old["ref"]}, ok=False)
        r.check("stale: replaced element ref without revision -> STALE_REFERENCE",
                stale_norev.get("code") == "STALE_REFERENCE", stale_norev)
        time.sleep(0.3)
        r.check("stale: no click sent for stale refs", len(fx.events("click")) == clicks, fx.events("click"))
        old_rev = d.call("click", {"space": space, "ref": stable["ref"], "revision": snap["revision"]}, ok=False)
        r.check("stale: surviving element with old revision -> STALE_REFERENCE",
                old_rev.get("code") == "STALE_REFERENCE", old_rev)
        fresh = d.call("snapshot", {"space": space})
        r.check("stale: fresh snapshot has a new revision and the new element",
                fresh["revision"] > snap["revision"] and find_node(fresh, path="button#fresh") is not None,
                {"rev": [snap["revision"], fresh["revision"]]})
        fresh_btn = find_node(fresh, path="button#fresh")
        d.call("click", {"space": space, "ref": fresh_btn["ref"], "revision": fresh["revision"]})
        r.check("stale: fresh ref click lands", wait_until(lambda: "fresh" in fx.events("click"), 5), fx.events("click"))

        # ---- changing DOM (ticker every 100 ms)
        d.goto(space, fx.base + "/ticker")
        snap = d.call("snapshot", {"space": space})
        target = find_node(snap, path="button#target")
        time.sleep(0.35)
        with_rev = d.try_call("click", {"space": space, "ref": target["ref"], "revision": snap["revision"]})
        r.check("ticker: ref+revision on a mutating page is rejected as STALE_REFERENCE (strict revision)",
                with_rev[0] is False and with_rev[1].get("code") == "STALE_REFERENCE", with_rev)
        no_rev = d.try_call("click", {"space": space, "ref": target["ref"]})
        if no_rev[0]:
            r.check("ticker: ref without revision stays actionable while unrelated DOM mutates", True)
            r.check("ticker: click by ref lands on the stable button",
                    wait_until(lambda: "target" in fx.events("click"), 5), fx.events("click"))
        else:
            # Documented design: the MutationObserver clears the whole registry on ANY mutation.
            r.gap("ticker: any unrelated DOM mutation invalidates every ref (even without revision)", no_rev)
            r.check("ticker: invalidated ref sends no click", "target" not in fx.events("click"), fx.events("click"))
        fresh_hits = 0
        for _ in range(5):
            s = d.call("snapshot", {"space": space, "role": "button"})
            ok, _res = d.try_call("click", {"space": space, "ref": find_node(s, path="button#target")["ref"],
                                            "revision": s["revision"]})
            fresh_hits += ok
        r.check("ticker: snapshot->click(ref+revision) succeeds at least once in 5 tries", fresh_hits >= 1,
                f"{fresh_hits}/5")
        print(f"info: ticker snapshot->click with revision succeeded {fresh_hits}/5")
        waited = d.call("wait", {"space": space, "condition": {"kind": "text", "text": "Milestone reached"}, "timeoutMs": 8000})
        r.check("ticker: wait by text on continuously changing DOM", waited["matched"] is True, waited)

        # ---- overlays and hidden elements
        d.goto(space, fx.base + "/overlay")
        snap = d.call("snapshot", {"space": space})
        under = find_node(snap, path="button#under")
        hidden = find_node(snap, path="button#hidden")
        invisible = find_node(snap, path="button#invisible")
        r.check("overlay: covered button appears in the snapshot", under is not None, [n.get("path") for n in snap["nodes"]])
        r.check("overlay: snapshot marks hidden buttons not visible (or omits them)",
                (hidden is None or hidden.get("visible") is False) and (invisible is None or invisible.get("visible") is False),
                {"hidden": hidden, "invisible": invisible})
        before_any = len(fx.events("any"))
        coord = d.try_call("click", {"space": space, "x": 120, "y": 65})
        time.sleep(0.4)
        landed = fx.events("any")[before_any:]
        r.check("overlay: coordinate click on covered button is hit-tested (NO_TARGET or veil target, never 'under')",
                (not coord[0] and coord[1].get("code") == "NO_TARGET")
                or (coord[0] and coord[1].get("target", {}).get("path") != "button#under"),
                coord)
        r.check("overlay: coordinate click never reaches the covered button", "under" not in fx.events("click"), landed)
        before_any = len(fx.events("any"))
        by_ref = d.try_call("click", {"space": space, "ref": under["ref"], "revision": snap["revision"]})
        time.sleep(0.5)
        landed = fx.events("any")[before_any:]
        reported_under = by_ref[0] and by_ref[1].get("target", {}).get("path") == "button#under"
        honest = (not by_ref[0]) or ("under" in landed)
        r.check("overlay: ref click on covered button does not report success while the event lands on the overlay",
                honest, {"reply": by_ref, "landed": landed, "reportedUnder": reported_under})
        print(f"info: overlay ref click reply ok={by_ref[0]} code={None if by_ref[0] else by_ref[1].get('code')} landed={landed}")
        obscured_by = {} if by_ref[0] else (by_ref[1].get("obscuredBy") or (by_ref[1].get("details") or {}).get("obscuredBy") or {})
        r.check("overlay: ref click fails with TARGET_OBSCURED naming the overlay, and no input reaches the page",
                not by_ref[0] and by_ref[1].get("code") == "TARGET_OBSCURED"
                and obscured_by.get("path") == "div#veil" and not landed,
                {"reply": by_ref, "landed": landed})
        for name, node in (("display:none", hidden), ("visibility:hidden", invisible)):
            if node is None:
                r.check(f"overlay: {name} button is not offered as a ref", True)
                continue
            res = d.try_call("click", {"space": space, "ref": node["ref"]})
            r.check(f"overlay: {name} ref -> NO_TARGET", not res[0] and res[1].get("code") == "NO_TARGET", res)
        snap = d.call("snapshot", {"space": space})
        close = find_node(snap, path="button#close")
        d.call("click", {"space": space, "ref": close["ref"], "revision": snap["revision"]})
        wait_until(lambda: "close" in fx.events("click"), 5)
        snap = d.call("snapshot", {"space": space})
        under = find_node(snap, path="button#under")
        d.call("click", {"space": space, "ref": under["ref"], "revision": snap["revision"]})
        r.check("overlay: after dismissing the modal, the ref click lands on the button",
                wait_until(lambda: "under" in fx.events("click"), 5), fx.events("click"))

        # ---- open shadow DOM
        d.goto(space, fx.base + "/shadow")
        snap = d.call("snapshot", {"space": space})
        sbtn = find_node(snap, name="Shadow button")
        sin = find_node(snap, name="Shadow input")
        r.check("shadow: snapshot enumerates open shadow nodes (flagged)",
                sbtn is not None and sin is not None and bool(sbtn.get("shadow")), {"btn": sbtn, "input": sin})
        d.call("click", {"space": space, "ref": sbtn["ref"], "revision": snap["revision"]})
        r.check("shadow: click by ref inside shadow root lands", wait_until(lambda: "shadow" in fx.events("click"), 5),
                fx.events("click"))
        snap = d.call("snapshot", {"space": space})
        sin = find_node(snap, name="Shadow input")
        typed = d.try_call("type", {"space": space, "ref": sin["ref"], "revision": snap["revision"], "text": "sombra"})
        r.check("shadow: type by ref inside shadow root", typed[0] and wait_until(lambda: "sombra" in fx.events("sinput"), 5),
                {"reply": typed, "events": fx.events("sinput")})
        seen = d.call("snapshot", {"space": space, "text": "Shadow clicked"})
        r.check("shadow: control - snapshot finds the updated shadow text", seen["count"] >= 1,
                [n.get("name") for n in seen["nodes"]])
        shadow_text = d.try_call("wait", {"space": space, "condition": {"kind": "text", "text": "Shadow clicked"}, "timeoutMs": 3000})
        r.check("shadow: wait by text sees shadow content", shadow_text[0] and shadow_text[1].get("matched") is True, shadow_text)
        late = d.try_call("wait", {"space": space, "condition": {"kind": "text", "text": "Late shadow text"}, "timeoutMs": 3000})
        r.check("shadow: wait by text sees content added to the shadow root later", late[0] and late[1].get("matched") is True, late)
        role = d.try_call("wait", {"space": space, "condition": {"kind": "role", "role": "button", "name": "Shadow button"}, "timeoutMs": 2000})
        r.check("shadow: wait by role+name sees shadow button", role[0] and role[1].get("matched") is True, role)
        sel = d.try_call("wait", {"space": space, "condition": {"kind": "selector", "selector": "#sbtn"}, "timeoutMs": 1000})
        if sel[0] and sel[1].get("matched"):
            r.check("shadow: wait by selector pierces shadow root", True)
        else:
            r.gap("shadow: wait by selector does not pierce shadow roots (document.querySelector)", sel)
    finally:
        d.shutdown()
        fx.close()


if __name__ == "__main__":
    run_gate("dom-refs-overlay-shadow", body)
