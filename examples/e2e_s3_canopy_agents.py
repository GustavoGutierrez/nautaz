#!/usr/bin/env python3
"""Spec 049 E2E: Canopy for agents (real CEF, headless, local fixtures, no network).

  A1  capabilities: diagnose/spacing/cascade/annotate/reference, runtime v2.
  A2  diagnose on a deliberately broken layout: clipped (who cuts it, which sides),
      overlapped (who covers it and why, including a z-index that cannot escape its
      stacking context), truncated (ellipsis), small target, flex item overflowing its
      parent, hidden; healthy elements report nothing.
  A3  spacing: the odd gap and the misaligned item of a list, a consistent flex row,
      container insets, drawing.
  A4  cascade: the winning declaration with selector, stylesheet URL (redacted) and line,
      the beaten ones, !important, the style attribute, inheritance, var() chains, media.
  A5  annotate: numbered callouts with a legend, by selector/role/text, replace, remove,
      lease, capture in the same call.
  A6  before/after: save the reads on the broken page, fix the CSS, compare → fixed.
  A7  locators (role/name/text) on inspect/measure/highlight, measure to the parent box,
      ambiguity with candidates and hints.
  A8  reference: a mockup that differs in two zones → two regions with their elements,
      diff PNG, 2× mockup, onion/difference overlays, path outside uploads refused.
  A9  strict CSP + Trusted Types page: every tool works, no console errors; overlays are
      not in snapshot/text; hideOverlays; refs stay valid.
  A10 MCP: reads through inspect, changes through act.
  A11 captures of every overlay: light, dark, dense and narrow viewport (--shots DIR).

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s3_canopy_agents.py $PWD/target/debug/nautaz --shots DIR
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
from e2e_s3_canopy import App, Results, code, mcp_call, ok, open_page, png_rgba, result  # noqa: E402

SITE_CSS = """/* external stylesheet of the fixture */
:root { --brand: #1f6f7a; --accent: var(--brand); }
body { margin: 0; font: 15px/1.4 Arial, sans-serif; color: #172a30; background: #f6f8f9; }
.btn { color: red;
  padding: 6px 14px; border: 0; border-radius: 6px; background: #e7eef0; }
#buy { color: var(--accent); }
.btn.primary { color: #ffffff !important; background: var(--brand); }
@media (min-width: 600px) {
  .btn { letter-spacing: 0.5px; }
}
"""

BROKEN = """
h1 { position: absolute; left: 24px; top: 12px; margin: 0; font-size: 20px; }
.card { position: absolute; left: 24px; top: 60px; width: 240px; height: 110px; overflow: hidden;
  background: #fff; border: 1px solid #c9d4d8; border-radius: 8px; padding: 12px; box-sizing: border-box; }
.card .title { margin: 0; width: 340px; white-space: nowrap; font-size: 18px; }
.card .meta { margin: 70px 0 0; height: 40px; }
.name { position: absolute; left: 300px; top: 60px; width: 130px; white-space: nowrap; overflow: hidden;
  text-overflow: ellipsis; background: #fff; padding: 4px 6px; }
.cta-zone { position: absolute; left: 300px; top: 110px; width: 260px; height: 60px; }
#buy { position: absolute; left: 0; top: 10px; }
.toast { position: absolute; left: -10px; top: 0; width: 200px; height: 56px; z-index: 5;
  background: rgba(23, 42, 48, 0.92); color: #fff; padding: 8px; box-sizing: border-box; border-radius: 6px; }
.wrap { position: absolute; left: 600px; top: 60px; width: 220px; height: 40px; z-index: 1; }
.menu { position: absolute; left: 0; top: 30px; width: 200px; height: 70px; z-index: 999; background: #fff;
  border: 1px solid #c9d4d8; }
.bar { position: absolute; left: 600px; top: 100px; width: 260px; height: 50px; z-index: 2;
  background: #dfe9ec; }
.list { position: absolute; left: 24px; top: 200px; width: 240px; margin: 0; padding: 0; list-style: none; }
.list li { height: 28px; margin-bottom: 16px; background: #fff; border: 1px solid #c9d4d8; box-sizing: border-box; }
.list li:nth-child(3) { margin-bottom: 24px; }
.list li:nth-child(4) { margin-left: 6px; }
.tabs { position: absolute; left: 300px; top: 200px; display: flex; gap: 12px; padding: 8px 10px; background: #fff; }
.tabs a { display: block; padding: 4px 10px; background: #e7eef0; color: #172a30; text-decoration: none; }
.tiny { position: absolute; left: 300px; top: 260px; width: 16px; height: 16px; padding: 0; border: 0; background: #b23c35; }
.row { position: absolute; left: 300px; top: 300px; display: flex; width: 200px; background: #fff; }
.row .long { white-space: nowrap; padding: 4px; background: #ffe2a8; }
.ghost { position: absolute; left: 600px; top: 200px; display: none; }
.fine { position: absolute; left: 600px; top: 260px; width: 180px; padding: 8px; background: #fff; }
"""

FIXED = BROKEN + """
.card { overflow: visible; height: auto; width: 250px; }
.card .title { width: auto; white-space: normal; }
.card .meta { margin-top: 8px; height: auto; }
.name { width: auto; overflow: visible; }
.toast { top: 70px; }
.menu { top: 100px; }
.list li:nth-child(3) { margin-bottom: 16px; }
.list li:nth-child(4) { margin-left: 0; }
.tiny { width: 28px; height: 28px; }
.row .long { white-space: normal; min-width: 0; overflow-wrap: anywhere; }
"""

DARK = """
body { background: #0f1b1f !important; color: #e8f0f2 !important; }
.card, .name, .menu, .list li, .tabs, .row, .fine { background: #18292f !important; border-color: #2c444c !important; color: #e8f0f2; }
.tabs a { background: #24393f !important; color: #e8f0f2 !important; }
.bar { background: #24393f !important; }
"""

BODY = """
<h1>Pedidos</h1>
<section class="card" id="card"><h2 class="title">Resumen del pedido número 48213</h2><p class="meta">Entrega estimada: jueves</p></section>
<p class="name" id="name">Nombre de cliente demasiado largo para caber</p>
<div class="cta-zone"><button class="btn primary" id="buy" style="padding: 8px 18px">Comprar ahora</button><div class="toast" id="toast">Guardado</div></div>
<div class="wrap" id="wrap"><div class="menu" id="menu">Menú</div></div><div class="bar" id="bar">Barra</div>
<ul class="list" id="list"><li>Uno</li><li>Dos</li><li>Tres</li><li>Cuatro</li><li>Cinco</li></ul>
<nav class="tabs" id="tabs"><a href="#a">Inicio</a><a href="#b">Pedidos</a><a href="#c">Clientes</a><a href="#d">Ajustes</a></nav>
<button class="tiny" id="tiny" aria-label="Cerrar"></button>
<div class="row" id="row"><span class="long" id="long">Etiqueta_sin_espacios_que_no_puede_encoger</span></div>
<p class="ghost" id="ghost">Oculto</p>
<p class="fine" id="fine">Bloque correcto</p>
<button class="btn" id="other">Cancelar</button>
"""

DENSE = "<style>body{margin:0;font:12px Arial}.g{display:grid;grid-template-columns:repeat(12,1fr);gap:4px;padding:8px}" \
        ".g div{height:34px;background:#e7eef0;border:1px solid #c9d4d8;padding:2px;overflow:hidden;white-space:nowrap;" \
        "text-overflow:ellipsis}</style><div class=g id=g>" + \
        "".join(f"<div class=c id=c{i}>Celda {i}{' con un texto demasiado largo' if i % 5 == 0 else ''}</div>"
                for i in range(1, 97)) + "</div>"


def page(extra_css="", csp=False, body=BODY):
    head = '<meta charset="utf-8"><title>fixture</title><link rel="stylesheet" href="/site.css?token=CSSSECRET42">'
    return (f"<!doctype html><html lang=es><head>{head}\n<style>\n{BROKEN if extra_css is None else extra_css}</style></head>"
            f"<body>{body}</body></html>")


# A responsive page: the elements touch the right and bottom edges, so the chips have to be
# kept inside the page.
NARROW = """<!doctype html><html lang=es><head><meta charset=utf-8><meta name=viewport content="width=device-width">
<title>narrow</title><style>
body { margin: 0; font: 15px/1.4 Arial, sans-serif; background: #f6f8f9; color: #172a30; }
header { display: flex; justify-content: space-between; align-items: center; padding: 6px 0 6px 12px; background: #fff; }
header button { width: 20px; height: 20px; padding: 0; border: 0; background: #b23c35; }
main { padding: 12px; }
.card { background: #fff; border: 1px solid #c9d4d8; border-radius: 8px; padding: 12px; margin-bottom: 12px; }
.card p { margin: 0; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
.actions { display: flex; gap: 8px; justify-content: flex-end; }
.actions a { padding: 8px 12px; background: #1f6f7a; color: #fff; text-decoration: none; border-radius: 6px; }
.actions a:last-child { margin-left: 7px; }
footer { position: fixed; left: 0; right: 0; bottom: 0; padding: 10px 12px; background: #172a30; color: #fff; text-align: right; }
</style></head><body>
<header><strong id=brand>Pedidos</strong><button id=close aria-label="Cerrar"></button></header>
<main><section class=card id=c1><p id=long>Pedido 48213 · Cliente con un nombre demasiado largo para esta pantalla</p></section>
<section class=card id=c2><p>Entrega estimada: jueves</p></section>
<nav class=actions id=actions><a href="#1">Ver</a><a href="#2">Editar</a><a href="#3">Anular pedido</a></nav></main>
<footer id=foot>Total: 148,20 €</footer></body></html>"""

PAGES = {
    "/narrow": NARROW,
    "/broken": page(BROKEN),
    "/fixed": page(FIXED),
    "/dark": page(BROKEN + DARK),
    "/csp": page(BROKEN),
    "/drift": page(FIXED + "#fine { background: #ffd9d6; }\n.tabs a:nth-child(2) { padding-left: 22px; }\n"),
    "/dense": "<!doctype html><html lang=es><meta charset=utf-8><title>dense</title>" + DENSE,
}
CSP = ("default-src 'none'; style-src 'self' 'unsafe-inline'; script-src 'none'; img-src 'none'; "
       "require-trusted-types-for 'script'; trusted-types 'none'")


def serve():
    class Handler(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            path = self.path.split("?")[0]
            if path == "/site.css":
                body, kind = SITE_CSS.encode(), "text/css; charset=utf-8"
            elif path in PAGES:
                body, kind = PAGES[path].encode(), "text/html; charset=utf-8"
            else:
                self.send_response(404)
                self.end_headers()
                return
            self.send_response(200)
            self.send_header("Content-Type", kind)
            self.send_header("Content-Length", str(len(body)))
            if path == "/csp":
                self.send_header("Content-Security-Policy", CSP)
            self.end_headers()
            self.wfile.write(body)

        def log_message(self, *_):
            pass

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server


def write_png(path, width, height, rgba):
    def chunk(kind, data):
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body) & 0xFFFFFFFF)
    raw = b"".join(b"\x00" + bytes(rgba[y * width * 4:(y + 1) * width * 4]) for y in range(height))
    pathlib.Path(path).write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0))
                                   + chunk(b"IDAT", zlib.compress(raw, 6)) + chunk(b"IEND", b""))


def upscale(image, factor):
    width, height, rows = image
    out = bytearray()
    for source in rows:
        row = bytearray()
        for x in range(width):
            row += source[x * 4:x * 4 + 4] * factor
        out += bytes(row) * factor
    return width * factor, height * factor, out


def issues(element):
    return {issue["code"]: issue for issue in element.get("issues", [])}


def diagnose(app, space, **params):
    reply = app.canopy(space, action="diagnose", **params)
    elements = result(reply).get("diagnose", {}).get("elements", [])
    return reply, (elements[0] if elements else {})


class Shots:
    def __init__(self, directory):
        self.directory = pathlib.Path(directory) if directory else None
        self.saved = []

    def keep(self, reply, name):
        path = (result(reply).get("screenshot") or {}).get("path")
        if self.directory and path:
            target = self.directory / f"{name}.png"
            shutil.copyfile(path, target)
            self.saved.append(str(target))
        return path


def run(app, base, r, work, binary, env, shots):
    caps = app.call("capabilities").get("canopy", {})
    r.check("A1 capabilities: new actions, runtime 2, issues and limits",
            all(a in caps.get("actions", []) for a in ("diagnose", "spacing", "cascade", "annotate", "reference"))
            and caps.get("runtimeVersion") == 2 and "overlapped" in caps.get("diagnose", {}).get("issues", [])
            and caps.get("reference", {}).get("scales") == [1, 2, 3], json.dumps(caps)[:500])

    space = open_page(app, f"{base}/broken")
    lease = app.call("space.claim", {"space": space, "owner": "e2e"})["lease"]

    # ---- A2 diagnose ----
    reply, el = diagnose(app, space, selector=".card .title", save="title")
    found = issues(el)
    clipped = found.get("clipped", {})
    r.check("A2 clipped: the ancestor, its overflow and the cut side in px",
            ok(reply) and clipped.get("by") == "#card" and clipped.get("overflow") == "hidden"
            and clipped.get("cut", {}).get("right", 0) > 100 and "top" not in clipped.get("cut", {})
            and "#card" in clipped.get("hint", ""), reply)
    r.check("A2 the record is compact: rect, box, layout parent, stacking",
            el.get("rect", {}).get("width") == 340 and el.get("layout", {}).get("parent", {}).get("selector") == "#card"
            and "box" in el and len(json.dumps(el)) < 1500, len(json.dumps(el)))
    reply, el = diagnose(app, space, selector=".card .meta")
    r.check("A2 clipped at the bottom", issues(el).get("clipped", {}).get("cut", {}).get("bottom", 0) > 5, el)
    reply, el = diagnose(app, space, role="button", name="Comprar ahora", save="buy")
    over = issues(el).get("overlapped", {})
    r.check("A2 overlapped: who covers it, how much and why (z-index)",
            ok(reply) and over.get("by") == "#toast" and over.get("coverage", 0) >= 0.6
            and "z-index 5" in over.get("why", "") and over.get("byRef"), reply)
    reply, el = diagnose(app, space, selector="#menu", save="menu")
    over = issues(el).get("overlapped", {})
    r.check("A2 overlapped: z-index 999 cannot escape its stacking context",
            over.get("by") == "#bar" and "#wrap" in over.get("why", "") and "999" in over.get("why", "")
            and "cannot escape" in over.get("why", ""), el)
    reply, el = diagnose(app, space, text="Nombre de cliente", save="name")
    trunc = issues(el).get("truncated", {})
    r.check("A2 truncated: ellipsis and the hidden px", trunc.get("how") == "ellipsis"
            and trunc.get("hiddenPx", {}).get("x", 0) > 50, el)
    reply, el = diagnose(app, space, selector="#tiny", save="tiny")
    small = issues(el).get("smallTarget", {})
    r.check("A2 small target: 16×16 against the 24 px minimum", small.get("size") == [16, 16]
            and small.get("min") == 24, el)
    reply, el = diagnose(app, space, selector="#long", save="long")
    beyond = issues(el).get("overflowsParent", {})
    r.check("A2 flex item wider than its parent: min-width hint", beyond.get("by") == "#row"
            and beyond.get("beyond", {}).get("right", 0) > 20 and "min-width" in beyond.get("hint", "")
            and el.get("layout", {}).get("parent", {}).get("display") == "flex", el)
    reply, el = diagnose(app, space, selector="#ghost")
    r.check("A2 hidden: the reason, nothing else", list(issues(el)) == ["hidden"]
            and issues(el)["hidden"].get("reason") == "display:none", el)
    reply, el = diagnose(app, space, selector="#fine")
    r.check("A2 a healthy element has no issues", ok(reply) and el.get("issues") == []
            and result(reply)["diagnose"]["summary"]["withIssues"] == 0, reply)
    reply = app.canopy(space, action="diagnose", selector=".list li")
    summary = result(reply).get("diagnose", {})
    r.check("A2 several matches: one record each, summary and total", ok(reply)
            and len(summary.get("elements", [])) == 5 and summary.get("total") == 5
            and summary.get("truncated") is False, summary.get("summary"))
    reply = app.canopy(space, action="diagnose", selector="#does-not-exist")
    r.check("A2 no match: NO_MATCH with a hint", code(reply) == "NO_MATCH"
            and "find" in reply["error"].get("hint", ""), reply)
    reply = app.canopy(space, action="diagnose", selector="#buy", highlight=True)
    r.check("A2 highlight needs the lease", code(reply) == "LEASE_REQUIRED", reply)
    reply = app.canopy(space, action="diagnose", selector=".card .title, #buy, #menu, #name, #tiny", highlight=True,
                       screenshot=True, lease=lease)
    path = shots.keep(reply, "01-diagnose-light")
    r.check("A2 highlight + screenshot in one call", ok(reply) and path and os.path.getsize(path) > 5000
            and result(reply)["diagnose"].get("highlighted") == 5 and "marks" in result(reply).get("active", []), reply)
    app.canopy(space, action="reset", lease=lease)

    # ---- A3 spacing ----
    reply = app.canopy(space, action="spacing", selector="#list", save="list")
    sp = result(reply).get("spacing", {})
    gap_issue = next((i for i in sp.get("issues", []) if i["code"] == "gap"), {})
    mis = next((i for i in sp.get("issues", []) if i["code"] == "misaligned"), {})
    r.check("A3 a container measures its children: axis y, mode 16, the odd 24",
            ok(reply) and sp.get("axis") == "y" and sp.get("count") == 5 and sp.get("set") == "children"
            and sp.get("gap", {}).get("mode") == 16 and gap_issue.get("between") == [3, 4]
            and gap_issue.get("px") == 24 and gap_issue.get("delta") == 8, sp)
    r.check("A3 the misaligned item and its offset", mis.get("index") == 4 and mis.get("edge") == "left"
            and mis.get("delta") == 6 and sp.get("alignment", {}).get("consistent") is False, sp.get("alignment"))
    r.check("A3 insets against the container and no drawing data in the answer",
            sp.get("insets", {}).get("left") == 0 and "segments" not in sp
            and sp.get("container", {}).get("selector") == "#list", sp.get("insets"))
    reply = app.canopy(space, action="spacing", selector=".tabs a")
    sp = result(reply).get("spacing", {})
    r.check("A3 a consistent flex row: axis x, gap 12 = CSS gap, insets = padding",
            sp.get("axis") == "x" and sp.get("gap", {}).get("consistent") is True and sp["gap"]["mode"] == 12
            and sp.get("issues") == [] and sp.get("container", {}).get("gap") == [12, 12]
            and sp.get("insets", {}).get("left") == 0 and sp.get("set") == "matches", sp)
    reply = app.canopy(space, action="spacing", selector="#list", draw=True, screenshot=True, lease=lease)
    path = shots.keep(reply, "02-spacing-light")
    r.check("A3 draw: the gaps on the page, captured in the same call", ok(reply) and path
            and result(reply)["spacing"].get("drawn") is True, reply)
    app.canopy(space, action="spacing", selector=".tabs a", draw=True, lease=lease)
    reply = app.canopy(space, action="measure", **{"from": {"selector": "#buy"}, "to": {"box": "parent"}}, draw=True,
                       screenshot=True, lease=lease)
    shots.keep(reply, "03-spacing-measure-light")
    app.canopy(space, action="reset", lease=lease)
    reply = app.canopy(space, action="spacing", selector="#fine")
    r.check("A3 fewer than two items: an answer with a note, not an error", ok(reply)
            and "note" in result(reply).get("spacing", {}), reply)

    # ---- A4 cascade ----
    reply = app.canopy(space, action="cascade", selector="#buy",
                       properties=["color", "padding", "font-family", "letter-spacing", "z-index", "--brand"])
    cascade = result(reply).get("cascade", {})
    props = {p["property"]: p for p in cascade.get("properties", [])}
    color = props.get("color", {})
    r.check("A4 the winner: !important beats the id, with selector, file and line",
            ok(reply) and color.get("value") == "#ffffff" and color.get("important") is True
            and color.get("selector") == ".btn.primary" and color.get("computed") == "rgb(255, 255, 255)"
            and color.get("source", {}).get("line") == 7, reply)
    r.check("A4 the stylesheet URL is redacted", "CSSSECRET42" not in json.dumps(reply)
            and "/site.css" in color.get("source", {}).get("url", ""), color.get("source"))
    beaten = color.get("overridden", [])
    r.check("A4 the beaten declarations, strongest first, with the var() chain resolved",
            [b["selector"] for b in beaten] == ["#buy", ".btn"] and beaten[0]["value"] == "var(--accent)"
            and beaten[1]["value"] == "red", beaten)
    padding = props.get("padding", {})
    r.check("A4 the style attribute wins a shorthand in one entry", padding.get("origin") == "inline"
            and padding.get("value") == "8px 18px" and padding.get("selector") == "style attribute"
            and padding.get("overridden", [{}])[0].get("selector") == ".btn", padding)
    font = props.get("font-family", {})
    r.check("A4 inherited: from which ancestor and rule", font.get("origin") == "inherited"
            and font.get("from") == "body" and font.get("selector") == "body", font)
    r.check("A4 a rule inside @media reports the condition",
            props.get("letter-spacing", {}).get("media") == "(min-width: 600px)"
            and props["letter-spacing"].get("source", {}).get("line") == 9, props.get("letter-spacing"))
    r.check("A4 nothing declares it: default", props.get("z-index", {}).get("origin") == "default"
            and "selector" not in props.get("z-index", {}), props.get("z-index"))
    brand = props.get("--brand", {})
    r.check("A4 a custom property: where the token is defined", brand.get("value") == "#1f6f7a"
            and brand.get("selector") == ":root" and brand.get("origin") == "inherited", brand)
    reply = app.canopy(space, action="cascade", selector="#other", properties=["color"])
    other = (result(reply).get("cascade", {}).get("properties") or [{}])[0]
    r.check("A4 a plain winner without overrides noise", other.get("value") == "red"
            and other.get("selector") == ".btn" and other.get("source", {}).get("line") == 4, other)
    reply = app.canopy(space, action="cascade", selector="#name", properties=["overflow", "width"])
    props = {p["property"]: p for p in result(reply).get("cascade", {}).get("properties", [])}
    r.check("A4 a rule of an inline <style>: sheet and line in the HTML",
            props.get("width", {}).get("source", {}).get("sheet") == "<style>"
            and props["width"]["source"].get("line", 0) > 5 and props["width"].get("selector") == ".name", props)
    reply = app.canopy(space, action="cascade", selector="#buy", properties=["content"])
    r.check("A4 properties outside the list are refused", code(reply) == "INVALID_ARGUMENT", reply)
    reply = app.canopy(space, action="cascade", text="Comprar ahora", properties=["background-color"])
    bg = (result(reply).get("cascade", {}).get("properties") or [{}])[0]
    r.check("A4 by text, with the token behind the value", ok(reply) and bg.get("value") == "var(--brand)"
            and bg.get("via") == "background" and bg.get("selector") == ".btn.primary"
            and bg.get("variables", [{}])[0].get("value") == "#1f6f7a", reply)

    # ---- A5 annotate ----
    reply = app.canopy(space, action="annotate", selector="#buy", label="x")
    r.check("A5 annotate needs the lease", code(reply) == "LEASE_REQUIRED", reply)
    reply = app.canopy(space, action="annotate", lease=lease, screenshot=True, items=[
        {"selector": ".card .title", "label": "Cortado por #card", "note": "overflow:hidden en #card; el título mide 340 px"},
        {"role": "button", "name": "Comprar ahora", "label": "Tapado por el aviso"},
        {"text": "Nombre de cliente", "label": "Truncado con …"},
        {"selector": "#list li:nth-child(4)", "label": "+6 px a la izquierda"},
        {"selector": "#tiny", "label": "16×16"},
    ])
    legend = result(reply).get("annotations", [])
    path = shots.keep(reply, "04-annotate-light")
    r.check("A5 five numbered callouts with their legend and the capture",
            ok(reply) and [a["n"] for a in legend] == [1, 2, 3, 4, 5] and legend[0].get("note", "").startswith("overflow")
            and legend[1].get("ref") and legend[0].get("selector") == ".card .title" and path, reply)
    reply = app.canopy(space, action="annotate", verb="list")
    r.check("A5 list is a read (no lease)", ok(reply) and result(reply).get("count") == 5, reply)
    reply = app.canopy(space, action="annotate", role="button", lease=lease)
    r.check("A5 an ambiguous role: candidates and a hint, nothing added",
            code(reply) == "AMBIGUOUS_ELEMENT" and "hint" in reply["error"] and len(reply["error"].get("candidates", [])) == 3
            and result(app.canopy(space, action="annotate", verb="list")).get("count") == 5, reply)
    first = legend[0]["id"] if legend else "d1"
    reply = app.canopy(space, action="annotate", verb="remove", id=first, lease=lease)
    r.check("A5 remove one", ok(reply) and result(reply).get("count") == 4, reply)
    reply = app.canopy(space, action="annotate", selector="#fine", label="Correcto", replace=True, lease=lease)
    r.check("A5 replace starts the numbering over", ok(reply) and [a["n"] for a in result(reply)["annotations"]] == [1], reply)
    status = app.canopy(space, action="status")
    r.check("A5 annotations are the drawings layer in status",
            result(status).get("layers", {}).get("drawings", {}).get("annotations") == 1, status)
    snap = app.call("snapshot", {"space": space})
    text = app.call("text", {"space": space})
    r.check("A5 overlays are not in snapshot or text", "Correcto" not in json.dumps(snap)
            and "Correcto" not in json.dumps(text) and "nautaz-canopy" not in json.dumps(snap), "")
    app.canopy(space, action="annotate", verb="clear", lease=lease)

    # ---- A7 locators and ergonomics ----
    reply = app.canopy(space, action="inspect", role="button", name="Cancelar")
    r.check("A7 inspect by role + name", ok(reply) and result(reply)["element"].get("selector") == "#other", reply)
    reply = app.canopy(space, action="measure", **{"from": {"text": "Comprar ahora"}, "to": {"box": "parent"}})
    measure = result(reply).get("measure", {})
    r.check("A7 measure to the parent box: insets", ok(reply) and measure.get("toBox") == "parent"
            and measure.get("insets", {}).get("left") == 0 and measure["insets"].get("top") == 10
            and measure.get("toElement", {}).get("selector") == "div.cta-zone", json.dumps(measure)[:900])
    reply = app.canopy(space, action="measure", **{"from": {"selector": "#tabs"}, "to": {"box": "viewport"}})
    r.check("A7 measure to the viewport", ok(reply) and result(reply)["measure"].get("insets", {}).get("left") == 300, reply)
    reply = app.canopy(space, action="highlight", role="button", name="Cerrar", label="aquí", lease=lease)
    r.check("A7 highlight by role + name", ok(reply) and result(reply).get("shape", {}).get("ref"), reply)
    reply = app.canopy(space, action="inspect", text="no existe este texto")
    r.check("A7 not found: ELEMENT_NOT_FOUND with a hint", code(reply) == "ELEMENT_NOT_FOUND"
            and "hint" in reply["error"], reply)
    reply = app.canopy(space, action="inspect", selector="a[")
    r.check("A7 invalid selector: its own hint", code(reply) == "INVALID_SELECTOR"
            and "hint" in reply["error"], reply)
    app.canopy(space, action="reset", lease=lease)

    # ---- A6 before / after ----
    app.canopy(space, action="diagnose", selector=".card .meta", save="meta")
    app.call("navigate", {"space": space, "url": f"{base}/fixed", "lease": lease})
    app.call("wait", {"space": space, "condition": {"kind": "load"}, "timeoutMs": 20000})
    time.sleep(0.4)
    verdicts = {}
    for name, params in {"title": {"selector": ".card .title"}, "buy": {"role": "button", "name": "Comprar ahora"},
                         "menu": {"selector": "#menu"}, "name": {"text": "Nombre de cliente"},
                         "tiny": {"selector": "#tiny"}, "long": {"selector": "#long"}, "meta": {"selector": ".card .meta"}}.items():
        reply = app.canopy(space, action="diagnose", against=name, **params)
        changes = result(reply).get("diagnose", {}).get("changes", {})
        verdicts[name] = changes.get("verdict")
        if name == "title":
            r.check("A6 after the fix: the clipped title is fixed and its box changed",
                    changes.get("fixed") == [{"key": "h2.title", "code": "clipped"}] or
                    (changes.get("verdict") == "fixed" and changes.get("moved")), reply)
    r.check("A6 every saved defect is fixed", all(v == "fixed" for v in verdicts.values()), verdicts)
    reply = app.canopy(space, action="spacing", selector="#list", against="list")
    changes = result(reply).get("spacing", {}).get("changes", {})
    r.check("A6 spacing: the odd gap and the misaligned item are fixed", changes.get("verdict") == "fixed"
            and {c["code"] for c in changes.get("fixed", [])} == {"gap", "misaligned"}
            and result(reply)["spacing"]["gap"]["consistent"] is True, reply)
    reply = app.canopy(space, action="diagnose", selector="#fine", against="nope")
    r.check("A6 an unknown saved name lists the saved ones", code(reply) == "CANOPY_NOT_FOUND"
            and "title" in reply["error"]["message"], reply)
    reply = app.canopy(space, action="diagnose", selector=".card .title, #buy, #menu, #name, #tiny, #long", limit=10)
    r.check("A6 the fixed page diagnoses clean", ok(reply)
            and result(reply)["diagnose"]["summary"]["withIssues"] == 0, result(reply).get("diagnose", {}).get("summary"))

    # ---- A8 reference ----
    uploads = pathlib.Path(env["NAUTAZ_UPLOADS"])
    (uploads / "mock").mkdir(parents=True, exist_ok=True)
    mock = app.call("screenshot", {"space": space})["path"]
    shutil.copyfile(mock, uploads / "mock" / "home.png")
    image = png_rgba(mock)
    write_png(uploads / "mock" / "home@2x.png", *upscale(image, 2))
    write_png(uploads / "mock" / "small.png", 400, 300, bytes([255, 255, 255, 255]) * (400 * 300))
    (uploads / "mock" / "broken.png").write_bytes(b"not a png")
    reply = app.canopy(space, action="reference", file="mock/home.png")
    ref = result(reply).get("reference", {})
    r.check("A8 the page matches its own mockup", ok(reply) and ref.get("match") is True
            and ref.get("regions") == [] and "diffPath" not in ref, reply)
    app.call("navigate", {"space": space, "url": f"{base}/drift", "lease": lease})
    app.call("wait", {"space": space, "condition": {"kind": "load"}, "timeoutMs": 20000})
    time.sleep(0.4)
    reply = app.canopy(space, action="reference", file="mock/home.png")
    ref = result(reply).get("reference", {})
    selectors = sorted((region.get("element") or {}).get("selector", "") for region in ref.get("regions", []))
    tabs = [region for region in ref.get("regions", []) if (region.get("element") or {}).get("tag") == "a"]
    r.check("A8 two drifted zones: the regions with their element and a diff PNG",
            ok(reply) and ref.get("match") is False and 2 <= ref.get("regionsTotal", 0) <= 4
            and "#fine" in selectors and tabs and len(tabs) == len(ref["regions"]) - 1
            and all(200 <= region["rect"]["y"] <= 240 for region in tabs)
            and os.path.exists(ref.get("diffPath", "")), json.dumps(ref)[:1800])
    r.check("A8 a pure comparison draws nothing", result(reply).get("active") == [], result(reply).get("active"))
    reply = app.canopy(space, action="reference", file="mock/home@2x.png")
    ref2 = result(reply).get("reference", {})
    r.check("A8 a 2× mockup is reduced and gives the same regions", ok(reply)
            and ref2.get("compared", {}).get("referenceScale") == 2 and ref2.get("regionsTotal") == ref.get("regionsTotal")
            and ref2.get("differentPixels") == ref.get("differentPixels")
            and "sizeMismatch" not in ref2, reply)
    reply = app.canopy(space, action="reference", file="mock/small.png")
    r.check("A8 another size: common area compared and the mismatch explained", ok(reply)
            and result(reply)["reference"].get("sizeMismatch", {}).get("reference") == [400, 300], reply)
    reply = app.canopy(space, action="reference", file="mock/home.png", overlay="onion")
    r.check("A8 an overlay needs the lease", code(reply) == "LEASE_REQUIRED", reply)
    reply = app.canopy(space, action="reference", file="mock/home.png", overlay="difference", draw=True,
                       screenshot=True, lease=lease)
    path = shots.keep(reply, "05-reference-difference")
    r.check("A8 difference overlay + numbered regions, captured", ok(reply) and path
            and "reference" in result(reply).get("active", []) and result(reply)["reference"].get("drawn") == ref.get("regionsTotal"), reply)
    reply = app.canopy(space, action="reference", file="mock/home.png", overlay="onion", opacity=0.5,
                       screenshot=True, lease=lease)
    shots.keep(reply, "06-reference-onion")
    r.check("A8 onion overlay", ok(reply) and result(reply)["reference"].get("overlay", {}).get("mode") == "onion", reply)
    clean = app.call("screenshot", {"space": space, "hideOverlays": True})
    with_overlay = app.call("screenshot", {"space": space})
    r.check("A8 hideOverlays removes the reference from the capture",
            png_rgba(clean["path"])[2] != png_rgba(with_overlay["path"])[2] and clean.get("overlaysHidden") is True, "")
    reply = app.canopy(space, action="reference", verb="clear", lease=lease)
    r.check("A8 clear removes the overlay", ok(reply) and "reference" not in result(reply).get("active", []), reply)
    for bad, expected in (("../outside.png", "PATH_NOT_ALLOWED"), ("mock/missing.png", "UPLOAD_NOT_FOUND"),
                          ("mock/broken.png", "REFERENCE_INVALID")):
        reply = app.canopy(space, action="reference", file=bad)
        r.check(f"A8 {bad}: {expected}", code(reply) == expected, reply)
    app.canopy(space, action="reset", lease=lease)

    # ---- A9 strict CSP + Trusted Types ----
    csp = open_page(app, f"{base}/csp")
    before = app.call("snapshot", {"space": csp})
    reply, el = diagnose(app, csp, selector=".card .title", highlight=True)
    r.check("A9 CSP: diagnose + highlight", ok(reply) and "clipped" in issues(el), reply)
    reply = app.canopy(csp, action="spacing", selector="#list", draw=True)
    r.check("A9 CSP: spacing + draw", ok(reply) and len(result(reply)["spacing"]["issues"]) == 2, reply)
    reply = app.canopy(csp, action="cascade", selector="#buy", properties=["color"])
    r.check("A9 CSP: cascade", ok(reply) and result(reply)["cascade"]["properties"][0].get("selector") == ".btn.primary", reply)
    reply = app.canopy(csp, action="annotate", items=[{"selector": "#buy", "label": "CSP"}, {"selector": "#tiny", "label": "pequeño"}])
    r.check("A9 CSP: annotate", ok(reply) and result(reply).get("count") == 2, reply)
    shutil.copyfile(app.call("screenshot", {"space": csp, "hideOverlays": True})["path"], uploads / "mock" / "csp.png")
    reply = app.canopy(csp, action="reference", file="mock/csp.png", overlay="onion", screenshot=True)
    shots.keep(reply, "07-csp-all-overlays")
    r.check("A9 CSP: reference overlay decoded without img-src", ok(reply)
            and result(reply)["reference"].get("match") is True and "reference" in result(reply).get("active", []), reply)
    errors = app.call("console", {"space": csp, "level": "error"})
    r.check("A9 CSP: no console errors (no CSP or Trusted Types violation)", errors.get("records") == [] and errors.get("total") == 0, errors)
    after = app.call("snapshot", {"space": csp})
    r.check("A9 overlays change neither the snapshot nor the refs",
            [n.get("ref") for n in before.get("nodes", [])] == [n.get("ref") for n in after.get("nodes", [])]
            and len(before.get("nodes", [])) > 5, "")
    ref = next((n["ref"] for n in after.get("nodes", []) if n.get("name") == "Comprar ahora"), None)
    reply = app.canopy(csp, action="diagnose", ref=ref, revision=after.get("revision"))
    r.check("A9 a strict ref (revision) still resolves with overlays drawn", ok(reply), reply)

    # ---- A10 MCP ----
    reply = mcp_call(binary, app.sock, env, "inspect", {"space": space, "action": "canopy",
                                                        "canopy": {"action": "diagnose", "selector": "#fine"}})
    r.check("A10 MCP inspect: canopy diagnose", reply and not reply.get("isError")
            and "diagnose" in json.dumps(reply), reply)
    reply = mcp_call(binary, app.sock, env, "inspect", {"space": space, "action": "canopy",
                                                        "canopy": {"action": "cascade", "selector": "#buy", "properties": ["color"]}})
    r.check("A10 MCP inspect: canopy cascade", reply and not reply.get("isError") and ".btn.primary" in json.dumps(reply), reply)
    reply = mcp_call(binary, app.sock, env, "inspect", {"space": space, "action": "canopy",
                                                        "canopy": {"action": "annotate", "selector": "#buy"}})
    r.check("A10 MCP inspect refuses a change", reply and reply.get("isError"), reply)
    reply = mcp_call(binary, app.sock, env, "act", {"space": space, "lease": lease, "action": "canopy",
                                                    "canopy": {"action": "annotate", "selector": "#buy", "label": "MCP"}})
    r.check("A10 MCP act: canopy annotate", reply and not reply.get("isError") and "annotations" in json.dumps(reply), reply)
    reply = mcp_call(binary, app.sock, env, "act", {"space": space, "lease": lease, "action": "canopy",
                                                    "canopy": {"action": "spacing", "selector": "#list", "draw": True}})
    r.check("A10 MCP act: canopy spacing draw", reply and not reply.get("isError"), reply)
    app.canopy(space, action="reset", lease=lease)

    # ---- A11 captures: dark, dense, narrow ----
    def gallery(url, prefix, viewport):
        s = open_page(app, url, viewport)
        if "dense" in url:
            reply = app.canopy(s, action="spacing", selector="#g", limit=24, draw=True, screenshot=True)
            shots.keep(reply, f"{prefix}-spacing")
            app.canopy(s, action="reset")
            reply = app.canopy(s, action="annotate", screenshot=True,
                               items=[{"selector": f"#c{i}", "label": f"Celda {i}"} for i in (1, 2, 3, 13, 14, 25, 96)])
            shots.keep(reply, f"{prefix}-annotate")
            good = ok(reply)
            app.canopy(s, action="reset")
            reply = app.canopy(s, action="diagnose", selector=".c", limit=20, highlight=True, screenshot=True)
            shots.keep(reply, f"{prefix}-diagnose")
            return good and ok(reply) and result(reply)["diagnose"]["summary"]["issues"] == {"truncated": 4}
        reply = app.canopy(s, action="diagnose", selector=".card .title, #buy, #menu, #name, #tiny", highlight=True,
                           screenshot=True)
        shots.keep(reply, f"{prefix}-diagnose")
        good = ok(reply)
        app.canopy(s, action="reset")
        app.canopy(s, action="spacing", selector="#list", draw=True)
        reply = app.canopy(s, action="spacing", selector=".tabs a", draw=True, screenshot=True)
        shots.keep(reply, f"{prefix}-spacing")
        good = good and ok(reply)
        app.canopy(s, action="reset")
        reply = app.canopy(s, action="annotate", screenshot="fullPage", items=[
            {"selector": ".card .title", "label": "Cortado por #card"},
            {"selector": "#buy", "label": "Tapado por el aviso"},
            {"selector": "#name", "label": "Truncado con …"},
            {"selector": "#list li:nth-child(4)", "label": "+6 px a la izquierda"},
            {"selector": "#tiny", "label": "16×16"},
            {"selector": "#menu", "label": "z-index 999 no escapa de #wrap"},
        ])
        shots.keep(reply, f"{prefix}-annotate")
        return good and ok(reply)

    r.check("A11 dark page: every overlay drawn and captured", gallery(f"{base}/dark", "08-dark", (1280, 800)))
    r.check("A11 dense page", gallery(f"{base}/dense", "09-dense", (1280, 800)))
    s = open_page(app, f"{base}/narrow", (360, 640))
    reply = app.canopy(s, action="diagnose", selector="#long, #close", highlight=True, screenshot=True)
    shots.keep(reply, "10-narrow-diagnose")
    found = [sorted(issues(e)) for e in result(reply).get("diagnose", {}).get("elements", [])]
    good = ok(reply) and sorted(found) == [["smallTarget"], ["truncated"]]
    app.canopy(s, action="reset")
    reply = app.canopy(s, action="spacing", selector="#actions", draw=True, screenshot=True)
    shots.keep(reply, "10-narrow-spacing")
    good = good and ok(reply) and result(reply)["spacing"]["issues"][0]["code"] == "gap"
    app.canopy(s, action="reset")
    reply = app.canopy(s, action="annotate", screenshot=True, items=[
        {"selector": "#close", "label": "Objetivo táctil de 20×20: mínimo 24"},
        {"selector": "#long", "label": "El nombre se corta con puntos suspensivos"},
        {"selector": "#actions a:last-child", "label": "Separación distinta: 15 en vez de 8"},
        {"selector": "#foot", "label": "El pie fijo tapa el final del contenido"},
        {"selector": "#brand", "label": "Marca"},
    ])
    shots.keep(reply, "10-narrow-annotate")
    r.check("A11 narrow viewport (360 px): chips stay inside the page", good and ok(reply), found)
    if shots.directory:
        print("captures:", shots.directory, len(shots.saved), flush=True)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    parser.add_argument("--shots")
    args = parser.parse_args()
    if args.shots:
        pathlib.Path(args.shots).mkdir(parents=True, exist_ok=True)
    binary = str(pathlib.Path(args.binary).resolve())
    work = pathlib.Path(tempfile.mkdtemp(prefix="nautaz-e2e-049-"))
    env = dict(os.environ)
    env["NAUTAZ_ARTIFACTS"] = str(work / "artifacts")
    env["NAUTAZ_UPLOADS"] = str(work / "uploads")
    env["NAUTAZ_CONFIG_DIR"] = str(work / "config")
    (work / "uploads").mkdir()
    env.setdefault("LD_LIBRARY_PATH", str(pathlib.Path(binary).parent))
    server = serve()
    base = f"http://127.0.0.1:{server.server_address[1]}"
    r = Results()
    app = App(binary, work, env)
    try:
        if not r.check("A0 headless daemon ready", app.wait_ready()):
            print((work / "nautaz.err").read_text()[-3000:])
            return 1
        run(app, base, r, work, binary, env, Shots(args.shots))
    finally:
        app.stop()
        server.shutdown()
        shutil.rmtree(work, ignore_errors=True)
    print(f"\n{r.passed} PASS / {r.failed} FAIL")
    return 0 if r.failed == 0 else 1


if __name__ == "__main__":
    sys.exit(main())
