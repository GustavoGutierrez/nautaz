#!/usr/bin/env python3
"""Spec 023 `expect`: deterministic assertions with real CEF and local fixtures only.

- Every kind (text, url, title, count, state, value, attribute, screenshot), pass and fail,
  `not`, and the `EXPECT_FAILED` details (`reason`, `expected`, `actual`, `attempts`).
- Retry until `timeoutMs` with an element that appears late; cancellation by `cancel`.
- `ambiguous` and `noMatch` with candidates; `INVALID_SELECTOR`.
- Redaction of `actual` for sensitive fields (a typed password never comes back).
- `plan` step failure keeps the error details; evidence timeline records the assertion.
- MCP `observe` action `expect` (pass and isError with details) and the CLI.
- Visual: missing baseline, create, pass, fail with actual/diff PNGs (0600), masks,
  element mode, `not` rejected, `updateBaseline` lease-gated.

Runs headless without any window (`serve --headless` when DISPLAY is unset); never pass
--xephyr.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s3_expect.py $PWD/target/debug/nautaz
"""
import json
import os
import pathlib
import stat
import threading
import time

from gate_common import Daemon, Fixture, Mcp, run_gate

SECRET = "hunter2-Secreto"

FORM = """<!doctype html><html><head><meta charset="utf-8"><title>ExpectPage</title>
<style>body{font:16px sans-serif;margin:20px} #hidden{display:none}</style></head><body>
<h1>Pedido confirmado</h1>
<p id="total" data-state="ready">Total:&nbsp;&nbsp;42 €</p>
<label for="city">Ciudad</label> <input id="city" value="Madrid">
<label for="pw">Contraseña</label> <input id="pw" type="password">
<label><input id="terms" type="checkbox" checked> Acepto</label>
<label><input id="news" type="checkbox"> Noticias</label>
<button id="send">Enviar</button>
<button id="fast">Envío rápido</button>
<button id="off" disabled>Bloqueado</button>
<ul><li class="item">a</li><li class="item">b</li><li class="item">c</li></ul>
<div id="hidden">Oculto</div>
<div id="slot"></div>
<div id="host"></div>
<iframe id="frame" src="/inner" width="300" height="80"></iframe>
<script>
document.getElementById('host').attachShadow({mode: 'open'}).innerHTML =
  '<button id="shadowed" disabled>Sombra</button>';
setTimeout(() => {
  const el = document.createElement('p');
  el.id = 'late'; el.textContent = 'Llegó tarde';
  document.getElementById('slot').appendChild(el);
}, 1200);
</script>
</body></html>"""

BLOCKS = """<!doctype html><html><head><meta charset="utf-8"><title>Visual</title>
<style>html,body{margin:0;background:#fff}
#a{position:absolute;left:20px;top:20px;width:200px;height:120px;background:{a}}
#b{position:absolute;left:260px;top:20px;width:200px;height:120px;background:#2a6}
</style></head><body><div id="a" role="img" aria-label="Bloque A"></div><div id="b" role="img" aria-label="Bloque B"></div></body></html>"""


INNER = """<!doctype html><meta charset="utf-8"><body>
<label><input id="inner" type="checkbox" checked> Dentro</label></body>"""


def page(color):
    return BLOCKS.replace("{a}", color)


def expect(d, space, assertion, ok=True, **extra):
    params = {"space": space, "assert": assertion, **extra}
    params.setdefault("timeoutMs", 400 if not ok else 3000)
    return d.call("expect", params, ok=ok)


def ref_of(d, space, selector):
    snap = d.call("snapshot", {"space": space, "scope": selector, "limit": 5})
    nodes = snap.get("nodes") or snap.get("elements") or []
    return nodes[0]["ref"] if nodes else None


