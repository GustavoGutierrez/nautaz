#!/usr/bin/env python3
"""Gate UC12 (keyboard form submission) + UC13 (NO_TARGET / NO_FOCUS without effects).

UC12: `type` + `press Enter` submits a form; `navigationId` increases, final URL and
title belong to the new page and no coordinate click is used (focus comes from
`autofocus` or from a ref-based `type`).
UC13: click on an empty area -> NO_TARGET; `type` with no focused field -> NO_FOCUS;
the page state (DOM values, URL, navigationId, listener counters) does not change.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug DISPLAY=${DISPLAY:-:1}
  python3 examples/gate_s2_keyboard.py $PWD/target/debug/nautaz
"""
import html
import time

from gate_common import Daemon, Fixture, find_node, run_gate, wait_until

REPORTER = """<script>
const report = (tag, value) => fetch('/report?tag=' + tag + '&value=' + encodeURIComponent(value));
// Pointer clicks only: implicit form submission (Enter) fires a synthetic click with detail 0.
document.addEventListener('click', e => { if (e.detail > 0) report('docclick', e.target.tagName); else report('synthclick', e.target.tagName); });
document.addEventListener('keydown', e => report('keydown', e.key));
document.addEventListener('input', e => report('input', e.target.value));
</script>"""

FORM_AUTOFOCUS = """<!doctype html><meta charset="utf-8"><title>Form A</title>
<form action="/done" method="get"><input id="q" name="q" aria-label="Query" autofocus></form>""" + REPORTER

FORM_PLAIN = """<!doctype html><meta charset="utf-8"><title>Form B</title>
<form action="/done" method="get"><label>Name <input id="n" name="q"></label>
<button type="submit">Send</button></form>""" + REPORTER

EMPTY = """<!doctype html><meta charset="utf-8"><title>Quiet</title>
<style>body{margin:0;height:100vh}</style>
<div style="padding:8px"><input id="f" name="f" aria-label="Field" value="initial"></div>""" + REPORTER


def done(_handler, query):
    q = html.escape(query.get("q", ""))
    return 200, {"Content-Type": "text/html; charset=utf-8"}, (
        f"<!doctype html><meta charset='utf-8'><title>Done {q}</title><p id='r'>Received {q}</p>"
    )


