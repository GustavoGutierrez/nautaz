#!/usr/bin/env python3
"""Spec 041 E2E: design QA tools (real CEF, headless, local fixture, no network).

  Q1  capabilities: canopy style/align, font matching, pointer locators.
  Q2  canopy style: 4px radius and 0.5px border of inputs (folded shorthands), allowlist
      errors, ::before, limit/truncation, by role+name and by ref.
  Q3  canopy style state: :hover and :focus colors read without moving the mouse or focus;
      the forced state is gone afterwards (normal color again, no mouseenter, no focus).
  Q4  canopy font: declared 600 with 400/700 faces selects 700 (mismatch + note), italic
      without an italic face is synthesized, bold synthesis with a 400-only family, and a
      real variable font (Manrope.ttf from the brand assets, OFL) covers 600 (variable:true).
      Font src query values are redacted.
  Q5  canopy align: header label vs every cell of its column, offset by the scrollbar
      gutter of the scrolling body (delta matches the measured gutter); by index; errors.
  Q6  hover/click/scrollTo/drag/act/plan by locator (selector, role+name), the page sees
      mouseenter; ambiguity and not-found errors with near candidates; find `near` for an
      exact name with an icon ligature ("add Create new universe").
  Q7  expect url with a guessed field lists the fields and match modes.
  Q8  MCP: inspect canopy style/align, act hover by locator.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s3_design_qa.py $PWD/target/debug/nautaz
"""
import argparse
import http.server
import json
import os
import pathlib
import shutil
import sys
import tempfile
import threading
import time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from e2e_s3_canopy import App, Results, code, mcp_call, ok, open_page, result  # noqa: E402

ROOT = pathlib.Path(__file__).resolve().parent.parent
ASSETS = ROOT / "docs/manual-marca/assets"
FONTS = {
    "/regular.ttf": ASSETS / "Manrope-Regular.ttf",
    "/bold.ttf": ASSETS / "Manrope-Bold.ttf",
    "/var.ttf": ASSETS / "Manrope.ttf",  # variable font (wght 200-800), default instance ExtraLight
}

STYLE = """
@font-face{font-family:'Fixture Sans';src:url('/regular.ttf?token=FONTSECRET42') format('truetype');font-weight:400;font-style:normal}
@font-face{font-family:'Fixture Sans';src:url('/bold.ttf') format('truetype');font-weight:700;font-style:normal}
@font-face{font-family:'Fixture Light';src:url('/regular.ttf') format('truetype');font-weight:400}
@font-face{font-family:'Fixture Var';src:url('/var.ttf') format('truetype');font-weight:200 800}
@font-face{font-family:'Fixture Subset';src:url('/bold.ttf?subset=cyrillic') format('truetype');font-weight:600;unicode-range:U+0400-045F,U+0490-0491}
@font-face{font-family:'Fixture Subset';src:url('/bold.ttf?subset=latin') format('truetype');font-weight:600;unicode-range:U+0000-00FF,U+0131,U+2000-206F}
body{margin:0;font:16px/1.5 sans-serif;color:#172a30;background:#fff}
.field{display:block;margin:8px 20px;width:220px;height:32px;border:0.5px solid #79747e;border-radius:4px;padding:0 12px}
.new-item{position:absolute;left:300px;top:10px;width:220px;height:40px;border:0;outline:none;
  background:rgb(35, 111, 122);color:#fff;font-size:15px}
.new-item:hover{background:rgb(16, 62, 72)}
.new-item:focus{background:rgb(178, 60, 53)}
.badge::before{content:'';display:inline-block;width:8px;height:8px;border-radius:50%;background:#b23c35}
.semi{font-family:'Fixture Sans',sans-serif;font-weight:600;font-size:20px}
.ital{font-family:'Fixture Sans',sans-serif;font-weight:400;font-style:italic;font-size:20px}
.heavy{font-family:'Fixture Light',sans-serif;font-weight:700;font-size:20px}
.var{font-family:'Fixture Var',sans-serif;font-weight:600;font-size:20px}
#grid{position:absolute;left:20px;top:360px;width:400px}
.hrow,.row{display:flex}
.hcell,.cell{flex:1;text-align:center;height:24px}
#body{height:96px;overflow-y:scroll}
#drop{position:absolute;left:600px;top:120px;width:80px;height:80px;background:#e7eef0}
#far{position:absolute;left:20px;top:2400px}
#spacer{height:2600px}
.slow{position:absolute;left:700px;top:10px;width:160px;height:36px;border:1px solid rgb(249, 160, 29);
  background-color:rgb(249, 160, 29);color:rgb(0, 0, 0);
  transition:background-color 2s, color 2s, border-color 2s}
.slow:hover{background-color:#FFCF89;color:rgb(40, 40, 40)}
.slow:active{background-color:rgb(10, 20, 30)}
.slow-link{position:absolute;left:700px;top:60px;color:rgb(75, 114, 137);transition:color 2s}
.slow-link:hover{color:rgb(200, 30, 60)}
.subset{font-family:'Fixture Subset',sans-serif;font-weight:600;font-size:18px}
"""
ROWS = "".join(f"<div class=row><span class=cell><span class=cl1>Ana {i}</span></span>"
               f"<span class=cell><span class=cl2>{i * 7}</span></span></div>" for i in range(1, 9))
