#!/usr/bin/env python3
"""Spec 007 stable refs E2E with real CEF and local fixtures.

Refs are bound to element identity: without `revision` a ref stays valid while its element
stays connected to the same live document, also when the page mutates elsewhere or the
element itself (attribute, class, text). It becomes STALE_REFERENCE, with no input sent,
when the element is removed or replaced, when the document navigates or when the frame is
gone. `revision` keeps the strict rule: any mutation after the snapshot is stale. The same
element keeps the same ref across snapshots, a `plan` chains clicks by ref on a page that
mutates after each click, and the same rules hold inside a same-origin iframe, an open
shadow root and a cross-origin frame (`f<n>:r<m>`). Hit-testing still applies.

Effects are verified from the fixture (`/report`), never inferred from the reply.
Runs on the existing display with `serve` (no window); never pass --xephyr.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  export DISPLAY=${DISPLAY:-:1}
  python3 examples/e2e_s2_refs007.py $PWD/target/debug/nautaz
"""
import time

from gate_common import Daemon, Fixture, run_gate, wait_until

REPORT = """<script>
const report = (tag, value) => fetch('/report?tag=' + tag + '&value=' + encodeURIComponent(value));
document.addEventListener('click', e => report('anyclick', e.target.id || e.target.tagName), true);
const mark = (el) => {
  el.setAttribute('data-tampered', String(Number(el.getAttribute('data-tampered') || 0) + 1));
  el.classList.toggle('hit');
  el.textContent = el.textContent.replace(/ \\*+$/, '') + ' *';
};
const wire = (root, ids, prefix) => {
  for (const id of ids) {
    root.getElementById(id).addEventListener('click', e => {
      const el = e.currentTarget;
      mark(el);
      report(prefix + id, el.getAttribute('data-tampered'));
    });
  }
};
const replaceVictim = (root, id, tag) => {
  const old = root.getElementById(id);
  const clone = old.cloneNode(true);
  clone.setAttribute('data-gen', String(Number(old.getAttribute('data-gen')) + 1));
  clone.addEventListener('click', () => report(tag, clone.getAttribute('data-gen')));
  old.replaceWith(clone);
  report(tag + 'replaced', clone.getAttribute('data-gen'));
};
const ticker = (el) => setInterval(() => { el.textContent = String(Number(el.textContent) + 1); }, 80);
</script>"""

STYLE = """<style>body{margin:0;font:16px sans-serif}
.b{position:absolute;left:20px;width:180px;height:36px;font:inherit}
.r{left:240px}</style>"""

MUT = """<!doctype html><meta charset="utf-8"><title>Mut</title>""" + STYLE + REPORT + """
<style>#cover{position:absolute;left:0;top:60px;width:220px;height:46px;background:rgba(0,0,0,.4);display:none}</style>
<button id="a" class="b" style="top:10px">Alpha</button>
<button id="b" class="b" style="top:60px">Beta</button>
<button id="c" class="b" style="top:110px">Gamma</button>
<button id="victim" class="b" data-gen="1" style="top:160px">Victim</button>
<button id="gone" class="b" style="top:210px">Gone</button>
<input id="name" class="b" aria-label="Name" style="top:260px">
<button id="replace" class="b r" style="top:10px">Replace victim</button>
<button id="remove" class="b r" style="top:60px">Remove gone</button>
<button id="stop" class="b r" style="top:110px">Stop ticker</button>
<button id="coverbtn" class="b r" style="top:160px">Cover beta</button>
<button id="far" class="b" style="top:2400px">Far away</button>
<p id="tick" style="position:absolute;left:460px;top:10px">0</p>
<p id="status" style="position:absolute;left:460px;top:60px">idle</p>
<div style="height:2600px"></div>
<div id="cover"></div>
<script>
wire(document, ['a', 'b', 'c', 'gone', 'far'], '');
document.getElementById('victim').addEventListener('click', e => report('victim', e.currentTarget.getAttribute('data-gen')));
document.getElementById('replace').addEventListener('click', () => replaceVictim(document, 'victim', 'victim'));
document.getElementById('remove').addEventListener('click', () => { document.getElementById('gone').remove(); report('removed', '1'); });
document.getElementById('name').addEventListener('input', e => {
  document.getElementById('status').textContent = 'typed ' + e.target.value.length;
  report('name', e.target.value);
});
const timer = ticker(document.getElementById('tick'));
document.getElementById('stop').addEventListener('click', () => { clearInterval(timer); report('stopped', '1'); });
document.getElementById('coverbtn').addEventListener('click', () => {
  document.getElementById('cover').style.display = 'block'; report('covered', '1');
});
</script>"""

