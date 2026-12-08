#!/usr/bin/env python3
"""Spec 043-C E2E: review simulations (R05) and findings promoted to checks (R06), with
real CEF, headless, local fixtures only (no network).

  C1  capabilities: emulation lists the simulations (field, media feature, values, kind).
  C2  each site-preference simulation flips its media query (matchMedia and the computed
      style a real @media rule sets): prefers-color-scheme, prefers-reduced-motion,
      forced-colors, prefers-contrast, prefers-reduced-transparency.
  C3  simulations add up (a later one never drops an earlier one) and stay per space.
  C4  clear removes one simulation and keeps the rest; reset removes all; clear only
      accepts simulation fields; a plan step can clear too.
  C5  the vision-deficiency filter changes how the page is painted (real pixel), not the
      page's media queries, and is removable; forced-colors also repaints (measured), so
      both are reported as `rendering`, the rest as `sitePreference`.
  C6  an audit finding carries its typed check (rule + element scope + assert); run as a
      command and as a plan step it fails with EXPECT_FAILED on the defective page.
  C7  after the fix the same checks pass; a vanished element is ELEMENT_NOT_FOUND.
  C8  canopy style proposes a check that freezes what it read; with `expect` it is an
      assertion: the defective CTA color fails (styleMismatch), the fixed one passes, also
      as a plan step; no match is NO_MATCH.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s3_review043c.py $PWD/target/debug/nautaz
"""
import argparse
import http.server
import json
import os
import pathlib
import shutil
import struct
import sys
import tempfile
import threading
import time
import zlib

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from e2e_s3_canopy import App, Results, code, ok, result  # noqa: E402

PNG = bytes.fromhex(
    "89504e470d0a1a0a0000000d4948445200000001000000010806000000"
    "1f15c4890000000d49444154789c6360f8cfc0f01f0005000201e5270ee20000000049454e44ae426082")

MEDIA = """<!doctype html><html lang=es><meta charset=utf-8><title>media</title>
<style>
body{margin:0;font:16px sans-serif;background:#fff;color:#000}
#scheme{color:rgb(0, 0, 0)}
@media (prefers-color-scheme: dark){#scheme{color:rgb(255, 255, 255)}}
#motion{transition-duration:1s}
@media (prefers-reduced-motion: reduce){#motion{transition-duration:0s}}
#forced{outline-style:none}
@media (forced-colors: active){#forced{outline-style:solid}}
#contrast{font-weight:400}
@media (prefers-contrast: more){#contrast{font-weight:700}}
#transp{opacity:0.5}
@media (prefers-reduced-transparency: reduce){#transp{opacity:1}}
#red{width:240px;height:120px;background:rgb(220, 30, 30)}
</style>
<p id=scheme>esquema</p><p id=motion>movimiento</p><p id=forced>forzado</p>
<p id=contrast>contraste</p><p id=transp>transparencia</p><div id=red></div>
<script>
const q = {scheme: '(prefers-color-scheme: dark)', motion: '(prefers-reduced-motion: reduce)',
  forced: '(forced-colors: active)', contrast: '(prefers-contrast: more)',
  transp: '(prefers-reduced-transparency: reduce)'};
const show = () => { document.title = Object.entries(q)
  .map(([k, v]) => k + '=' + (matchMedia(v).matches ? 1 : 0)).join(';'); };
show();
for (const v of Object.values(q)) matchMedia(v).addEventListener('change', show);
</script>"""

SHOP = """<!doctype html><html lang=es><meta charset=utf-8><title>shop</title>
<style>body{margin:0;font:16px/1.5 sans-serif;color:#172a30;background:#fff}
.cta{display:block;margin:16px;padding:8px 16px;border:0;font-size:16px;
  background:#ffffff;color:__CTA__}</style>
<main>
<h1>Tienda</h1>
<img class=hero src="/px.png" width=40 height=40 __ALT__>
<button class=cta>Comprar</button>
__EXTRA__
</main>"""