BODY = f"""
<input class=field id=user aria-label="Usuario"><input class=field id=pass aria-label="Clave">
<button class=new-item id=create><span class=icon aria-hidden=false>add</span> Create new universe</button>
<p class=badge id=badge>Nuevo</p>
<p class=semi id=semi>Semibold declarado</p>
<p class=ital id=ital>Cursiva sin cara</p>
<p class=heavy id=heavy>Negrita sintetizada</p>
<p class=var id=var>Fuente variable</p>
<p class=subset id=subset-latin>Universes</p>
<p class=subset id=subset-cyr>Мир</p>
<button class=slow id=slow>Transición lenta</button>
<a class=slow-link id=slow-link href="#x">Enlace lento</a>
<div id=drop>Soltar</div>
<div id=grid>
  <div class=hrow id=head><span class=hcell><span class=hl1>Nombre</span></span><span class=hcell><span class=hl2>Total</span></span></div>
  <div id=body>{ROWS}</div>
</div>
<p id=far>Pie de página</p>
<div id=spacer></div>
<script>
window.enters = 0;
const b = document.getElementById('create');
b.addEventListener('mouseenter', () => {{ window.enters += 1; document.title = 'enter:' + window.enters; }});
b.addEventListener('click', () => {{ document.title = 'clicked'; }});
document.getElementById('drop').addEventListener('mouseenter', () => {{ document.title = 'drop-enter'; }});
</script>
"""
PAGE = ("<!doctype html><html lang=es><meta charset=utf-8><title>start</title><style>" + STYLE +
        "</style>" + BODY)


