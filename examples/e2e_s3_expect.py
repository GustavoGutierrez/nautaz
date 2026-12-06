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
- Spec 029: `crossOriginFrames` (state/value/attribute/count/text inside an OOPIF, frameId
  in candidates, refs that act, unchanged default, cost with several frames), a mask over a
  clock that changes every 100 ms, antialias detection (default on, `ignoreAntialiasing`
  opt-out), the configurable baselines folder (`artifacts setDirs baselines`, the
  `--baselines-dir` flag) and retention that prunes `diffs/` but never the baselines.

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
import subprocess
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


# Spec 029 R1: a top document on 127.0.0.1 with an iframe from localhost (another site, so
# Chromium site isolation puts it out of process).
XTOP = """<!doctype html><html><head><meta charset="utf-8"><title>XTop</title></head><body>
<h1>Arriba</h1><button id="help">Ayuda</button>
<iframe id="x" src="__CROSS__/xchild" width="520" height="320"></iframe>
</body></html>"""

XTOP_MANY = """<!doctype html><html><head><meta charset="utf-8"><title>XMany</title></head><body>
__FRAMES__</body></html>"""

XCHILD = """<!doctype html><html><head><meta charset="utf-8"><title>XChild</title></head><body>
<button id="pay">Pagar</button> <button id="off" disabled>Bloqueado dentro</button>
<label for="dest">Destino</label> <input id="dest" value="Lima">
<a id="link" href="/ayuda" data-kind="help">Ayuda</a>
<ul><li class="xi">uno</li><li class="xi">dos</li></ul>
<p id="out">Dentro del marco</p>
<script>
document.getElementById('pay').addEventListener('click', () => {
  document.getElementById('out').textContent = 'Pagado dentro';
});
</script></body></html>"""

# Spec 029 R2: a clock that changes every 100 ms next to a static block.
CLOCK = """<!doctype html><html><head><meta charset="utf-8"><title>Clock</title>
<style>html,body{margin:0;background:#fff}
#clock{position:absolute;left:20px;top:20px;width:260px;height:40px;font:28px monospace;color:#111}
#static{position:absolute;left:20px;top:90px;width:200px;height:60px;background:#2a6}
</style></head><body><div id="clock" role="timer" aria-label="Reloj">0</div><div id="static"></div>
<script>
const clock = document.getElementById('clock');
const start = performance.now();
setInterval(() => { clock.textContent = String(Math.round(performance.now() - start)); }, 100);
</script></body></html>"""

# Spec 029 R4: the same dark block, the second one shifted by half a pixel, which leaves
# antialiased (grey) edge columns where the first had sharp ones.
AA = """<!doctype html><html><head><meta charset="utf-8"><title>AA</title>
<style>html,body{margin:0;background:#fff}
#a{position:absolute;left:40px;top:30px;width:200px;height:100px;background:#123;
   transform:translateX(__SHIFT__px)}
</style></head><body><div id="a"></div></body></html>"""