SIMULATED = {
    "colorScheme": ("dark", "scheme", "#scheme", "color", "rgb(255, 255, 255)"),
    "reducedMotion": ("reduce", "motion", "#motion", "transition-duration", "0s"),
    "forcedColors": ("active", "forced", "#forced", "outline-style", "solid"),
    "contrast": ("more", "contrast", "#contrast", "font-weight", "700"),
    "reducedTransparency": ("reduce", "transp", "#transp", "opacity", "1"),
}


def serve():
    class Handler(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            path, _, query = self.path.partition("?")
            fixed = "fixed=1" in query
            kind = "text/html; charset=utf-8"
            if path == "/px.png":
                body, kind = PNG, "image/png"
            elif path == "/media":
                body = MEDIA.encode()
            elif path == "/shop":
                body = (SHOP.replace("__CTA__", "#236f7a" if fixed else "#999999")
                        .replace("__ALT__", 'alt="Producto"' if fixed else "")
                        .replace("__EXTRA__", "" if "gone=1" not in query else "")).encode()
                if "gone=1" in query:
                    body = body.replace(b'<img class=hero', b'<span class=x').replace(b'<button class=cta>Comprar</button>', b'')
            else:
                self.send_response(404)
                self.end_headers()
                return
            self.send_response(200)
            self.send_header("Content-Type", kind)
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def log_message(self, *_):
            pass

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server


def fields(title):
    return dict(part.split("=", 1) for part in (title or "").split(";") if "=" in part)


def title_of(app, space):
    return fields(app.call("status", {"space": space}).get("title"))


def wait_title(app, space, predicate, timeout=5.0):
    end = time.monotonic() + timeout
    last = {}
    while time.monotonic() < end:
        last = title_of(app, space)
        if predicate(last):
            return True, last
        time.sleep(0.15)
    return False, last


def open_page(app, url, viewport=(1024, 768)):
    space = app.call("space.create", {"viewport": {"width": viewport[0], "height": viewport[1]}})["space"]
    navigate(app, space, url)
    return space


def navigate(app, space, url):
    app.call("navigate", {"space": space, "url": url})
    app.call("wait", {"space": space, "condition": {"kind": "load"}, "timeoutMs": 30000}, timeout=40)
    time.sleep(0.4)


def style_value(app, space, selector, prop):
    reply = app.raw("canopy", {"space": space, "action": "style", "selector": selector,
                               "properties": [prop]})
    matches = result(reply).get("matches") or [{}]
    return matches[0].get("values", {}).get(prop)


def read_png(path):
    data = open(path, "rb").read()
    pos = 8
    idat = b""
    while pos < len(data):
        length, kind = struct.unpack(">I4s", data[pos:pos + 8])
        chunk = data[pos + 8:pos + 8 + length]
        if kind == b"IHDR":
            width, height, depth, ctype = struct.unpack(">IIBB", chunk[:10])
        elif kind == b"IDAT":
            idat += chunk
        pos += 12 + length
    raw = zlib.decompress(idat)
    bpp = 4 if ctype == 6 else 3
    stride = width * bpp
    rows, prev, i = [], bytearray(stride), 0
    for _ in range(height):
        f = raw[i]; i += 1
        line = bytearray(raw[i:i + stride]); i += stride
        for x in range(stride):
            a = line[x - bpp] if x >= bpp else 0
            b = prev[x]
            c = prev[x - bpp] if x >= bpp else 0
            if f == 1: line[x] = (line[x] + a) & 255
            elif f == 2: line[x] = (line[x] + b) & 255
            elif f == 3: line[x] = (line[x] + (a + b) // 2) & 255
            elif f == 4:
                p = a + b - c; pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                pr = a if pa <= pb and pa <= pc else (b if pb <= pc else c)
                line[x] = (line[x] + pr) & 255
        rows.append(bytes(line)); prev = line
    return width, height, bpp, rows


def pixel(path, x, y):
    w, h, bpp, rows = read_png(path)
    o = x * bpp
    return tuple(rows[y][o:o + 3])




def pixel(app, space):
    """The real painted pixel at the center of #red (viewport screenshot)."""
    reply = app.raw("canopy", {"space": space, "action": "style", "selector": "#red",
                               "properties": ["color"]})
    rect = (result(reply).get("matches") or [{}])[0].get("rect") or {}
    shot = result(app.raw("screenshot", {"space": space}))
    if not shot.get("path") or not rect:
        return None
    _, _, bpp, rows = read_png(shot["path"])
    x = int(rect["x"] + rect["width"] / 2)
    y = int(rect["y"] + rect["height"] / 2)
    return tuple(rows[y][x * bpp:x * bpp + 3])


def emulate(app, space, **params):
    return app.raw("emulation", dict(space=space, **params))


def run(app, base, r):
    caps = app.call("capabilities")
    emu = caps.get("emulation", {})
    sims = {s["field"]: s for s in emu.get("simulations", {}).get("fields", [])}
    r.check("C1 capabilities list six simulations with media feature and kind",
            set(sims) == {"colorScheme", "reducedMotion", "forcedColors", "contrast",
                          "reducedTransparency", "visionDeficiency"}
            and sims["forcedColors"].get("mediaFeature") == "forced-colors"
            and sims["visionDeficiency"].get("kind") == "rendering"
            and sims["forcedColors"].get("kind") == "rendering"
            and sims["contrast"].get("kind") == "sitePreference"
            and "forcedColors" in emu.get("supported", []), json.dumps(emu)[:600])

    space = open_page(app, f"{base}/media")
    other = open_page(app, f"{base}/media")
    base_title = title_of(app, space)
    r.check("C2 fixture starts with every media query off",
            base_title == {k: "0" for k in ("scheme", "motion", "forced", "contrast", "transp")}, base_title)
    for field, (value, flag, selector, prop, expected) in SIMULATED.items():
        before = style_value(app, space, selector, prop)
        reply = emulate(app, space, **{field: value})
        hit, title = wait_title(app, space, lambda t, flag=flag: t.get(flag) == "1")
        after = style_value(app, space, selector, prop)
        r.check(f"C2 {field}={value}: matchMedia flips and the @media rule applies",
                ok(reply) and hit and after == expected and before != after,
                {"reply": reply.get("error"), "title": title, "before": before, "after": after})
    title = title_of(app, space)
    r.check("C3 simulations add up: all five media queries on at once",
            all(title.get(k) == "1" for k in ("scheme", "motion", "forced", "contrast", "transp")), title)
    r.check("C3 another space is untouched (per space, never the profile)",
            title_of(app, other) == {k: "0" for k in ("scheme", "motion", "forced", "contrast", "transp")},
            title_of(app, other))
    state = result(app.raw("status", {"space": space})).get("emulation") or {}
    r.check("C3 status reports the simulations",
            state.get("forcedColors") == "active" and state.get("contrast") == "more", state)

    reply = emulate(app, space, clear=["contrast"])
    _, title = wait_title(app, space, lambda t: t.get("contrast") == "0")
    r.check("C4 clear removes one simulation and keeps the others",
            ok(reply) and title.get("contrast") == "0"
            and all(title.get(k) == "1" for k in ("scheme", "motion", "forced", "transp"))
            and "contrast" not in result(reply).get("emulation", {}), (reply, title))
    reply = emulate(app, space, clear=["dpr"])
    r.check("C4 clear accepts simulation fields only", code(reply) == "INVALID_EMULATION", reply)
    reply = emulate(app, space, contrast="more", clear=["contrast"])
    r.check("C4 a field cannot be set and cleared at once", code(reply) == "INVALID_EMULATION", reply)
    plan = app.raw("plan", {"space": space, "steps": [
        {"op": "emulation", "clear": ["forcedColors", "reducedTransparency"]}]})
    _, title = wait_title(app, space, lambda t: t.get("forced") == "0" and t.get("transp") == "0")
    r.check("C4 a plan step clears simulations",
            ok(plan) and title.get("forced") == "0" and title.get("transp") == "0"
            and title.get("scheme") == "1", (plan.get("error"), title))
    reply = emulate(app, space, reset=True)
    _, title = wait_title(app, space, lambda t: all(v == "0" for v in t.values()) and t)
    r.check("C4 reset removes every simulation",
            ok(reply) and title == {k: "0" for k in ("scheme", "motion", "forced", "contrast", "transp")}, title)

    # C5: the vision filter is a paint filter, not a media feature.
    red = pixel(app, space)
    reply = emulate(app, space, visionDeficiency="achromatopsia")
    time.sleep(0.6)
    gray = pixel(app, space)
    title = title_of(app, space)
    r.check("C5 achromatopsia paints the red block gray (real pixel)",
            ok(reply) and red and gray and red[0] > red[1] + 100
            and max(gray) - min(gray) <= 6, {"red": red, "gray": gray, "reply": reply.get("error")})
    r.check("C5 the vision filter changes no media query",
            all(v == "0" for v in title.values()), title)
    emulate(app, space, clear=["visionDeficiency"])
    time.sleep(0.6)
    back = pixel(app, space)
    r.check("C5 clearing the filter restores the colors", back and abs(back[0] - red[0]) <= 6, (red, back))
    # forced-colors is more than a media query in Chromium: it repaints with the palette.
    emulate(app, space, forcedColors="active")
    time.sleep(0.6)
    forced = pixel(app, space)
    emulate(app, space, clear=["forcedColors"])
    time.sleep(0.6)
    restored = pixel(app, space)
    r.check("C5 forcedColors also repaints (kind rendering): the author background is replaced",
            forced and red and forced != red and restored and abs(restored[0] - red[0]) <= 6,
            {"red": red, "forced": forced, "restored": restored})
    app.raw("space.close", {"space": other})

    # C6–C7: audit findings as typed checks.
    navigate(app, space, f"{base}/shop")
    report = result(app.raw("audit", {"space": space}, timeout=90))
    findings = report.get("findings", [])
    alt = next((f for f in findings if f["ruleId"] == "img.alt" and f["status"] == "fail"), None)
    contrast = next((f for f in findings if f["ruleId"] == "contrast.text" and f["status"] == "fail"), None)
    r.check("C6 the defective shop fails img.alt and contrast.text, each with a check",
            alt is not None and contrast is not None and alt.get("check") and contrast.get("check"),
            json.dumps(findings)[:900])
    if not (alt and contrast and alt.get("check") and contrast.get("check")):
        return
    checks = [alt["check"], contrast["check"]]
    r.check("C6 checks are typed audit steps scoped to the element, never a ref",
            all(c["op"] == "audit" and c["assert"] is True and len(c["rules"]) == 1
                and "ref" not in json.dumps(c.get("scope", {})) for c in checks), checks)

    def run_check(check):
        params = {k: v for k, v in check.items() if k != "op"}
        return app.raw("audit", dict(space=space, **params), timeout=90)

    failed = [run_check(c) for c in checks]
    r.check("C6 each check fails on the defect with EXPECT_FAILED auditFailed",
            all(code(f) == "EXPECT_FAILED" and f["error"].get("reason") == "auditFailed"
                for f in failed), [f.get("error") for f in failed])
    plan = app.raw("plan", {"space": space, "stopOnError": False, "steps": checks}, timeout=120)
    steps = result(plan).get("steps") or (plan.get("error") or {}).get("details", {}).get("steps") or []
    r.check("C6 as plan steps they fail too, with the details",
            len(steps) == 2 and all(not s.get("ok") and s["error"]["code"] == "EXPECT_FAILED"
                                    and s["error"].get("details", {}).get("reason") == "auditFailed"
                                    for s in steps), json.dumps(plan)[:900])
    navigate(app, space, f"{base}/shop?fixed=1")
    passed = [run_check(c) for c in checks]
    r.check("C7 after the fix the same checks pass",
            all(ok(p) and result(p)["summary"]["fail"] == 0 for p in passed), [p.get("error") for p in passed])
    plan = app.raw("plan", {"space": space, "steps": checks}, timeout=120)
    r.check("C7 the plan passes after the fix",
            ok(plan) and all(s.get("ok") for s in result(plan).get("steps", [])), json.dumps(plan)[:600])
    navigate(app, space, f"{base}/shop?gone=1")
    gone = run_check(contrast["check"])
    r.check("C7 a vanished element is not a pass (ELEMENT_NOT_FOUND)",
            code(gone) == "ELEMENT_NOT_FOUND", gone)

    # C8: style read -> check; `expect` is an assertion.
    navigate(app, space, f"{base}/shop")
    read = app.raw("canopy", {"space": space, "action": "style", "selector": ".cta",
                              "properties": ["color", "font-size"]})
    proposed = result(read).get("proposedCheck")
    r.check("C8 a style read proposes the check that freezes its values",
            ok(read) and proposed and proposed["expect"].get("color") == "rgb(153, 153, 153)"
            and proposed.get("selector") == ".cta", proposed)
    if proposed:
        again = app.raw("canopy", {"space": space, **{k: v for k, v in proposed.items() if k != "op"}})
        r.check("C8 the proposed check passes on the page it was read from", ok(again), again.get("error"))
    brand = {"op": "canopy", "action": "style", "selector": ".cta",
             "expect": {"color": "rgb(35, 111, 122)"}}
    params = {k: v for k, v in brand.items() if k != "op"}
    fail = app.raw("canopy", dict(space=space, **params))
    details = fail.get("error") or {}
    r.check("C8 the expected brand color fails on the defect (styleMismatch with the actual)",
            code(fail) == "EXPECT_FAILED" and details.get("reason") == "styleMismatch"
            and details.get("actual", {}).get("color") == "rgb(153, 153, 153)", fail.get("error"))
    plan = app.raw("plan", {"space": space, "steps": [brand]})
    r.check("C8 as a plan step it fails too", not ok(plan) or not all(
        s.get("ok") for s in result(plan).get("steps", [])), json.dumps(plan)[:500])
    navigate(app, space, f"{base}/shop?fixed=1")
    r.check("C8 after the fix the style check passes",
            ok(app.raw("canopy", dict(space=space, **params))), "")
    plan = app.raw("plan", {"space": space, "steps": [brand]})
    r.check("C8 the plan passes after the fix",
            ok(plan) and all(s.get("ok") for s in result(plan).get("steps", [])), json.dumps(plan)[:500])
    missing = app.raw("canopy", {"space": space, "action": "style", "selector": ".nope",
                                 "expect": {"color": "rgb(0, 0, 0)"}})
    r.check("C8 no match is NO_MATCH, not a style failure", code(missing) == "NO_MATCH", missing)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    args = parser.parse_args()
    binary = str(pathlib.Path(args.binary).resolve())
    work = pathlib.Path(tempfile.mkdtemp(prefix="nautaz-e2e-043c-"))
    env = dict(os.environ)
    env["NAUTAZ_ARTIFACTS"] = str(work / "artifacts")
    env.setdefault("LD_LIBRARY_PATH", str(pathlib.Path(binary).parent))
    server = serve()
    base = f"http://127.0.0.1:{server.server_address[1]}"
    r = Results()
    app = App(binary, work, env)
    try:
        if not r.check("C0 headless daemon ready", app.wait_ready()):
            print((work / "nautaz.err").read_text()[-3000:])
            return 1
        run(app, base, r)
    finally:
        app.stop()
        server.shutdown()
        shutil.rmtree(work, ignore_errors=True)
    print(f"\n{r.passed} PASS / {r.failed} FAIL")
    return 0 if r.failed == 0 else 1


if __name__ == "__main__":
    sys.exit(main())