def body(session, r):
    fx = Fixture({"/form": FORM, "/inner": INNER, "/v1": page("#c33"), "/v2": page("#33c")})
    headless = not os.environ.get("DISPLAY")
    d = Daemon(session, extra_args=("--headless",) if headless else ())
    assert d.ready(), d.stderr_path.read_text()
    try:
        caps = d.call("capabilities")
        r.check("capabilities lists expect and describes it",
                "expect" in caps["commands"] and caps.get("expect", {}).get("maxTimeoutMs") == 30000
                and set(caps["expect"]["kinds"]) >= {"text", "screenshot"}, caps.get("expect"))

        space = d.create_space(900, 700)
        d.goto(space, fx.base + "/form")

        # --- text / url / title ----------------------------------------------------------------
        ok = expect(d, space, {"kind": "text", "text": "Pedido confirmado"})
        r.check("text: page contains -> passed with attempts/elapsedMs/navigationId",
                ok["passed"] is True and ok["kind"] == "text" and ok["attempts"] >= 1
                and "elapsedMs" in ok and "navigationId" in ok, ok)
        nbsp = expect(d, space, {"kind": "text", "text": "Total: 42 €", "match": "exact",
                                 "locator": {"selector": "#total"}})
        r.check("text: locator exact with collapsed NBSP", nbsp["passed"], nbsp)
        bad = expect(d, space, {"kind": "text", "text": "Pedido cancelado"}, ok=False)
        r.check("text: missing -> EXPECT_FAILED reason mismatch",
                bad["code"] == "EXPECT_FAILED" and bad.get("reason") == "mismatch" and bad.get("attempts", 0) >= 1, bad)
        r.check("text: failure message is the deterministic sentence",
                bad["message"].startswith("expected page text to contain"), bad["message"])
        case = expect(d, space, {"kind": "text", "text": "PEDIDO", "ignoreCase": True})
        r.check("text: ignoreCase", case["passed"], case)

        url = expect(d, space, {"kind": "url", "url": "/form"})
        r.check("url: contains", url["passed"], url)
        url_re = expect(d, space, {"kind": "url", "url": "^http://127\\.0\\.0\\.1:\\d+/form$", "match": "regex"})
        r.check("url: regex", url_re["passed"], url_re)
        url_bad = expect(d, space, {"kind": "url", "url": "/other", "match": "exact"}, ok=False)
        r.check("url: exact mismatch -> EXPECT_FAILED with actual url",
                url_bad["code"] == "EXPECT_FAILED" and "/form" in json.dumps(url_bad.get("actual")), url_bad)
        title = expect(d, space, {"kind": "title", "title": "ExpectPage", "match": "exact"})
        r.check("title: exact", title["passed"], title)
        title_bad = expect(d, space, {"kind": "title", "title": "Otra"}, ok=False)
        r.check("title: mismatch", title_bad.get("reason") == "mismatch", title_bad)

        # --- count / state / value / attribute -------------------------------------------------
        count = expect(d, space, {"kind": "count", "locator": {"selector": "li.item"}, "equals": 3})
        r.check("count: equals 3", count["passed"], count)
        count_bad = expect(d, space, {"kind": "count", "locator": {"selector": "li.item"}, "min": 5}, ok=False)
        r.check("count: min 5 fails with actual count 3", count_bad.get("reason") == "mismatch"
                and "3" in json.dumps(count_bad.get("actual")), count_bad)

        states = [
            ({"selector": "#send"}, "visible", True), ({"selector": "#hidden"}, "hidden", True),
            ({"selector": "#send"}, "enabled", True), ({"selector": "#off"}, "disabled", True),
            ({"selector": "#terms"}, "checked", True), ({"selector": "#news"}, "unchecked", True),
            ({"role": "textbox", "name": "Ciudad"}, "editable", True),
            ({"selector": "#off"}, "enabled", False), ({"selector": "#news"}, "checked", False),
        ]
        for locator, state, passes in states:
            result = expect(d, space, {"kind": "state", "locator": locator, "state": state}, ok=passes)
            label = f"state {state} on {locator} -> {'pass' if passes else 'EXPECT_FAILED'}"
            r.check(label, result.get("passed") is True if passes else result["code"] == "EXPECT_FAILED", result)
        d.call("click", {"space": space, "ref": ref_of(d, space, "#city")})
        focused = expect(d, space, {"kind": "state", "locator": {"selector": "#city"}, "state": "focused"})
        r.check("state focused after click", focused["passed"], focused)

        shadow = expect(d, space, {"kind": "state", "locator": {"selector": "#shadowed"}, "state": "disabled"})
        r.check("state disabled inside an open shadow root", shadow["passed"], shadow)
        inner = expect(d, space, {"kind": "state", "locator": {"selector": "#inner"}, "state": "checked"})
        r.check("state checked inside a same-origin iframe", inner["passed"], inner)
        once = expect(d, space, {"kind": "text", "text": "nunca aparece"}, ok=False, timeoutMs=0)
        r.check("timeoutMs:0 evaluates once (attempts 1)", once.get("attempts") == 1, once)

        value = expect(d, space, {"kind": "value", "locator": {"role": "textbox", "name": "Ciudad"},
                                  "value": "Madrid", "match": "equals"})
        r.check("value: role+name equals", value["passed"], value)
        value_bad = expect(d, space, {"kind": "value", "locator": {"role": "textbox", "name": "Ciudad"},
                                      "value": "Madri", "match": "equals"}, ok=False)
        r.check("value: mismatch message names the locator and actual",
                value_bad["message"] == 'expected value of {role:textbox,name:Ciudad} to equal "Madri"; actual "Madrid"',
                value_bad["message"])

        attr = expect(d, space, {"kind": "attribute", "locator": {"selector": "#total"},
                                 "name": "data-state", "value": "ready", "match": "exact"})
        r.check("attribute: value exact", attr["passed"], attr)
        present = expect(d, space, {"kind": "attribute", "locator": {"selector": "#off"}, "name": "disabled"})
        r.check("attribute: presence", present["passed"], present)
        attr_bad = expect(d, space, {"kind": "attribute", "locator": {"selector": "#send"}, "name": "disabled"}, ok=False)
        r.check("attribute: absent -> EXPECT_FAILED", attr_bad["code"] == "EXPECT_FAILED", attr_bad)

        # --- not -----------------------------------------------------------------------------
        not_hidden = d.call("expect", {"space": space, "not": True, "timeoutMs": 2000,
                                       "assert": {"kind": "state", "locator": {"selector": "#send"}, "state": "hidden"}})
        r.check("not: visible button is not hidden -> passed, not:true", not_hidden["passed"] and not_hidden["not"], not_hidden)
        # R5: a negation never passes because the locator matches nothing (use state:hidden).
        not_visible = d.call("expect", {"space": space, "not": True, "timeoutMs": 300,
                                        "assert": {"kind": "state", "locator": {"selector": "#hidden"}, "state": "visible"}},
                             ok=False)
        r.check("not: `not visible` on a hidden-only locator -> noMatch (R5)", not_visible.get("reason") == "noMatch", not_visible)
        not_text = d.call("expect", {"space": space, "not": True, "timeoutMs": 400,
                                     "assert": {"kind": "text", "text": "Pedido confirmado"}}, ok=False)
        r.check("not: present text -> EXPECT_FAILED", not_text["code"] == "EXPECT_FAILED"
                and "not to contain" in not_text["message"], not_text)

        # --- retry until timeoutMs ----------------------------------------------------------------
        d.goto(space, fx.base + "/form")
        late = expect(d, space, {"kind": "state", "locator": {"selector": "#late"}, "state": "visible"},
                      timeoutMs=5000, pollMs=100)
        r.check("retry: late element (1.2 s) passes after several attempts",
                late["passed"] and late["attempts"] > 1, late)
        started = time.monotonic()
        never = expect(d, space, {"kind": "text", "text": "nunca aparece"}, ok=False, timeoutMs=800, pollMs=100)
        took = time.monotonic() - started
        r.check("retry: failure after ~timeoutMs with several attempts",
                never.get("attempts", 0) > 2 and 0.7 <= took <= 4.0 and never.get("elapsedMs", 0) >= 800,
                (never.get("attempts"), took, never.get("elapsedMs")))

        replies = {}

        def long_expect():
            replies["value"] = d.try_call("expect", {"space": space, "timeoutMs": 10000,
                                                     "assert": {"kind": "text", "text": "nunca"}})
            replies["at"] = time.monotonic()

        worker = threading.Thread(target=long_expect)
        started = time.monotonic()
        worker.start()
        time.sleep(0.5)
        cancelled_at = time.monotonic()
        d.call("cancel", {"space": space, "reason": "e2e"})
        worker.join(15)
        took = time.monotonic() - started
        latency = replies.get("at", time.monotonic()) - cancelled_at
        print(f"cancel latency: {latency:.3f}s", flush=True)
        ok_flag, error = replies.get("value", (True, {}))
        r.check("cancel: a long expect stops with CANCELLED well before its timeout",
                not ok_flag and error.get("code") == "CANCELLED" and took < 5, (error, took))
        r.check("cancel: CANCELLED arrives ≤ 0.2 s after `cancel` (R14)", latency <= 0.2, latency)

        # --- ambiguous / noMatch / invalid selector -------------------------------------------------
        amb = expect(d, space, {"kind": "state", "locator": {"role": "button", "name": "env", "exact": False},
                                "state": "visible"}, ok=False)
        r.check("ambiguous: two buttons match -> reason ambiguous with candidates",
                amb.get("reason") == "ambiguous" and 2 <= len(amb.get("candidates", [])) <= 5
                and all("ref" in c and "name" in c for c in amb["candidates"]), amb)
        nomatch = expect(d, space, {"kind": "value", "locator": {"role": "textbox", "name": "Ciudadx"},
                                    "value": "Madrid"}, ok=False)
        r.check("noMatch: wrong name -> reason noMatch with near candidates (≤5)",
                nomatch.get("reason") == "noMatch" and 1 <= len(nomatch.get("candidates", [])) <= 5, nomatch)
        invalid = expect(d, space, {"kind": "count", "locator": {"selector": "a[["}, "equals": 1}, ok=False)
        r.check("invalid selector -> INVALID_SELECTOR", invalid["code"] == "INVALID_SELECTOR", invalid)
        rejected = d.call("expect", {"space": space, "assert": {"kind": "text", "text": "x"}, "timeoutMs": 30001}, ok=False)
        r.check("timeoutMs > 30000 -> INVALID_ARGUMENT", rejected["code"] == "INVALID_ARGUMENT", rejected)

        # --- ref locator ------------------------------------------------------------------------
        send_ref = ref_of(d, space, "#send")
        if send_ref:
            by_ref = expect(d, space, {"kind": "text", "text": "Enviar", "match": "exact", "locator": {"ref": send_ref}})
            r.check("ref locator: text exact", by_ref["passed"], by_ref)
        else:
            r.gap("ref locator", "snapshot returned no node for #send")

        # --- sensitive redaction ---------------------------------------------------------------------
        d.call("click", {"space": space, "ref": ref_of(d, space, "#pw")})
        d.call("fill", {"space": space, "text": SECRET})
        secret_bad = expect(d, space, {"kind": "value", "locator": {"selector": "#pw"}, "value": "otra"}, ok=False)
        dumped = json.dumps(secret_bad)
        r.check("sensitive: failure actual is [redacted] and never the typed value",
                "[redacted]" in dumped and SECRET not in dumped, secret_bad)
        secret_ok = expect(d, space, {"kind": "value", "locator": {"selector": "#pw"}, "value": SECRET, "match": "equals"})
        r.check("sensitive: passing value assertion redacts expected and actual",
                secret_ok["passed"] and SECRET not in json.dumps(secret_ok), secret_ok)

        # --- plan step + evidence ----------------------------------------------------------------------
        d.call("evidence", {"space": space, "action": "start"})
        plan = d.raw("plan", {"space": space, "stopOnError": True, "steps": [
            {"op": "expect", "assert": {"kind": "title", "title": "ExpectPage"}},
            {"op": "expect", "assert": {"kind": "text", "text": "nada de esto"}, "timeoutMs": 300},
            {"op": "text"},
        ]})
        body_plan = plan.get("result") or plan.get("error") or {}
        steps = body_plan.get("steps", [])
        failed = steps[1] if len(steps) > 1 else {}
        r.check("plan: first expect step ok", bool(steps) and steps[0].get("ok") is True, steps[:1])
        r.check("plan: failed expect step keeps error details (reason/expected/actual)",
                failed.get("ok") is False and failed.get("error", {}).get("code") == "EXPECT_FAILED"
                and failed["error"].get("details", {}).get("reason") == "mismatch"
                and "actual" in failed["error"]["details"], failed)
        r.check("plan: stopOnError stops after the failed assertion", len(steps) == 2, len(steps))
        cont = d.call("plan", {"space": space, "stopOnError": False, "steps": [
            {"op": "expect", "assert": {"kind": "text", "text": "nada de esto"}, "timeoutMs": 200},
            {"op": "expect", "assert": {"kind": "title", "title": "${t}"}},
        ], "variables": {"t": "ExpectPage"}})
        r.check("plan: stopOnError:false continues after a failed expect; ${var} interpolated",
                len(cont["steps"]) == 2 and cont["steps"][0]["ok"] is False and cont["steps"][1]["ok"] is True, cont)
        d.call("expect", {"space": space, "assert": {"kind": "value", "locator": {"selector": "#pw"}, "value": "otra"},
                          "timeoutMs": 200}, ok=False)
        exported = d.call("evidence", {"space": space, "action": "export"})
        d.call("evidence", {"space": space, "action": "stop"})
        timeline_path = pathlib.Path(exported.get("dir", "")) / "timeline.json"
        timeline = timeline_path.read_text() if timeline_path.is_file() else ""
        r.check("evidence: timeline has expect entries with an assertion", '"assertion"' in timeline
                and '"expect"' in timeline, timeline[:300])
        r.check("evidence: the typed password never reaches the timeline", SECRET not in timeline)

        # --- CLI and MCP -----------------------------------------------------------------------------------
        code, reply = d.cli("expect", {"space": space, "assert": {"kind": "title", "title": "ExpectPage"}})
        r.check("cli: nautaz cli expect works", code == 0 and reply.get("ok") and reply["result"]["passed"], reply)
        code, reply = d.cli("expect", {"space": space, "assert": {"kind": "title", "title": "Nope"}, "timeoutMs": 200})
        r.check("cli: failing expect -> non-zero exit and EXPECT_FAILED",
                code != 0 and reply.get("error", {}).get("code") == "EXPECT_FAILED", (code, reply))
        mcp = Mcp(d)
        try:
            tools = mcp.rpc("tools/list")["result"]["tools"]
            observe = next(t for t in tools if t["name"] == "observe")
            r.check("mcp: observe advertises expect", "expect" in observe["inputSchema"]["properties"]["action"]["enum"])
            is_error, result = mcp.tool("observe", {"action": "expect", "space": space,
                                                    "assert": {"kind": "url", "url": "/form"}})
            r.check("mcp: observe expect passes", not is_error and result.get("passed") is True, result)
            is_error, result = mcp.tool("observe", {"action": "expect", "space": space, "timeoutMs": 200,
                                                    "assert": {"kind": "title", "title": "Nope"}})
            r.check("mcp: failing expect is isError with details",
                    is_error and result["error"]["code"] == "EXPECT_FAILED"
                    and result["error"].get("details", {}).get("reason") == "mismatch", result)
            is_error, result = mcp.tool("run", {"space": space, "steps": [
                {"op": "expect", "assert": {"kind": "title", "title": "ExpectPage"}}]})
            r.check("mcp: run accepts an expect step", not is_error and result["steps"][0]["ok"], result)
        finally:
            mcp.close()

        # --- ref identity vs strict (R7) -------------------------------------------------------------
        snap = d.call("snapshot", {"space": space, "scope": "#send", "limit": 5})
        old_ref, old_revision = snap["nodes"][0]["ref"], snap["revision"]
        d.goto(space, fx.base + "/form")
        gone = expect(d, space, {"kind": "state", "locator": {"ref": old_ref}, "state": "visible"}, ok=False)
        r.check("ref without revision after navigation -> noMatch", gone.get("reason") == "noMatch", gone)
        strict = expect(d, space, {"kind": "state", "locator": {"ref": old_ref, "revision": old_revision},
                                   "state": "visible"}, ok=False)
        r.check("ref with revision after navigation -> STALE_REFERENCE", strict["code"] == "STALE_REFERENCE", strict)

        # --- visual -------------------------------------------------------------------------------------
        vspace = d.create_space(500, 200)
        d.goto(vspace, fx.base + "/v1")
        shots = pathlib.Path(d.call("artifacts", {"action": "dirs"})["dirs"]["screenshots"]["path"])
        missing = d.call("expect", {"space": vspace, "assert": {"kind": "screenshot", "baseline": "blocks"}}, ok=False)
        r.check("visual: missing baseline -> EXPECT_BASELINE_MISSING", missing["code"] == "EXPECT_BASELINE_MISSING", missing)
        created = d.call("expect", {"space": vspace, "assert": {"kind": "screenshot", "baseline": "blocks", "updateBaseline": True}})
        png = shots / "baselines" / "blocks.png"
        meta = shots / "baselines" / "blocks.json"
        r.check("visual: updateBaseline creates PNG + JSON sidecar (0600)",
                created.get("baselineCreated") is True and png.is_file() and meta.is_file()
                and stat.S_IMODE(png.stat().st_mode) == 0o600, created)
        sidecar = json.loads(meta.read_text()) if meta.is_file() else {}
        r.check("visual: sidecar records size/dpr/mode", sidecar.get("width") == 500 and sidecar.get("mode") == "viewport"
                and "dpr" in sidecar, sidecar)
        same = d.call("expect", {"space": vspace, "assert": {"kind": "screenshot", "baseline": "blocks"}})
        r.check("visual: identical page passes with 0 diff pixels",
                same["passed"] and same["actual"]["diffPixels"] == 0, same)

        d.goto(vspace, fx.base + "/v2")
        started = time.monotonic()
        diff = d.call("expect", {"space": vspace, "timeoutMs": 600,
                                 "assert": {"kind": "screenshot", "baseline": "blocks"}}, ok=False)
        took = time.monotonic() - started
        actual = diff.get("actual", {})
        actual_png = pathlib.Path(actual.get("actualPath", "/nonexistent"))
        diff_png = pathlib.Path(actual.get("diffPath", "/nonexistent"))
        r.check("visual: changed block -> EXPECT_FAILED mismatch with diffPixels ≈ 200x120",
                diff["code"] == "EXPECT_FAILED" and diff.get("reason") == "mismatch"
                and 20000 <= actual.get("diffPixels", 0) <= 26000, actual)
        r.check("visual: actual and diff PNGs written under diffs/ (0600)",
                actual_png.is_file() and diff_png.is_file() and actual_png.parent == shots / "diffs"
                and stat.S_IMODE(diff_png.stat().st_mode) == 0o600, (actual_png, diff_png))
        r.check("visual: retried at least twice (poll ≥250 ms)", diff.get("attempts", 0) >= 2 and took < 5,
                (diff.get("attempts"), took))
        ratio = d.call("expect", {"space": vspace, "assert": {"kind": "screenshot", "baseline": "blocks",
                                                               "maxDiffRatio": 0.5}})
        r.check("visual: maxDiffRatio tolerates the change", ratio["passed"], ratio)
        masked = d.call("expect", {"space": vspace, "assert": {"kind": "screenshot", "baseline": "blocks",
                                                                "mask": [{"x": 15, "y": 15, "width": 215, "height": 135}]}})
        r.check("visual: a mask over the changed block passes with maskedPixels > 0",
                masked["passed"] and masked["actual"]["maskedPixels"] > 0, masked)
        a_ref = ref_of(d, vspace, "#a")
        if a_ref:
            by_ref_mask = d.call("expect", {"space": vspace, "assert": {"kind": "screenshot", "baseline": "blocks",
                                                                         "mask": [{"ref": a_ref}]}})
            r.check("visual: a ref mask over the changed block passes", by_ref_mask["passed"], by_ref_mask)
        else:
            r.gap("visual: ref mask", "snapshot returned no node for #a")
        not_shot = d.call("expect", {"space": vspace, "not": True,
                                     "assert": {"kind": "screenshot", "baseline": "blocks"}}, ok=False)
        r.check("visual: not is rejected -> INVALID_ARGUMENT", not_shot["code"] == "INVALID_ARGUMENT", not_shot)

        b_ref = ref_of(d, vspace, "#b")
        if b_ref:
            el = d.call("expect", {"space": vspace, "assert": {"kind": "screenshot", "baseline": "block-b",
                                                                "ref": b_ref, "updateBaseline": True}})
            el_meta = json.loads((shots / "baselines" / "block-b.json").read_text())
            d.goto(vspace, fx.base + "/v1")
            b_ref = ref_of(d, vspace, "#b")
            el_ok = d.call("expect", {"space": vspace, "assert": {"kind": "screenshot", "baseline": "block-b", "ref": b_ref}})
            r.check("visual: element mode baseline (unchanged block) passes on the other page",
                    el["baselineCreated"] and el_meta["mode"] == "element" and el_ok["passed"], (el, el_ok))
        else:
            r.gap("visual: element mode", "snapshot returned no node for #b")
        size = d.call("expect", {"space": vspace, "timeoutMs": 300, "assert": {"kind": "screenshot", "baseline": "block-b"}},
                      ok=False)
        r.check("visual: different size -> reason sizeMismatch", size.get("reason") == "sizeMismatch", size)

        d.call("emulation", {"space": vspace, "dpr": 2.0})
        time.sleep(0.5)
        env = d.call("expect", {"space": vspace, "timeoutMs": 2000,
                                "assert": {"kind": "screenshot", "baseline": "blocks"}}, ok=False)
        r.check("visual: DPR 2 against a DPR 1 baseline -> environmentMismatch at once",
                env.get("reason") == "environmentMismatch" and env.get("attempts") == 1, env)
        d.call("emulation", {"space": vspace, "reset": True})
        time.sleep(0.5)

        lease = d.call("space.claim", {"space": vspace, "owner": "e2e-expect", "ttlMs": 60000})["lease"]
        read = d.call("expect", {"space": vspace, "assert": {"kind": "title", "title": "Visual"}})
        r.check("lease: read-only expect needs no lease", read["passed"], read)
        denied = d.call("expect", {"space": vspace, "assert": {"kind": "screenshot", "baseline": "blocks",
                                                                "updateBaseline": True}}, ok=False)
        r.check("lease: updateBaseline without the lease -> LEASE_REQUIRED", denied["code"] == "LEASE_REQUIRED", denied)
        updated = d.call("expect", {"space": vspace, "lease": lease,
                                    "assert": {"kind": "screenshot", "baseline": "blocks", "updateBaseline": True}})
        r.check("lease: updateBaseline with the lease -> baselineUpdated", updated.get("baselineUpdated") is True, updated)
        bad_name = d.call("expect", {"space": vspace, "assert": {"kind": "screenshot", "baseline": "../x"}}, ok=False)
        r.check("visual: unsafe baseline name -> INVALID_ARGUMENT", bad_name["code"] == "INVALID_ARGUMENT", bad_name)
    finally:
        d.shutdown()
        fx.close()


if __name__ == "__main__":
    run_gate("expect", body)