def serve():
    class Handler(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            path = self.path.split("?")[0]
            if path in FONTS:
                body, kind = FONTS[path].read_bytes(), "font/ttf"
            elif path == "/page":
                body, kind = PAGE.encode(), "text/html; charset=utf-8"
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


def title(app, space, settle=0.15):
    time.sleep(settle)
    return app.call("status", {"space": space}).get("title")


def style(app, space, **params):
    return app.canopy(space, action="style", **params)


def background(reply):
    matches = result(reply).get("matches") or [{}]
    return matches[0].get("values", {}).get("background-color")


def run(app, base, r, work, binary, env):
    caps = app.call("capabilities")
    canopy_caps = caps.get("canopy", {})
    r.check("Q1 capabilities: style/align actions, states and pointer locators",
            "style" in canopy_caps.get("actions", []) and "align" in canopy_caps.get("actions", [])
            and "hover" in canopy_caps.get("style", {}).get("states", [])
            and "locator" in caps.get("pointerTargets", {}).get("forms", [])
            and "matching" in canopy_caps.get("font", ""), json.dumps(canopy_caps)[:400])

    space = open_page(app, f"{base}/page")
    time.sleep(0.6)  # webfonts

    # Q2 style
    reply = style(app, space, selector="input.field", properties=["border-radius", "border"])
    matches = result(reply).get("matches", [])
    first = matches[0]["values"] if matches else {}
    r.check("Q2 style: two inputs, 4px radius folded into the shorthand",
            ok(reply) and len(matches) == 2 and first.get("border-radius") == "4px"
            and "border-top-left-radius" not in first, reply)
    r.check("Q2 style: 0.5px border width/style/color read",
            first.get("border-top-width") in ("0.5px", "1px") and first.get("border-top-style") == "solid"
            and first.get("border-top-color") == "rgb(121, 116, 126)"
            and matches[0].get("rect", {}).get("width", 0) > 200, first)
    # Chromium snaps a border width below one device pixel to 1 device pixel (DPR 1 here).
    r.check("Q2 style: 0.5px border computes to 1px at DPR 1", first.get("border-top-width") == "1px",
            first.get("border-top-width"))
    reply = style(app, space, selector=".badge", pseudo="::before", properties=["border-radius", "width"])
    vals = (result(reply).get("matches") or [{}])[0].get("values", {})
    r.check("Q2 style: ::before pseudo-element", ok(reply) and vals.get("border-radius") == "50%"
            and vals.get("width") == "8px", reply)
    reply = style(app, space, role="textbox", name="Usuar", properties=["height"])
    r.check("Q2 style by role+name (Canopy substring rule)",
            ok(reply) and result(reply).get("total") == 1
            and result(reply)["matches"][0]["values"].get("height") == "32px", reply)
    reply = style(app, space, selector=".cell", limit=3, properties=["text-align"])
    r.check("Q2 style limit and truncation", ok(reply) and len(result(reply)["matches"]) == 3
            and result(reply)["total"] == 16 and result(reply)["truncated"] is True, result(reply).get("total"))
    reply = style(app, space, selector="input", properties=["content"])
    r.check("Q2 style allowlist: content refused with the allowed list",
            code(reply) == "INVALID_ARGUMENT" and "allowed" in reply["error"]["message"], reply)
    reply = style(app, space, selector="input", properties=["colour"])
    r.check("Q2 style allowlist: unknown property", code(reply) == "INVALID_ARGUMENT", reply)
    ref = app.call("find", {"space": space, "locator": {"selector": "#create"}})["matches"][0]["ref"]
    reply = style(app, space, ref=ref, properties=["background-color", "border-radius", "cursor"])
    r.check("Q2 style by ref with defaults folded", ok(reply)
            and background(reply) == "rgb(35, 111, 122)", reply)

    # Q3 forced states (before any real pointer move)
    reply = style(app, space, selector="button.new-item", state="hover", properties=["background-color"])
    r.check("Q3 :hover color read without the mouse", ok(reply)
            and background(reply) == "rgb(16, 62, 72)"
            and result(reply).get("state", {}).get("restored") is True
            and result(reply)["state"].get("nodes") == 1, reply)
    after = style(app, space, selector="button.new-item", properties=["background-color"])
    r.check("Q3 hover is not left forced", background(after) == "rgb(35, 111, 122)", after)
    r.check("Q3 forcing :hover fired no mouseenter", title(app, space) == "start", title(app, space))
    reply = style(app, space, role="button", name="Create new universe", state="focus",
                  properties=["background-color"])
    r.check("Q3 :focus color read without moving focus", background(reply) == "rgb(178, 60, 53)", reply)
    after = style(app, space, selector="button.new-item", properties=["background-color"])
    r.check("Q3 focus is not left forced", background(after) == "rgb(35, 111, 122)", after)
    reply = style(app, space, selector="button.new-item", state="hovered")
    r.check("Q3 unknown state lists the valid ones", code(reply) == "INVALID_ARGUMENT"
            and "focus-visible" in reply["error"]["message"], reply)
    reply = style(app, space, selector="#nothing-here", state="hover")
    r.check("Q3 no match with a state: empty result, nothing forced",
            ok(reply) and result(reply)["total"] == 0 and result(reply)["state"]["nodes"] == 0, reply)

    # Q3b forced states on transitioned properties (2 s): the end state, never the start
    reply = style(app, space, selector="#slow", state="hover", properties=["background-color", "color"])
    vals = (result(reply).get("matches") or [{}])[0].get("values", {})
    r.check("Q3b :hover read is the end of a 2 s transition, not its start",
            vals.get("background-color") == "rgb(255, 207, 137)" and vals.get("color") == "rgb(40, 40, 40)"
            and result(reply)["state"].get("transitions") == "finished"
            and result(reply)["state"].get("transitionsFinished", 0) >= 1, reply)
    after = style(app, space, selector="#slow", properties=["background-color"])
    r.check("Q3b right after: back to the normal color at once (no reverse transition left)",
            background(after) == "rgb(249, 160, 29)", after)
    time.sleep(0.4)
    after = style(app, space, selector="#slow", properties=["background-color"])
    r.check("Q3b 0.4 s later: still the normal color", background(after) == "rgb(249, 160, 29)", after)
    reply = style(app, space, selector="#slow", state="active", properties=["background-color"])
    r.check("Q3b :active read is the end of the transition", background(reply) == "rgb(10, 20, 30)", reply)
    after = style(app, space, selector="#slow", properties=["background-color"])
    r.check("Q3b :active not left forced nor animating", background(after) == "rgb(249, 160, 29)", after)
    reply = style(app, space, selector="#slow-link", state="hover", properties=["color"])
    color = ((result(reply).get("matches") or [{}])[0].get("values", {})).get("color")
    r.check("Q3b link :hover with a transition: end color, not an intermediate rgba",
            color == "rgb(200, 30, 60)", reply)
    after = style(app, space, selector="#slow-link", properties=["color"])
    r.check("Q3b link back to its color", (result(after)["matches"][0]["values"]).get("color") == "rgb(75, 114, 137)",
            after)

    # Q4 fonts
    def font(selector):
        reply = app.canopy(space, action="font", selector=selector)
        return reply, result(reply).get("font", {})

    reply, semi = font("#semi")
    m = semi.get("matching", {})
    r.check("Q4 font: declared 600 with 400/700 faces selects 700 (mismatch + note)",
            ok(reply) and m.get("selected", {}).get("weight") == "700" and m.get("mismatch") is True
            and "600" in m.get("note", "") and "700" in m.get("note", "")
            and m.get("synthesized") == {"bold": False, "italic": False} and m.get("family") == "Fixture Sans", m)
    r.check("Q4 font: faces carry src and status; query secrets redacted",
            len(m.get("faces", [])) == 2 and "FONTSECRET42" not in json.dumps(semi)
            and any((f.get("src") or "").endswith("/bold.ttf") for f in m.get("faces", []))
            and all(f.get("status") for f in m.get("faces", [])), m.get("faces"))
    r.check("Q4 font: declared weight/style/stretch/variation settings and rendered note",
            semi.get("weight") == "600" and "variationSettings" in semi and semi.get("renderedNote"), semi)
    print("  rendered (semi):", json.dumps(semi.get("rendered")))
    reply, ital = font("#ital")
    m = ital.get("matching", {})
    r.check("Q4 font: italic without an italic face is synthesized",
            m.get("synthesized", {}).get("italic") is True and m.get("mismatch") is True
            and "italic" in m.get("note", ""), m)
    reply, heavy = font("#heavy")
    m = heavy.get("matching", {})
    r.check("Q4 font: 700 with only a 400 face is synthetic bold",
            m.get("synthesized", {}).get("bold") is True and m.get("selected", {}).get("weight") == "400", m)
    reply, var = font("#var")
    m = var.get("matching", {})
    r.check("Q4 font: a real variable font (wght 200-800) covers 600, no mismatch",
            m.get("variable") is True and m.get("mismatch") is False
            and m.get("selected", {}).get("weight") == "200 800", m)
    print("  rendered (variable 600):", json.dumps(var.get("rendered")))
    r.check("Q4 font: rendered platform name of the variable font is its default instance",
            any("Manrope" in (f.get("familyName") or "") for f in (var.get("rendered") or [])), var.get("rendered"))

    reply, sub = font("#subset-latin")
    m = sub.get("matching", {})
    faces = m.get("faces", [])
    r.check("Q4 unicode-range: Latin text at 600 selects the latin subset, loaded (not the cyrillic one)",
            m.get("selected", {}).get("index") == 1 and m["selected"].get("status") == "loaded"
            and m.get("selectedFaces") == [1] and m.get("mismatch") is False
            and len(faces) == 2 and faces[0].get("selected") is False
            and "U+400" in (faces[0].get("unicodeRange") or "").upper().replace("U+0400", "U+400")
            and (m["selected"].get("src") or "").endswith("subset=latin"), m)
    r.check("Q4 unicode-range: the text's code points are not in the result",
            "textCodePoints" not in sub, list(sub))
    reply, sub = font("#subset-cyr")
    m = sub.get("matching", {})
    r.check("Q4 unicode-range: Cyrillic text selects the cyrillic subset",
            m.get("selected", {}).get("index") == 0 and m.get("selectedFaces") == [0]
            and (m["selected"].get("src") or "").endswith("subset=cyrillic"), m)

    # Q5 align
    head = app.canopy(space, action="inspect", selector="#body")
    row = app.canopy(space, action="inspect", selector=".row")
    body_w = result(head)["element"]["rect"]["document"]["width"]
    row_w = result(row)["element"]["rect"]["document"]["width"]
    gutter = round(body_w - row_w, 2)
    reply = app.canopy(space, action="align", **{"from": {"selector": ".hl2"}, "to": {"selector": ".cl2"},
                                                 "axis": "x", "tolerance": 1, "limit": 3})
    a = result(reply).get("align", {})
    deltas = [p["delta"] for p in a.get("pairs", [])]
    print(f"  scrollbar gutter {gutter} px; deltas {deltas}")
    r.check("Q5 align: header label vs all 8 cells of its column (oneToMany, limit 3)",
            ok(reply) and a.get("pairing") == "oneToMany" and a.get("total") == 8 and len(deltas) == 3
            and a.get("truncated") is True, reply)
    r.check("Q5 align: delta reflects the scrollbar gutter (3/4 of it for the 2nd column)",
            gutter > 0 and all(abs(d + 0.75 * gutter) <= 1.0 for d in deltas)
            and a["summary"]["allWithinTolerance"] is False, (gutter, deltas))
    reply = app.canopy(space, action="align", **{"from": {"selector": ".cl1"}, "to": {"selector": ".cl2"},
                                                 "axis": "y", "mode": "start", "tolerance": 0.5})
    a = result(reply).get("align", {})
    r.check("Q5 align: by index on equal counts, rows aligned on y",
            a.get("pairing") == "byIndex" and a.get("summary", {}).get("allWithinTolerance") is True, reply)
    reply = app.canopy(space, action="align", **{"from": {"selector": ".field"}, "to": {"selector": ".cl2"},
                                                 "axis": "x"})
    r.check("Q5 align: 2 vs 8 is INVALID_ARGUMENT explaining the pairing",
            code(reply) == "INVALID_ARGUMENT" and "2" in reply["error"]["message"], reply)
    reply = app.canopy(space, action="align", **{"from": {"role": "button", "name": "create"},
                                                 "to": {"ref": ref}, "axis": "y"})
    r.check("Q5 align: role+name and ref sides", ok(reply)
            and result(reply)["align"]["summary"]["maxAbsDelta"] == 0, reply)

    # Q6 pointer locators
    reply = app.raw("find", {"space": space, "locator": {"role": "button", "name": "Create new universe"}})
    near = result(reply).get("near") or []
    r.check("Q6 find exact name with an icon ligature: 0 matches + near candidate",
            ok(reply) and result(reply)["total"] == 0 and near
            and near[0]["name"] == "add Create new universe" and result(reply).get("nearRule"), reply)
    reply = app.raw("hover", {"space": space, "locator": {"role": "button", "name": "Create new universe"}})
    r.check("Q6 hover exact name: ELEMENT_NOT_FOUND with near",
            code(reply) == "ELEMENT_NOT_FOUND" and (reply["error"].get("near") or [{}])[0].get("ref"), reply)
    reply = app.raw("hover", {"space": space, "locator": {"selector": "button.new-item"}})
    r.check("Q6 hover by selector: target is the button and the page sees mouseenter",
            ok(reply) and result(reply).get("target", {}).get("ref") == ref and title(app, space) == "enter:1", reply)
    after = style(app, space, selector="button.new-item", properties=["background-color"])
    r.check("Q6 real hover shows the :hover color", background(after) == "rgb(16, 62, 72)", after)
    reply = app.raw("hover", {"space": space, "locator": {"selector": "#drop"}})
    reply = app.raw("hover", {"space": space,
                              "locator": {"role": "button", "name": "Create new universe", "exact": False}})
    r.check("Q6 hover by role+name (exact:false)", ok(reply) and title(app, space) == "enter:2", reply)
    reply = app.raw("hover", {"space": space, "locator": {"role": "textbox"}})
    r.check("Q6 ambiguous locator: AMBIGUOUS_ELEMENT with candidates",
            code(reply) == "AMBIGUOUS_ELEMENT" and len(reply["error"].get("candidates", [])) == 2, reply)
    reply = app.raw("hover", {"space": space, "selector": "button.new-item"})
    r.check("Q6 top-level selector is still rejected (use locator)", not ok(reply), reply)
    reply = app.raw("click", {"space": space, "locator": {"text": "Create new universe"}})
    r.check("Q6 click by text locator", ok(reply) and title(app, space) == "clicked", reply)
    reply = app.raw("scrollTo", {"space": space, "locator": {"text": "Pie de página"}})
    r.check("Q6 scrollTo by locator", ok(reply), reply)
    reply = app.raw("scrollTo", {"space": space, "y": 0})
    reply = app.raw("drag", {"space": space, "from": {"locator": {"selector": "#badge"}},
                             "to": {"locator": {"selector": "#drop"}}})
    r.check("Q6 drag endpoints by locator", ok(reply) and title(app, space) == "drop-enter", reply)
    reply = app.raw("act", {"space": space, "action": {"kind": "click", "locator": {"selector": "#create"}}})
    r.check("Q6 act click by locator", ok(reply) and title(app, space) == "clicked", reply)
    app.raw("hover", {"space": space, "locator": {"selector": "#drop"}})
    reply = app.raw("plan", {"space": space, "steps": [
        {"op": "hover", "locator": {"role": "button", "name": "${n}", "exact": False}}],
        "variables": {"n": "new universe"}})
    r.check("Q6 plan hover step by locator with a variable", ok(reply)
            and result(reply).get("completedSteps", result(reply).get("completed")) in (1, None)
            and title(app, space).startswith("enter:"), reply)

    # Q7 expect error quality
    reply = app.raw("expect", {"space": space, "assert": {"kind": "url", "contains": "/page"}})
    message = (reply.get("error") or {}).get("message", "")
    r.check("Q7 expect url with a guessed field lists fields and match modes",
            not ok(reply) and "url takes url, match" in message and "regex" in message, reply)

    # Q8 MCP
    out = mcp_call(binary, app.sock, env, "inspect", {"action": "canopy", "space": space, "canopy": {
        "action": "style", "selector": "input.field", "properties": ["border-radius"]}})
    text = json.dumps(out)
    r.check("Q8 MCP inspect canopy style", out and not out.get("isError") and "4px" in text, text[:300])
    out = mcp_call(binary, app.sock, env, "inspect", {"action": "canopy", "space": space, "canopy": {
        "action": "align", "from": {"selector": ".hl1"}, "to": {"selector": ".cl1"}, "axis": "x"}})
    r.check("Q8 MCP inspect canopy align", out and not out.get("isError") and "oneToMany" in json.dumps(out),
            json.dumps(out)[:300])
    out = mcp_call(binary, app.sock, env, "act", {"action": "hover", "space": space,
                                                 "locator": {"selector": "button.new-item"}})
    r.check("Q8 MCP act hover by locator", out and not out.get("isError"), json.dumps(out)[:300])
    out = mcp_call(binary, app.sock, env, "act", {"action": "canopy", "space": space, "canopy": {
        "action": "style", "selector": "input"}})
    r.check("Q8 MCP act refuses a canopy read", out and out.get("isError"), json.dumps(out)[:300])


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    args = parser.parse_args()
    binary = str(pathlib.Path(args.binary).resolve())
    work = pathlib.Path(tempfile.mkdtemp(prefix="nautaz-e2e-041-"))
    env = dict(os.environ)
    env["NAUTAZ_ARTIFACTS"] = str(work / "artifacts")
    env.setdefault("LD_LIBRARY_PATH", str(pathlib.Path(binary).parent))
    server = serve()
    base = f"http://127.0.0.1:{server.server_address[1]}"
    r = Results()
    app = App(binary, work, env)
    try:
        if not r.check("Q0 headless daemon ready", app.wait_ready()):
            print((work / "nautaz.err").read_text()[-3000:])
            return 1
        run(app, base, r, work, binary, env)
    finally:
        app.stop()
        server.shutdown()
        shutil.rmtree(work, ignore_errors=True)
    print(f"\n{r.passed} PASS / {r.failed} FAIL")
    return 0 if r.failed == 0 else 1


if __name__ == "__main__":
    sys.exit(main())