def body(session, r):
    fx = Fixture({"/a": FORM_AUTOFOCUS, "/b": FORM_PLAIN, "/empty": EMPTY, "/done": done})
    d = Daemon(session)
    assert d.ready(), d.stderr_path.read_text()
    space = d.create_space()
    try:
        # ---- UC12 variant 1: autofocus, type + press Enter, no click at all
        before = d.goto(space, fx.base + "/a")
        clicks = len(fx.events("docclick"))
        typed = d.call("type", {"space": space, "text": "nautaz uno"})
        r.check("UC12a type into autofocused field (no click)",
                typed.get("focus", {}).get("after", {}).get("editable") is True
                or typed.get("target", {}).get("tag") == "input", typed)
        d.call("press", {"space": space, "key": "Enter"})
        after = wait_until(lambda: (lambda s: s if "/done" in s["url"] and s["phase"] == "loaded" else None)(d.status(space)), 10)
        r.check("UC12a Enter submits: navigationId increases",
                after and after["navigationId"] > before["navigationId"], {"before": before["navigationId"], "after": after})
        r.check("UC12a final URL is the new page with the query",
                after and after["url"] == fx.base + "/done?q=nautaz+uno", after and after["url"])
        r.check("UC12a title belongs to the new page", after and after["title"] == "Done nautaz uno", after and after["title"])
        r.check("UC12a server received the submission",
                any(h["query"].get("q") == "nautaz uno" for h in fx.hits("/done")), fx.hits("/done"))
        r.check("UC12a no pointer click reached the page", len(fx.events("docclick")) == clicks, fx.events("docclick"))

        # ---- UC12 variant 2: no autofocus, focus via ref-based type (snapshot ref, no coordinates)
        before = d.goto(space, fx.base + "/b")
        snap = d.call("snapshot", {"space": space})
        node = find_node(snap, path="input#n")
        r.check("UC12b snapshot exposes the input ref", node is not None, snap.get("nodes", [])[:5])
        clicks = len(fx.events("docclick"))
        typed = d.call("type", {"space": space, "ref": node["ref"], "revision": snap["revision"], "text": "dos"})
        r.check("UC12b type by ref focuses the field",
                typed.get("target", {}).get("ref") == node["ref"], typed)
        acted = d.call("act", {
            "space": space,
            "action": {"kind": "press", "key": "Enter"},
            "wait": {"kind": "url", "url": "/done", "mode": "contains"},
            "timeoutMs": 8000,
        })
        r.check("UC12b act press Enter + wait url matched", acted["wait"]["matched"] is True, acted["wait"])
        after = wait_until(lambda: (lambda s: s if s["phase"] == "loaded" and "/done" in s["url"] else None)(d.status(space)), 10)
        r.check("UC12b navigationId increases", after and after["navigationId"] > before["navigationId"], after)
        r.check("UC12b URL and title of the new page",
                after and after["url"] == fx.base + "/done?q=dos" and after["title"] == "Done dos", after)
        r.check("UC12b no pointer click reached the page (ref type is focus, not click)",
                len(fx.events("docclick")) == clicks, fx.events("docclick"))
        r.check("UC12b implicit submission click (detail 0) observed on the submit button",
                "BUTTON" in fx.events("synthclick"), fx.events("synthclick"))

        # ---- UC13: NO_TARGET / NO_FOCUS with unchanged state
        base_status = d.goto(space, fx.base + "/empty")
        time.sleep(0.3)
        snap_before = d.call("snapshot", {"space": space, "includeValues": True})
        counters = (len(fx.events("docclick")), len(fx.events("keydown")), len(fx.events("input")))
        no_target = d.call("click", {"space": space, "x": 700, "y": 500}, ok=False)
        r.check("UC13 click on empty area -> NO_TARGET", no_target.get("code") == "NO_TARGET", no_target)
        no_target_act = d.call("act", {"space": space, "action": {"kind": "click", "x": 700, "y": 520}, "timeoutMs": 2000}, ok=False)
        r.check("UC13 act click on empty area -> NO_TARGET", no_target_act.get("code") == "NO_TARGET", no_target_act)
        no_focus = d.call("type", {"space": space, "text": "nope"}, ok=False)
        r.check("UC13 type without focus -> NO_FOCUS", no_focus.get("code") == "NO_FOCUS", no_focus)
        no_focus_fill = d.call("fill", {"space": space, "text": "nope"}, ok=False)
        r.check("UC13 fill without focus -> NO_FOCUS", no_focus_fill.get("code") == "NO_FOCUS", no_focus_fill)
        no_focus_clear = d.call("clear", {"space": space}, ok=False)
        r.check("UC13 clear without focus -> NO_FOCUS", no_focus_clear.get("code") == "NO_FOCUS", no_focus_clear)
        time.sleep(0.6)
        after_status = d.status(space)
        snap_after = d.call("snapshot", {"space": space, "includeValues": True})
        r.check("UC13 no click/keydown/input reached the page",
                (len(fx.events("docclick")), len(fx.events("keydown")), len(fx.events("input"))) == counters,
                {"before": counters, "clicks": fx.events("docclick"), "keys": fx.events("keydown")})
        r.check("UC13 navigationId and URL unchanged",
                after_status["navigationId"] == base_status["navigationId"] and after_status["url"] == base_status["url"],
                {"before": base_status["navigationId"], "after": after_status["navigationId"]})
        field_before = find_node(snap_before, path="input#f")
        field_after = find_node(snap_after, path="input#f")
        r.check("UC13 DOM value unchanged",
                field_before and field_after and field_before.get("value") == field_after.get("value") == "initial",
                {"before": field_before, "after": field_after})
        r.check("UC13 snapshot revision unchanged (no DOM mutation)",
                snap_before["revision"] == snap_after["revision"],
                {"before": snap_before["revision"], "after": snap_after["revision"]})
    finally:
        d.shutdown()
        fx.close()


if __name__ == "__main__":
    run_gate("uc12-uc13-keyboard", body)