CHAIN = """<!doctype html><meta charset="utf-8"><title>Chain</title>""" + STYLE + REPORT + """
<button id="s1" class="b" style="top:10px">Step one</button>
<button id="s2" class="b" style="top:60px">Step two</button>
<button id="s3" class="b" style="top:110px">Step three</button>
<ol id="log" style="position:absolute;left:260px;top:10px"></ol>
<script>
for (const id of ['s1', 's2', 's3']) {
  document.getElementById(id).addEventListener('click', e => {
    mark(e.currentTarget);
    const li = document.createElement('li');
    li.textContent = id;
    document.getElementById('log').appendChild(li);
    document.body.setAttribute('data-count', String(document.getElementById('log').children.length));
    report('chain', id);
  });
}
</script>"""

INNER = """<!doctype html><meta charset="utf-8"><title>Inner</title>""" + STYLE + REPORT + """
<button id="x" class="b" style="top:10px">Inner X</button>
<button id="y" class="b" style="top:60px">Inner Y</button>
<button id="ivictim" class="b" data-gen="1" style="top:110px">Inner victim</button>
<button id="ireplace" class="b r" style="top:10px">Inner replace</button>
<button id="istop" class="b r" style="top:60px">Inner stop</button>
<p id="itick" style="position:absolute;left:240px;top:100px">0</p>
<script>
wire(document, ['x', 'y'], 'i');
document.getElementById('ivictim').addEventListener('click', e => report('ivictim', e.currentTarget.getAttribute('data-gen')));
document.getElementById('ireplace').addEventListener('click', () => replaceVictim(document, 'ivictim', 'ivictim'));
const itimer = ticker(document.getElementById('itick'));
document.getElementById('istop').addEventListener('click', () => { clearInterval(itimer); report('istopped', '1'); });
</script>"""

FRAME_TOP = """<!doctype html><meta charset="utf-8"><title>FrameTop</title>""" + STYLE + REPORT + """
<iframe id="inner" src="/inner" style="position:absolute;left:20px;top:20px;width:520px;height:200px;border:0"></iframe>
<button id="reloadinner" class="b" style="top:260px">Reload inner</button>
<script>
document.getElementById('reloadinner').addEventListener('click', () => {
  document.getElementById('inner').src = '/inner?v=' + Date.now(); report('reloaded', '1');
});
</script>"""

SHADOW = """<!doctype html><meta charset="utf-8"><title>Shadow</title>""" + STYLE + REPORT + """
<div id="host" style="position:absolute;left:20px;top:20px;width:500px;height:260px"></div>
<script>
const root = document.getElementById('host').attachShadow({ mode: 'open' });
root.innerHTML = '<style>button{position:absolute;left:0;width:180px;height:36px;font:16px sans-serif}</style>'
  + '<button id="sx" style="top:0">Shadow X</button><button id="sy" style="top:50px">Shadow Y</button>'
  + '<button id="svictim" data-gen="1" style="top:100px">Shadow victim</button>'
  + '<button id="sreplace" style="top:0;left:220px">Shadow replace</button>'
  + '<button id="sstop" style="top:50px;left:220px">Shadow stop</button>'
  + '<span id="stick" style="position:absolute;top:100px;left:220px">0</span>';
wire(root, ['sx', 'sy'], '');
root.getElementById('svictim').addEventListener('click', e => report('svictim', e.currentTarget.getAttribute('data-gen')));
root.getElementById('sreplace').addEventListener('click', () => replaceVictim(root, 'svictim', 'svictim'));
const stimer = ticker(root.getElementById('stick'));
root.getElementById('sstop').addEventListener('click', () => { clearInterval(stimer); report('sstopped', '1'); });
</script>"""

XTOP = """<!doctype html><meta charset="utf-8"><title>XTop</title>""" + STYLE + """
<iframe id="cross" src="__CROSS__/xchild" style="position:absolute;left:20px;top:20px;width:520px;height:220px;border:0"></iframe>
<p id="toptick" style="position:absolute;left:20px;top:260px">0</p>
<button id="topstop" class="b" style="top:300px">Top stop</button>
<script>
const toptimer = setInterval(() => { const t = document.getElementById('toptick'); t.textContent = String(Number(t.textContent) + 1); }, 120);
document.getElementById('topstop').addEventListener('click', () => clearInterval(toptimer));
</script>"""