def cross_origin(d, fx, r):
    """R1: locators inside a cross-origin iframe (OOPIF)."""
    port = fx.base.rsplit(":", 1)[1]
    cross = f"http://localhost:{port}"
    fx.pages["/xtop"] = XTOP.replace("__CROSS__", cross)
    fx.pages["/xchild"] = XCHILD
    frames = "".join(
        f'<iframe src="{cross}/xchild?n={n}" width="300" height="200"></iframe>' for n in range(4)
    )
    fx.pages["/xmany"] = XTOP_MANY.replace("__FRAMES__", frames)
    space = d.create_space(900, 600)
    d.goto(space, fx.base + "/xtop")
    wait_frames = wait_frame_loaded(d, space)
    r.check("R1 fixture: the iframe is cross-origin (OOPIF)", wait_frames, wait_frames)

    pay = {"kind": "state", "locator": {"role": "button", "name": "Pagar"}, "state": "enabled"}
    default = expect(d, space, pay, ok=False)
    r.check("R1 default unchanged: without crossOriginFrames the OOPIF button is noMatch",
            default.get("reason") == "noMatch", default)
    ok = expect(d, space, pay, crossOriginFrames=True)
    actual = ok.get("actual", {})
    r.check("R1 state enabled inside the OOPIF passes with an f<n>:r<m> ref and frameId",
            ok["passed"] and str(actual.get("ref", "")).startswith("f") and ":" in actual.get("ref", "")
            and actual.get("frameId") == actual["ref"].split(":")[0], ok)
    disabled = expect(d, space, {"kind": "state", "locator": {"role": "button", "name": "Bloqueado dentro"},
                                 "state": "disabled"}, crossOriginFrames=True)
    r.check("R1 state disabled inside the OOPIF", disabled["passed"], disabled)
    enabled_bad = expect(d, space, {"kind": "state", "locator": {"role": "button", "name": "Bloqueado dentro"},
                                    "state": "enabled"}, ok=False, crossOriginFrames=True)
    r.check("R1 state mismatch inside the OOPIF -> EXPECT_FAILED mismatch",
            enabled_bad.get("reason") == "mismatch" and enabled_bad.get("actual", {}).get("frameId"), enabled_bad)

    value = expect(d, space, {"kind": "value", "locator": {"role": "textbox", "name": "Destino"},
                              "value": "Lima"}, crossOriginFrames=True)
    r.check("R1 value inside the OOPIF passes", value["passed"], value)
    value_bad = expect(d, space, {"kind": "value", "locator": {"role": "textbox", "name": "Destino"},
                                  "value": "Paris"}, ok=False, crossOriginFrames=True)
    r.check("R1 value mismatch inside the OOPIF shows the actual value",
            value_bad.get("reason") == "mismatch" and value_bad.get("actual", {}).get("value") == "Lima", value_bad)

    attr = expect(d, space, {"kind": "attribute", "locator": {"selector": "#link"}, "name": "data-kind",
                             "value": "help"}, crossOriginFrames=True)
    r.check("R1 attribute by selector inside the OOPIF passes", attr["passed"], attr)
    attr_bad = expect(d, space, {"kind": "attribute", "locator": {"selector": "#link"}, "name": "href",
                                 "value": "/otra"}, ok=False, crossOriginFrames=True)
    r.check("R1 attribute mismatch inside the OOPIF", attr_bad.get("reason") == "mismatch", attr_bad)

    count = expect(d, space, {"kind": "count", "locator": {"selector": "li.xi"}, "equals": 2},
                   crossOriginFrames=True)
    r.check("R1 count by selector counts the OOPIF elements", count["passed"], count)
    count_bad = expect(d, space, {"kind": "count", "locator": {"selector": "li.xi"}, "equals": 3},
                       ok=False, crossOriginFrames=True)
    r.check("R1 count mismatch -> actual count 2", count_bad.get("actual", {}).get("count") == 2, count_bad)
    count_default = expect(d, space, {"kind": "count", "locator": {"selector": "li.xi"}, "equals": 0})
    r.check("R1 default count does not see the OOPIF (0)", count_default["passed"], count_default)

    text = expect(d, space, {"kind": "text", "text": "Dentro del marco"}, crossOriginFrames=True)
    r.check("R1 page text includes the OOPIF text with crossOriginFrames", text["passed"], text)
    text_default = expect(d, space, {"kind": "text", "text": "Dentro del marco"}, ok=False)
    r.check("R1 page text without the option stays the top document", text_default.get("reason") == "mismatch",
            text_default)

    amb = expect(d, space, {"kind": "state", "locator": {"text": "Ayuda"}, "state": "visible"}, ok=False,
                 crossOriginFrames=True)
    candidates = amb.get("candidates", [])
    r.check("R1 ambiguous across documents: candidates name the frame of the OOPIF match",
            amb.get("reason") == "ambiguous" and any(c.get("frameId") for c in candidates)
            and any("frameId" not in c for c in candidates), amb)
    near = expect(d, space, {"kind": "state", "locator": {"role": "button", "name": "Pagarx"}, "state": "visible"},
                  ok=False, crossOriginFrames=True)
    r.check("R1 noMatch suggestions include OOPIF buttons with frameId",
            near.get("reason") == "noMatch" and any(c.get("frameId") for c in near.get("candidates", [])), near)

    if actual.get("ref"):
        d.call("click", {"space": space, "ref": actual["ref"]})
        paid = expect(d, space, {"kind": "text", "text": "Pagado dentro"}, crossOriginFrames=True)
        r.check("R1 the returned frame ref acts (click inside the OOPIF)", paid["passed"], paid)
    by_ref = d.call("expect", {"space": space, "crossOriginFrames": True,
                               "assert": {"kind": "state", "locator": {"ref": "f1:r1"}, "state": "visible"}}, ok=False)
    r.check("R1 crossOriginFrames with a ref locator -> INVALID_ARGUMENT", by_ref["code"] == "INVALID_ARGUMENT", by_ref)
    shot = d.call("expect", {"space": space, "crossOriginFrames": True,
                             "assert": {"kind": "screenshot", "baseline": "x"}}, ok=False)
    r.check("R1 crossOriginFrames with screenshot -> INVALID_ARGUMENT", shot["code"] == "INVALID_ARGUMENT", shot)
    step = d.call("plan", {"space": space, "steps": [
        {"op": "expect", "crossOriginFrames": True,
         "assert": {"kind": "count", "locator": {"selector": "li.xi"}, "equals": 2}}]})
    r.check("R1 plan step expect accepts crossOriginFrames", step["steps"][0]["ok"], step)

    # Cost (open question of the spec): one evaluation with 1 and with 4 OOPIFs.
    def timed(locator, equals):
        best = None
        for _ in range(5):
            res = d.call("expect", {"space": space, "timeoutMs": 0, "crossOriginFrames": True,
                                    "assert": {"kind": "count", "locator": locator, "equals": equals}})
            best = res["elapsedMs"] if best is None else min(best, res["elapsedMs"])
        return best
    plain = min(d.call("expect", {"space": space, "timeoutMs": 0,
                                  "assert": {"kind": "count", "locator": {"selector": "li.xi"}, "equals": 0}})["elapsedMs"]
                for _ in range(5))
    one = timed({"selector": "li.xi"}, 2)
    d.goto(space, fx.base + "/xmany")
    wait_frame_loaded(d, space, count=4)
    first = d.call("expect", {"space": space, "timeoutMs": 3000, "crossOriginFrames": True,
                              "assert": {"kind": "count", "locator": {"selector": "li.xi"}, "equals": 8}})
    four = timed({"selector": "li.xi"}, 8)
    print(f"R1 cost: no frames {plain} ms, 1 OOPIF {one} ms, 4 OOPIFs {four} ms "
          f"(first call with binding {first['elapsedMs']} ms)", flush=True)
    r.check("R1 four OOPIFs: count sums every frame (8) and one evaluation stays < 1 s",
            first["passed"] and four is not None and four < 1000, (first, four))
    return {"plain": plain, "one": one, "four": four, "firstBinding": first["elapsedMs"]}