XCHILD = """<!doctype html><meta charset="utf-8"><title>XChild</title>""" + STYLE + REPORT + """
<button id="p" class="b" style="top:10px">Child P</button>
<button id="q" class="b" style="top:60px">Child Q</button>
<button id="xvictim" class="b" data-gen="1" style="top:110px">Child victim</button>
<button id="xreplace" class="b r" style="top:10px">Child replace</button>
<button id="xstop" class="b r" style="top:60px">Child stop</button>
<button id="xnav" class="b r" style="top:110px">Child navigate</button>
<p id="xtick" style="position:absolute;left:240px;top:150px">0</p>
<script>
wire(document, ['p', 'q'], 'x');
document.getElementById('xvictim').addEventListener('click', e => report('xvictim', e.currentTarget.getAttribute('data-gen')));
document.getElementById('xreplace').addEventListener('click', () => replaceVictim(document, 'xvictim', 'xvictim'));
const xtimer = ticker(document.getElementById('xtick'));
document.getElementById('xstop').addEventListener('click', () => { clearInterval(xtimer); report('xstopped', '1'); });
document.getElementById('xnav').addEventListener('click', () => { location.href = '/xchild?second=1'; });
</script>"""


def node_by_path(snapshot, suffix, frame_ref=None):
    """First node whose path ends with `suffix`; `frame_ref` True/False filters f<n>: refs."""
    for node in snapshot.get("nodes", []):
        if not node.get("path", "").endswith(suffix):
            continue
        if frame_ref is not None and node["ref"].startswith("f") != frame_ref:
            continue
        return node
    return None