def wait_frame_loaded(d, space, count=1, timeout=15):
    """The cross-origin iframes are in the frame tree (and loaded)."""
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        listing = d.call("frames", {"space": space}).get("frames", [])
        cross = [f for f in listing if f.get("crossOrigin") and "xchild" in (f.get("url") or "")]
        if len(cross) >= count:
            time.sleep(0.5)
            return True
        time.sleep(0.2)
    return False


def visual_followup(session, d, fx, r, shots):
    """R2 (animated mask), R4 (antialiasing), R5 (baselines folder), R6 (retention)."""
    fx.pages["/clock"] = CLOCK
    fx.pages["/aa0"] = AA.replace("__SHIFT__", "0")
    fx.pages["/aa1"] = AA.replace("__SHIFT__", "0.5")
    space = d.create_space(400, 200)

    # --- R2: mask over content that changes every 100 ms ---------------------------------
    d.goto(space, fx.base + "/clock")
    time.sleep(0.4)
    clock_mask = [{"x": 15, "y": 15, "width": 280, "height": 55}]
    d.call("expect", {"space": space, "assert": {"kind": "screenshot", "baseline": "clock",
                                                  "updateBaseline": True}})
    # Let the clock tick past the baseline frame (100 ms period); a capture 12 ms later may
    # still show the same text and pass, which is a test race, not a product bug.
    time.sleep(0.3)
    unmasked = d.call("expect", {"space": space, "timeoutMs": 1500,
                                 "assert": {"kind": "screenshot", "baseline": "clock"}}, ok=False)
    r.check("R2 clock without mask: every capture differs -> EXPECT_FAILED with diffPixels > 0",
            unmasked.get("reason") == "mismatch" and unmasked.get("actual", {}).get("diffPixels", 0) > 0
            and unmasked.get("attempts", 0) >= 3, unmasked)
    masked = d.call("expect", {"space": space, "timeoutMs": 0,
                               "assert": {"kind": "screenshot", "baseline": "clock", "mask": clock_mask}})
    r.check("R2 clock with a rectangle mask passes on the first capture (0 diff, masked > 0)",
            masked["passed"] and masked["attempts"] == 1 and masked["actual"]["diffPixels"] == 0
            and masked["actual"]["maskedPixels"] > 0, masked)
    clock_ref = ref_of(d, space, "#clock")
    if clock_ref:
        steady = [d.call("expect", {"space": space, "timeoutMs": 0,
                                    "assert": {"kind": "screenshot", "baseline": "clock",
                                               "mask": [{"ref": clock_ref}]}})
                  for _ in range(5)]
        r.check("R2 clock with a ref mask passes 5 times in a row while it keeps ticking",
                all(item["passed"] for item in steady), steady[-1])
    else:
        r.gap("R2 ref mask", "snapshot returned no node for #clock")

    # --- R4: antialias detection -------------------------------------------------------------
    caps = d.call("capabilities")["expect"]["visual"]
    r.check("R4 capabilities.expect.visual.antialiasDetection:true (default ignore)",
            caps.get("antialiasDetection") is True and caps.get("ignoreAntialiasingDefault") is True, caps)
    d.goto(space, fx.base + "/aa0")
    d.call("expect", {"space": space, "assert": {"kind": "screenshot", "baseline": "aa", "updateBaseline": True}})
    d.goto(space, fx.base + "/aa1")
    time.sleep(0.3)
    detected = d.call("expect", {"space": space, "timeoutMs": 0, "assert": {"kind": "screenshot", "baseline": "aa",
                                                                           "maxDiffRatio": 1}})
    counted = d.call("expect", {"space": space, "timeoutMs": 0, "assert": {"kind": "screenshot", "baseline": "aa",
                                                                          "maxDiffRatio": 1,
                                                                          "ignoreAntialiasing": False}})
    det, cnt = detected["actual"], counted["actual"]
    print(f"R4 half-pixel shift: default diff={det['diffPixels']} aa={det['antialiasedPixels']}; "
          f"ignoreAntialiasing:false diff={cnt['diffPixels']} aa={cnt['antialiasedPixels']}", flush=True)
    r.check("R4 a half-pixel shift yields antialiased pixels that the default ignores",
            det["antialiasedPixels"] > 0 and det["diffPixels"] < cnt["diffPixels"]
            and cnt["antialiasedPixels"] == 0, (det, cnt))
    r.check("R4 ignoreAntialiasing:false counts them (expected echoes the flag)",
            counted["expected"].get("ignoreAntialiasing") is False
            and cnt["diffPixels"] == det["diffPixels"] + det["antialiasedPixels"], counted)
    strict = d.call("expect", {"space": space, "timeoutMs": 0, "assert": {"kind": "screenshot", "baseline": "aa",
                                                                         "ignoreAntialiasing": False}}, ok=False)
    diff_png = pathlib.Path(strict.get("actual", {}).get("diffPath", "/nonexistent"))
    r.check("R4 opt-out fails strictly and still writes the diff PNG", strict.get("reason") == "mismatch"
            and diff_png.is_file(), strict)

    # --- R5: configurable baselines folder ----------------------------------------------------
    dirs = d.call("artifacts", {"action": "dirs"})["dirs"]
    base_row = dirs.get("baselines", {})
    r.check("R5 artifacts dirs lists baselines, default under screenshots (nothing moved)",
            base_row.get("via") == "default" and base_row.get("path") == str(shots / "baselines")
            and base_row.get("defaultUnder") == "screenshots" and base_row.get("flag") == "--baselines-dir"
            and base_row.get("env") == "NAUTAZ_BASELINES_DIR", base_row)
    repo = session.root / "repo" / "visual-baselines"
    changed = d.call("artifacts", {"action": "setDirs", "baselines": str(repo)})
    r.check("R5 setDirs baselines applies at once (via config)",
            changed["dirs"]["baselines"]["via"] == "config" and changed["dirs"]["baselines"]["path"] == str(repo),
            changed["dirs"]["baselines"])
    d.goto(space, fx.base + "/aa0")
    made = d.call("expect", {"space": space, "assert": {"kind": "screenshot", "baseline": "repo-aa",
                                                         "updateBaseline": True}})
    r.check("R5 updateBaseline writes into the configured folder",
            (repo / "repo-aa.png").is_file() and (repo / "repo-aa.json").is_file()
            and made.get("baselinePath") == str(repo / "repo-aa.png")
            and not (shots / "baselines" / "repo-aa.png").exists(), made)
    again = d.call("expect", {"space": space, "assert": {"kind": "screenshot", "baseline": "repo-aa"}})
    r.check("R5 comparison reads from the configured folder", again["passed"], again)
    old = d.call("expect", {"space": space, "assert": {"kind": "screenshot", "baseline": "aa"}}, ok=False)
    r.check("R5 the old folder is not read while another is configured (migration = copy the files)",
            old["code"] == "EXPECT_BASELINE_MISSING", old)
    d.call("artifacts", {"action": "reset", "kinds": ["baselines"]})
    back = d.call("expect", {"space": space, "assert": {"kind": "screenshot", "baseline": "aa"}})
    r.check("R5 reset baselines -> back to <screenshots>/baselines", back["passed"], back)

    # --- R6: retention prunes diffs/, never baselines -----------------------------------------
    diffs = sorted((shots / "diffs").glob("*.png"))
    baselines = sorted((shots / "baselines").iterdir())
    old_time = time.time() - 7200
    for path in diffs + baselines + sorted(repo.iterdir()):
        os.utime(path, (old_time, old_time))
    env = session.env(display=False)
    usage = subprocess.run([str(session.binary), "artifacts", "usage"], capture_output=True, text=True,
                           env=env, timeout=30)
    usage_json = json.loads(usage.stdout.strip().splitlines()[-1]) if usage.stdout.strip() else {}
    r.check("R6 artifacts usage lists the baselines folder as never pruned",
            str(shots / "baselines") in usage_json.get("neverPruned", []), usage_json)
    prune = subprocess.run([str(session.binary), "artifacts", "prune", "--max-age-hours", "1"],
                           capture_output=True, text=True, env=env, timeout=30)
    pruned = json.loads(prune.stdout.strip().splitlines()[-1]) if prune.stdout.strip() else {}
    deleted = [path for unit in pruned.get("deleted", []) for path in unit["paths"]]
    r.check("R6 prune deletes every old diff PNG (actual + diff per comparison)",
            len(diffs) >= 2 and all(not path.exists() for path in diffs)
            and all(str(path) in deleted for path in diffs), (len(diffs), pruned.get("deleted", [])[:3]))
    r.check("R6 prune never touches the baselines (default and configured folder)",
            all(path.exists() for path in baselines) and all(path.exists() for path in repo.iterdir())
            and not any("/baselines/" in path or "visual-baselines" in path for path in deleted),
            [str(p) for p in baselines])
    after = d.call("expect", {"space": space, "assert": {"kind": "screenshot", "baseline": "aa"}})
    r.check("R6 a pruned diffs folder does not affect comparisons", after["passed"], after)


def baselines_flag(session, fx, r):
    """R5: `--baselines-dir` at startup wins over the saved folder."""
    flagged = session.root / "flag-baselines"
    d = Daemon(session, name="flag", extra_args=("--headless", "--baselines-dir", str(flagged))
               if not os.environ.get("DISPLAY") else ("--baselines-dir", str(flagged)))
    assert d.ready(), d.stderr_path.read_text()
    try:
        row = d.call("artifacts", {"action": "dirs"})["dirs"]["baselines"]
        r.check("R5 --baselines-dir: via flag", row["via"] == "flag" and row["path"] == str(flagged), row)
        space = d.create_space(400, 200)
        d.goto(space, fx.base + "/aa0")
        d.call("expect", {"space": space, "assert": {"kind": "screenshot", "baseline": "flagged",
                                                      "updateBaseline": True}})
        r.check("R5 --baselines-dir: references written there",
                (flagged / "flagged.png").is_file(), sorted(p.name for p in flagged.glob("*")))
    finally:
        d.shutdown()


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
        d.call("space.release", {"space": vspace, "lease": lease})

        # --- spec 029 ----------------------------------------------------------------------------
        cross_origin(d, fx, r)
        visual_followup(session, d, fx, r, shots)
    finally:
        d.shutdown()
    try:
        baselines_flag(session, fx, r)
    finally:
        fx.close()


if __name__ == "__main__":
    run_gate("expect", body)