def body(session, r):
    holder = {}
    fx2 = Fixture({"/xchild": XCHILD})
    cross = fx2.base.replace("127.0.0.1", "localhost")
    fx = Fixture({
        "/mut": MUT, "/chain": CHAIN, "/inner": INNER, "/frametop": FRAME_TOP, "/shadow": SHADOW,
        "/xtop": lambda _h, _q: (200, {"Content-Type": "text/html; charset=utf-8"},
                                 XTOP.replace("__CROSS__", cross)),
    })
    holder["fx"] = fx
    d = Daemon(session)
    assert d.ready(), d.stderr_path.read_text()

    def landed(fixture, tag, count, timeout=5):
        return wait_until(lambda: len(fixture.events(tag)) >= count, timeout)

    def no_input(fixture, before, label):
        time.sleep(0.4)
        r.check(f"{label}: no input sent", len(fixture.events("anyclick")) == before,
                fixture.events("anyclick")[before:])

    def stale(params, fixture, label):
        before = len(fixture.events("anyclick"))
        ok, error = d.try_call("click", params)
        r.check(f"{label} -> STALE_REFERENCE", not ok and error.get("code") == "STALE_REFERENCE", error)
        no_input(fixture, before, label)

    try:
        space = d.create_space(800, 600)

        # ---- R1/R4/R5/R2 top-level document ------------------------------------------
        d.goto(space, fx.base + "/mut")
        s1 = d.call("snapshot", {"space": space, "limit": 50})
        refs = {key: node_by_path(s1, f"#{key}")["ref"] for key in
                ["a", "b", "c", "victim", "gone", "name", "replace", "remove", "stop", "coverbtn", "far"]}

        first = d.call("click", {"space": space, "ref": refs["a"]})
        r.check("R1 click by ref without revision lands", landed(fx, "a", 1) and first["target"]["ref"] == refs["a"],
                first["target"])
        time.sleep(0.25)
        again = d.call("click", {"space": space, "ref": refs["a"]})
        r.check("R1 ref survives attribute/class/text mutation on the target itself",
                landed(fx, "a", 2) and again["target"]["ref"] == refs["a"] and fx.events("a")[-1] == "2",
                {"events": fx.events("a"), "target": again["target"]})
        elsewhere = d.call("click", {"space": space, "ref": refs["b"]})
        r.check("R1 ref survives mutations elsewhere (ticker + other element marked)",
                landed(fx, "b", 1) and elsewhere["target"]["ref"] == refs["b"], fx.events("b"))

        stale({"space": space, "ref": refs["c"], "revision": s1["revision"]}, fx,
              "R4 strict revision after any mutation")
        r.check("R4 strict stale sent nothing to the target", fx.events("c") == [], fx.events("c"))

        d.call("click", {"space": space, "ref": refs["stop"]})
        r.check("ticker stopped by ref", landed(fx, "stopped", 1), fx.events("stopped"))
        time.sleep(0.2)
        s2 = d.call("snapshot", {"space": space, "limit": 50})
        same = {key: node_by_path(s2, f"#{key}")["ref"] for key in ["a", "b", "c", "victim", "name"]}
        r.check("R5 same elements keep the same refs across snapshots",
                all(same[key] == refs[key] for key in same), {"before": refs, "after": same})
        r.check("R5 revision still counts mutations", s2["revision"] > s1["revision"],
                [s1["revision"], s2["revision"]])

        strict_ok = d.try_call("click", {"space": space, "ref": refs["c"], "revision": s2["revision"]})
        r.check("R4 strict revision with no mutation since the snapshot lands",
                strict_ok[0] and landed(fx, "c", 1), strict_ok)
        time.sleep(0.25)
        stale({"space": space, "ref": refs["c"], "revision": s2["revision"]}, fx,
              "R4 strict revision after the target mutated itself")
        identity = d.try_call("click", {"space": space, "ref": refs["c"]})
        r.check("R1 same ref without revision still lands on the mutated target",
                identity[0] and landed(fx, "c", 2) and fx.events("c")[-1] == "2", identity)

        filled = d.call("fill", {"space": space, "ref": refs["name"], "text": "uno"})
        r.check("R1 fill by ref lands", landed(fx, "name", 1) and filled["target"]["ref"] == refs["name"],
                fx.events("name"))
        time.sleep(0.2)
        d.call("fill", {"space": space, "ref": refs["name"], "text": "dos"})
        r.check("R1 fill again by the same ref after the page mutated",
                wait_until(lambda: "dos" in fx.events("name"), 5), fx.events("name"))

        d.call("click", {"space": space, "ref": refs["replace"]})
        r.check("victim replaced by an identical clone", landed(fx, "victimreplaced", 1), fx.events("victimreplaced"))
        stale({"space": space, "ref": refs["victim"]}, fx, "R2 replaced element (identical clone), no revision")
        r.check("R2 replaced element received nothing", fx.events("victim") == [], fx.events("victim"))
        s3 = d.call("snapshot", {"space": space, "limit": 50})
        clone = node_by_path(s3, "#victim")
        r.check("R2 the clone gets a new ref (no rebind)", clone["ref"] != refs["victim"], clone)
        d.call("click", {"space": space, "ref": clone["ref"]})
        r.check("R2 the clone's own ref lands on the clone",
                landed(fx, "victim", 1) and fx.events("victim") == ["2"], fx.events("victim"))

        d.call("click", {"space": space, "ref": refs["remove"]})
        r.check("element removed", landed(fx, "removed", 1), fx.events("removed"))
        stale({"space": space, "ref": refs["gone"]}, fx, "R2 removed element, no revision")

        d.call("click", {"space": space, "ref": refs["coverbtn"]})
        r.check("overlay shown", landed(fx, "covered", 1), fx.events("covered"))
        before_any = len(fx.events("anyclick"))
        obscured = d.try_call("click", {"space": space, "ref": refs["b"]})
        r.check("R8 identity ref under an overlay -> TARGET_OBSCURED",
                not obscured[0] and obscured[1].get("code") == "TARGET_OBSCURED", obscured)
        no_input(fx, before_any, "R8 obscured target")
        r.check("R8 obscured target received nothing", len(fx.events("b")) == 1, fx.events("b"))

        far = d.call("click", {"space": space, "ref": refs["far"]})
        r.check("R8 identity ref off-viewport is scrolled into view and lands",
                far["target"].get("scrolledIntoView") is True and landed(fx, "far", 1), far["target"])

        # ---- R3 navigation -------------------------------------------------------------
        old_a, old_revision = refs["a"], s3["revision"]
        d.goto(space, fx.base + "/mut?second=1")
        s4 = d.call("snapshot", {"space": space, "limit": 50})
        new_refs = [node["ref"] for node in s4["nodes"]]
        r.check("R3 refs are unique per space: the new document never re-issues an old number",
                old_a not in new_refs and not set(refs.values()) & set(new_refs),
                {"old": sorted(refs.values()), "new": new_refs[:12]})
        stale({"space": space, "ref": old_a}, fx, "R3 ref from the previous document, no revision")
        stale({"space": space, "ref": old_a, "revision": old_revision}, fx,
              "R3 ref from the previous document, strict")

        # ---- R6 plan chaining clicks by ref on a page that mutates after each click ---
        d.goto(space, fx.base + "/chain")
        sc = d.call("snapshot", {"space": space, "role": "button"})
        steps = [{"op": "click", "ref": node_by_path(sc, f"#s{i}")["ref"]} for i in (1, 2, 3)]
        plan = d.call("plan", {"space": space, "deadlineMs": 15000, "steps": steps})
        r.check("R6 plan with 3 clicks by ref completes without STALE_REFERENCE",
                plan["completed"] is True and plan["failedSteps"] == 0
                and all(step["ok"] for step in plan["steps"]), plan["steps"])
        r.check("R6 the 3 clicks land in order",
                wait_until(lambda: fx.events("chain") == ["s1", "s2", "s3"], 5), fx.events("chain"))

        # ---- R7 same-origin iframe -----------------------------------------------------
        d.goto(space, fx.base + "/frametop")
        sf = wait_until(lambda: (lambda s: s if node_by_path(s, "#x") else None)(
            d.call("snapshot", {"space": space, "limit": 50})), 10)
        fx_ref = node_by_path(sf, "#x")["ref"]
        fy_ref = node_by_path(sf, "#y")["ref"]
        fvictim = node_by_path(sf, "#ivictim")["ref"]
        r.check("iframe nodes are in the top registry", node_by_path(sf, "#x")["path"].startswith("frame("),
                node_by_path(sf, "#x"))
        d.call("click", {"space": space, "ref": fx_ref})
        time.sleep(0.2)
        d.call("click", {"space": space, "ref": fx_ref})
        r.check("R7 iframe: ref survives self-mutation", landed(fx, "ix", 2), fx.events("ix"))
        d.call("click", {"space": space, "ref": fy_ref})
        r.check("R7 iframe: ref survives mutation elsewhere", landed(fx, "iy", 1), fx.events("iy"))
        stale({"space": space, "ref": fy_ref, "revision": sf["revision"]}, fx, "R7 iframe: strict revision")
        d.call("click", {"space": space, "ref": node_by_path(sf, "#ireplace")["ref"]})
        r.check("iframe victim replaced", landed(fx, "ivictimreplaced", 1))
        stale({"space": space, "ref": fvictim}, fx, "R7 iframe: replaced element")
        d.call("click", {"space": space, "ref": node_by_path(sf, "#reloadinner")["ref"]})
        r.check("iframe navigated", landed(fx, "reloaded", 1))
        time.sleep(1.0)
        stale({"space": space, "ref": fx_ref}, fx, "R7 iframe: ref from the iframe's previous document")
        sf2 = d.call("snapshot", {"space": space, "limit": 50})
        fresh_x = node_by_path(sf2, "#x")
        r.check("R7 iframe: the reloaded document's element gets a new ref",
                fresh_x is not None and fresh_x["ref"] != fx_ref, fresh_x)
        d.call("click", {"space": space, "ref": fresh_x["ref"]})
        r.check("R7 iframe: new ref lands", landed(fx, "ix", 3), fx.events("ix"))

        # ---- R7 open shadow root ---------------------------------------------------
        d.goto(space, fx.base + "/shadow")
        ss = d.call("snapshot", {"space": space, "limit": 50})
        sx = node_by_path(ss, "#sx")
        r.check("shadow nodes are reported", sx is not None and sx.get("shadow") is True, sx)
        d.call("click", {"space": space, "ref": sx["ref"]})
        time.sleep(0.2)
        d.call("click", {"space": space, "ref": sx["ref"]})
        r.check("R7 shadow: ref survives self-mutation", landed(fx, "sx", 2), fx.events("sx"))
        d.call("click", {"space": space, "ref": node_by_path(ss, "#sy")["ref"]})
        r.check("R7 shadow: ref survives mutation elsewhere", landed(fx, "sy", 1), fx.events("sy"))
        stale({"space": space, "ref": node_by_path(ss, "#sy")["ref"], "revision": ss["revision"]}, fx,
              "R7 shadow: strict revision")
        d.call("click", {"space": space, "ref": node_by_path(ss, "#sreplace")["ref"]})
        r.check("shadow victim replaced", landed(fx, "svictimreplaced", 1))
        stale({"space": space, "ref": node_by_path(ss, "#svictim")["ref"]}, fx, "R7 shadow: replaced element")
        ss2 = d.call("snapshot", {"space": space, "limit": 50})
        r.check("R7 shadow: refs stable across snapshots",
                node_by_path(ss2, "#sx")["ref"] == sx["ref"], node_by_path(ss2, "#sx"))

        # ---- R7 cross-origin frame (f<n>:r<m>) ---------------------------------------
        d.goto(space, fx.base + "/xtop")

        def cross_snapshot():
            snap = d.call("snapshot", {"space": space, "crossOriginFrames": True, "limit": 80})
            return snap if node_by_path(snap, "#p", frame_ref=True) else None

        sx1 = wait_until(cross_snapshot, 15)
        r.check("cross-origin frame nodes carry f<n>: refs", sx1 is not None)
        if sx1 is None:
            return
        p = node_by_path(sx1, "#p", frame_ref=True)
        q = node_by_path(sx1, "#q", frame_ref=True)
        xvictim = node_by_path(sx1, "#xvictim", frame_ref=True)
        d.call("click", {"space": space, "ref": p["ref"]})
        time.sleep(0.2)
        d.call("click", {"space": space, "ref": p["ref"]})
        r.check("R7 cross-origin: frame ref survives self-mutation", landed(fx2, "xp", 2), fx2.events("xp"))
        d.call("click", {"space": space, "ref": q["ref"]})
        r.check("R7 cross-origin: frame ref survives mutation elsewhere (child and top tickers)",
                landed(fx2, "xq", 1), fx2.events("xq"))
        stale({"space": space, "ref": q["ref"], "revision": sx1["revision"]}, fx2,
              "R7 cross-origin: strict revision after child mutations")
        d.call("click", {"space": space, "ref": node_by_path(sx1, "#xstop", frame_ref=True)["ref"]})
        r.check("child ticker stopped", landed(fx2, "xstopped", 1))
        time.sleep(0.2)
        sx2 = d.call("snapshot", {"space": space, "crossOriginFrames": True, "limit": 80})
        p2 = node_by_path(sx2, "#p", frame_ref=True)
        r.check("R5 cross-origin: same element keeps the same frame ref", p2["ref"] == p["ref"], [p, p2])
        # The top ticker keeps mutating the top document; strict for a frame ref checks the
        # frame's own revision and the hosting <iframe> against the top revision. Wait for
        # at least two top ticks (120 ms) so the top document really mutated after sx2.
        time.sleep(0.4)
        stale({"space": space, "ref": p["ref"], "revision": sx2["revision"]}, fx2,
              "R4 cross-origin: strict frame ref once the hosting top document mutated")
        d.call("click", {"space": space, "ref": node_by_path(sx2, "#topstop", frame_ref=False)["ref"]})
        time.sleep(0.3)
        sx3 = d.call("snapshot", {"space": space, "crossOriginFrames": True, "limit": 80})
        strict_ok = d.try_call("click", {"space": space, "ref": p["ref"], "revision": sx3["revision"]})
        r.check("R4 cross-origin: strict frame ref with no mutation since the snapshot lands",
                strict_ok[0] and landed(fx2, "xp", 3), strict_ok)
        time.sleep(0.25)
        stale({"space": space, "ref": p["ref"], "revision": sx3["revision"]}, fx2,
              "R4 cross-origin: strict frame ref after the target mutated itself")
        d.call("click", {"space": space, "ref": node_by_path(sx1, "#xreplace", frame_ref=True)["ref"]})
        r.check("child victim replaced", landed(fx2, "xvictimreplaced", 1))
        stale({"space": space, "ref": xvictim["ref"]}, fx2, "R7 cross-origin: replaced element")
        d.call("click", {"space": space, "ref": node_by_path(sx1, "#xnav", frame_ref=True)["ref"]})
        r.check("child frame navigated", wait_until(lambda: len(fx2.hits("/xchild")) >= 2, 5),
                len(fx2.hits("/xchild")))
        time.sleep(1.0)
        stale({"space": space, "ref": p["ref"]}, fx2, "R7 cross-origin: ref from the frame's previous document")
        sx4 = wait_until(cross_snapshot, 10)
        p3 = node_by_path(sx4, "#p", frame_ref=True) if sx4 else None
        r.check("R3 cross-origin: the navigated frame issues a new ref",
                p3 is not None and p3["ref"].split(":")[1] != p["ref"].split(":")[1], [p, p3])
        if p3:
            d.call("click", {"space": space, "ref": p3["ref"]})
            r.check("R7 cross-origin: new frame ref lands", landed(fx2, "xp", 4), fx2.events("xp"))
    finally:
        d.shutdown()
        fx.close()
        fx2.close()


if __name__ == "__main__":
    run_gate("e2e_s2_refs007", body)
