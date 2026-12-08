#!/usr/bin/env python3
"""Spec 043-B E2E: accessibility/responsive audit, Canopy comparison and the R06 check
(real CEF, headless, local fixtures only, no network).

  A1  capabilities: `audit` command with the rule inventory; canopy compare/assert.
  A2  a deliberately defective page in three viewports (mobile 390x844 dpr3 touch, tablet
      820x1180 dpr2, desktop 1440x900): missing names/alt/labels, low contrast, overflow
      (only below 900 px), gradient background -> review, cross-origin iframe -> coverage.
  A3  every finding has the structured model (rule, space, viewport, status, severity,
      stable locator, summary, reason, observed/expected, coverage).
  A4  a second run gives identical fingerprints; another viewport gives other ones.
  A5  crossOriginFrames:true audits inside the frame (frame context in the locator).
  A6  rules subset, limit/truncation, includePasses, scope by locator, read-only (no lease).
  A7  a valid fixture yields zero `fail` in the three viewports (false positive rate).
  A8  canopy compare style/align across spaces: values per space, differences, notFound and
      ambiguous with the matches.
  A9  R06: an alignment finding gives a re-runnable check; it fails (EXPECT_FAILED) on the
      defect, also as a plan step, and passes after fixing the fixture; a missing element
      stays NO_MATCH.
  A10 MCP: observe audit, inspect canopy compare.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s3_audit043.py $PWD/target/debug/nautaz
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
from e2e_s3_canopy import App, Results, code, mcp_call, ok, result  # noqa: E402

PNG = bytes.fromhex(
    "89504e470d0a1a0a0000000d4948445200000001000000010806000000"
    "1f15c4890000000d49444154789c6360f8cfc0f01f0005000201e5270ee20000000049454e44ae426082")

VIEWPORTS = {
    "mobile": {"viewport": (390, 844), "dpr": 3.0, "touch": True},
    "tablet": {"viewport": (820, 1180), "dpr": 2.0, "touch": False},
    "desktop": {"viewport": (1440, 900), "dpr": 1.0, "touch": False},
}

DEFECT_STYLE = """
body{margin:0;font:16px/1.5 sans-serif;color:#172a30;background:#fff}
.banner{width:900px;height:40px;background:#e7eef0}
.low{color:#999999;background:#ffffff}
.big{color:#777777;font-size:24px}
.grad{background:linear-gradient(90deg,#103e48,#e7eef0);padding:4px}
.title{margin:0 0 0 20px;font-size:20px}
#city{display:block;margin:8px 0 0 __CITY__px;width:180px}
.cta{display:block;padding:8px 16px;font-size:16px}
@media (min-width:1000px){.cta{font-size:20px;padding:12px 24px}}
"""

DEFECT_BODY = """
<header><button class=icon-btn><svg width=16 height=16></svg></button>
<a href="/somewhere"></a></header>
<main>
<div class=banner>Banner ancho</div>
<img src="/px.png" width=20 height=20>
<img src="/px.png" width=20 height=20 alt="">
<img src="/px.png" width=20 height=20 alt="Logo de Nautaz">
<label for=ghost>Fantasma</label>
<input id=email placeholder="Correo">
<input id=broken aria-labelledby="missing-id">
<label for=fullname>Nombre</label><input id=fullname>
<p class=low>Texto gris claro</p>
<p class=big>Texto grande gris</p>
<div class=grad><p>Sobre degradado</p></div>
<h2 class=title>Ciudad</h2>
<label for=city>Ciudad de envío</label><input id=city>
<button class=cta>Comprar ahora</button>
<p>Primer párrafo</p>
<iframe src="__FRAME__" width=200 height=80 title="Anuncio"></iframe>
</main>
<script>
if (innerWidth > 1000) { const d = document.createElement('div'); d.className = 'desktop-only';
  d.textContent = 'Solo escritorio'; document.querySelector('main').appendChild(d); }
</script>
"""

VALID_BODY = """
<header><button aria-label="Abrir menú"><svg width=16 height=16 aria-hidden=true></svg></button>
<a href="/home">Inicio</a></header>
<main>
<h1>Página válida</h1>
<img src="/px.png" width=20 height=20 alt="Logo de Nautaz">
<img src="/px.png" width=20 height=20 alt="">
<label for=mail>Correo</label><input id=mail type=email placeholder="tu@correo">
<input aria-label="Buscar" type=search>
<p>Texto con buen contraste sobre blanco.</p>
<p style="color:#595959">Gris accesible 7:1.</p>
<button>Enviar</button>
<div style="background:linear-gradient(90deg,#103e48,#e7eef0)"><span>Degradado (revisión)</span></div>
</main>
"""

FRAME = """<!doctype html><html lang=es><meta charset=utf-8><body style="background:#fff">
<button class=x><svg width=10 height=10></svg></button><p>Dentro del marco</p></body>"""


def page(body, style, title):
    return (f"<!doctype html><html lang=es><meta charset=utf-8><meta name=viewport "
            f"content='width=device-width'><title>{title}</title><style>{style}</style>{body}")


def serve(frame_base_holder):
    class Handler(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            path, _, query = self.path.partition("?")
            kind = "text/html; charset=utf-8"
            if path == "/px.png":
                body, kind = PNG, "image/png"
            elif path == "/defect":
                city = "20" if "fixed=1" in query else "26"
                body = page(DEFECT_BODY.replace("__FRAME__", frame_base_holder[0] + "/frame"),
                            DEFECT_STYLE.replace("__CITY__", city), "defect").encode()
            elif path == "/valid":
                body = page(VALID_BODY, "body{margin:0;font:16px/1.5 sans-serif;color:#172a30;background:#fff}",
                            "valid").encode()
            elif path == "/frame":
                body = FRAME.encode()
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


def open_in(app, name, url):
    spec = VIEWPORTS[name]
    w, h = spec["viewport"]
    space = app.call("space.create", {"viewport": {"width": w, "height": h}})["space"]
    app.call("emulation", {"space": space, "dpr": spec["dpr"], "touch": spec["touch"]})
    time.sleep(0.3)
    app.call("navigate", {"space": space, "url": url})
    app.call("wait", {"space": space, "condition": {"kind": "load"}, "timeoutMs": 30000}, timeout=40)
    time.sleep(0.6)
    return space


def audit(app, space, **params):
    return app.raw("audit", dict(space=space, **params), timeout=90)


def by_rule(findings, rule, status=None):
    return [f for f in findings if f["ruleId"] == rule and (status is None or f["status"] == status)]


REQUIRED = ["findingId", "fingerprint", "ruleId", "spaceId", "viewport", "status", "severity",
            "locator", "summary", "reason", "observed", "expected", "coverage"]


def run(app, base, r, binary, env):
    caps = app.call("capabilities")
    rules = [rule["id"] for rule in caps.get("audit", {}).get("rules", [])]
    r.check("A1 capabilities: audit command with the six-rule inventory",
            "audit" in caps.get("commands", []) and rules == [
                "name.interactive", "img.alt", "form.label", "overflow.document", "overflow.element",
                "contrast.text"], rules)
    r.check("A1 capabilities: canopy compare and align assert",
            "compare" in caps.get("canopy", {}).get("actions", [])
            and "assert" in caps.get("canopy", {}).get("align", {}), json.dumps(caps.get("canopy", {}))[:300])

    spaces, reports = {}, {}
    for name, spec in VIEWPORTS.items():
        space = open_in(app, name, f"{base}/defect")
        spaces[name] = space
        reply = audit(app, space, limit=200)
        if not r.check(f"A2 [{name}] audit answers", ok(reply), reply):
            continue
        report = result(reply)
        reports[name] = report
        findings = report["findings"]
        w, h = spec["viewport"]
        vp = report["viewport"]
        r.check(f"A2 [{name}] viewport profile {w}x{h} dpr{spec['dpr']} touch={spec['touch']}",
                vp["width"] == w and vp["height"] == h and vp["dpr"] == spec["dpr"] and vp["touch"] == spec["touch"], vp)
        r.check(f"A2 [{name}] missing accessible names (icon button, empty link) fail",
                len(by_rule(findings, "name.interactive", "fail")) == 2,
                [f["summary"] for f in by_rule(findings, "name.interactive")])
        r.check(f"A2 [{name}] img without alt fails, decorative alt=\"\" and named pass",
                len(by_rule(findings, "img.alt", "fail")) == 1 and report["byRule"]["img.alt"]["pass"] == 2,
                report["byRule"]["img.alt"])
        labels = by_rule(findings, "form.label", "fail")
        reasons = " | ".join(f["reason"] for f in labels)
        r.check(f"A2 [{name}] label problems: placeholder-only, broken labelledby, orphan label",
                len(labels) == 3 and "placeholder" in reasons and "aria-labelledby" in reasons
                and "not associated" in reasons and report["byRule"]["form.label"]["pass"] >= 2, reasons)
        contrast_fail = by_rule(findings, "contrast.text", "fail")
        low = [f for f in contrast_fail if f["observed"].get("sample") == "Texto gris claro"]
        r.check(f"A2 [{name}] low contrast #999 on white fails at 2.85:1 (4.5:1 required)",
                len(low) == 1 and low[0]["observed"]["ratio"] == 2.85 and low[0]["expected"]["minRatio"] == 4.5
                and low[0]["units"] == "ratio", [f["observed"] for f in contrast_fail])
        big = [f for f in report["findings"] if f["observed"].get("sample") == "Texto grande gris"]
        r.check(f"A2 [{name}] large #777 text (4.48:1) is not a fail (3:1 for large text)",
                not big and report["byRule"]["contrast.text"]["pass"] >= 3, big)
        grad = [f for f in by_rule(findings, "contrast.text", "review") if "gradient" in f["reason"]]
        r.check(f"A2 [{name}] text over a gradient is review, never pass/fail",
                len(grad) == 1 and grad[0]["coverage"] == "partial" and grad[0]["observed"]["ratio"] is None, grad)
        doc = by_rule(findings + ([] if report["findings"] else []), "overflow.document")
        doc_status = report["byRule"]["overflow.document"]
        if w < 900:
            elem = by_rule(findings, "overflow.element", "fail")
            r.check(f"A2 [{name}] document overflow fails (900 px banner in {w} px) and names the culprit",
                    doc_status["fail"] == 1 and doc and doc[0]["observed"]["scrollWidth"] >= 900
                    and doc[0]["units"] == "px" and len(elem) == 1
                    and "banner" in json.dumps(elem[0]["locator"]), [doc, elem])
        else:
            r.check(f"A2 [{name}] no overflow at {w} px", doc_status["pass"] == 1 and doc_status["fail"] == 0
                    and report["byRule"]["overflow.element"]["fail"] == 0, doc_status)
        cov = report["coverage"]
        r.check(f"A2 [{name}] cross-origin iframe reported as uncovered (partial coverage)",
                cov["partial"] is True and len(cov["frames"]["uncovered"]) == 1
                and "crossOriginFrames" in json.dumps(cov["notes"]), cov)
        missing = [(f["ruleId"], k) for f in findings for k in REQUIRED if k not in f]
        persistent = all(f["locator"].get("selector") or (f["locator"].get("role") and f["locator"].get("name"))
                         for f in findings)
        r.check(f"A3 [{name}] structured model on every finding, persistent locators (never only a ref)",
                not missing and persistent and all(f["spaceId"] == space for f in findings)
                and all(f["severity"] in ("serious", "moderate") for f in findings), missing[:5])
        labelled = result(audit(app, space, includePasses=True, rules=["form.label"]))["findings"]
        r.check(f"A3 [{name}] labelled field located by role+name, ref only accompanies",
                any(f["locator"].get("role") == "textbox" and f["locator"].get("name") == "Nombre"
                    and f["locator"].get("ref") and f["status"] == "pass" for f in labelled),
                [f["locator"] for f in labelled])
        again = result(audit(app, space, limit=200))
        first = sorted(f["fingerprint"] for f in findings)
        second = sorted(f["fingerprint"] for f in again["findings"])
        r.check(f"A4 [{name}] second run: identical fingerprints and summary",
                first == second and again["summary"] == report["summary"], (report["summary"], again["summary"]))

    if len(reports) == 3:
        prints = {name: {f["fingerprint"] for f in rep["findings"]} for name, rep in reports.items()}
        r.check("A4 fingerprints depend on the viewport profile",
                not (prints["mobile"] & prints["tablet"]) and not (prints["mobile"] & prints["desktop"]))
        summary = {name: rep["summary"] for name, rep in reports.items()}
        print("    defect summary per viewport:", json.dumps(summary))

    mobile = spaces.get("mobile")
    if mobile:
        reply = audit(app, mobile, crossOriginFrames=True, rules=["name.interactive"])
        rep = result(reply)
        inner = [f for f in rep.get("findings", []) if (f["locator"].get("frame") or "").startswith("cross-origin:")]
        r.check("A5 crossOriginFrames: the frame's unnamed button is found with its frame context",
                ok(reply) and len(inner) == 1 and inner[0]["status"] == "fail"
                and rep["coverage"]["frames"]["crossOriginAudited"] == 1
                and not rep["coverage"]["frames"]["uncovered"]
                and inner[0]["locator"].get("ref", "").startswith("f"), rep.get("coverage") or reply)
        reply = audit(app, mobile, rules=["img.alt"], limit=1, includePasses=True)
        rep = result(reply)
        r.check("A6 rules subset, limit and truncation (fail listed first)",
                ok(reply) and rep["rules"] == ["img.alt"] and len(rep["findings"]) == 1
                and rep["findings"][0]["status"] == "fail" and rep["truncated"] is True
                and rep["summary"]["total"] == 3, rep)
        reply = audit(app, mobile, scope={"selector": "header"}, rules=["name.interactive", "overflow.document"])
        rep = result(reply)
        r.check("A6 scope by locator: only the header, overflow.document not evaluated",
                ok(reply) and rep["summary"]["fail"] == 2 and rep["coverage"]["scope"] == "element"
                and "overflow.document" not in json.dumps(rep["findings"]), rep)
        r.check("A6 unknown rule -> INVALID_ARGUMENT listing the inventory",
                code(reply := audit(app, mobile, rules=["aria.everything"])) == "INVALID_ARGUMENT"
                and "contrast.text" in reply["error"]["message"], reply)
        lease = app.call("space.claim", {"space": mobile, "owner": "other"})
        reply = audit(app, mobile, rules=["img.alt"])
        r.check("A6 read-only: audit works without the lease of a claimed space", ok(reply), reply)
        app.call("space.release", {"space": mobile, "lease": lease["lease"]})

    total_pass = total_fail = 0
    for name in VIEWPORTS:
        space = open_in(app, name, f"{base}/valid")
        rep = result(audit(app, space, includePasses=True, limit=200))
        fails = [f["summary"] for f in rep.get("findings", []) if f["status"] == "fail"]
        total_pass += rep.get("summary", {}).get("pass", 0)
        total_fail += len(fails)
        r.check(f"A7 [{name}] valid fixture: zero fail ({rep.get('summary')})", rep and not fails, fails)
        app.call("space.close", {"space": space})
    print(f"    false positives on the valid fixture: {total_fail} fail / {total_pass} pass")

    if mobile and spaces.get("desktop"):
        desk = spaces["desktop"]
        reply = app.canopy(mobile, action="compare", spaces=[desk], read="style", selector=".cta",
                           properties=["font-size", "padding-top", "color"])
        rep = result(reply)
        fields = [d["field"] for d in rep.get("differences", [])]
        r.check("A8 compare style: per-space values and the differences (media query font-size)",
                ok(reply) and rep["comparable"] == 2 and "font-size" in fields and "box.width" in fields
                and rep["differences"][fields.index("font-size")]["values"] == {mobile: "16px", desk: "20px"}
                and "color" in rep["same"] and rep["spaces"][0]["viewport"]["width"] == 390, rep)
        reply = app.canopy(mobile, action="compare", spaces=[desk], read="style", selector=".desktop-only")
        rep = result(reply)
        r.check("A8 compare: element missing in one viewport is notFound there",
                ok(reply) and [s["status"] for s in rep["spaces"]] == ["notFound", "ok"], rep)
        reply = app.canopy(mobile, action="compare", spaces=[desk], read="style", selector="p")
        rep = result(reply)
        r.check("A8 compare: several matches are ambiguous with access to the matches",
                ok(reply) and all(s["status"] == "ambiguous" and s["matches"] and s["matches"][0].get("ref")
                                  for s in rep["spaces"]), rep)
        reply = app.canopy(mobile, action="compare", spaces=[desk], read="align", axis="x", mode="start",
                           tolerance=0.5, **{"from": {"selector": "h2.title"}, "to": {"selector": "#city"}})
        rep = result(reply)
        r.check("A8 compare align: deltas per viewport with a finding each",
                ok(reply) and all(s["status"] == "ok" and s["summary"]["maxAbsDelta"] == 6
                                  and s["finding"]["status"] == "fail" for s in rep["spaces"]), rep)
        r.check("A8 compare with a ref is refused (refs belong to one space)",
                code(app.canopy(mobile, action="compare", spaces=[desk], read="style", ref="r1"))
                == "INVALID_ARGUMENT")

    # A9 R06 on the desktop space.
    space = spaces.get("desktop")
    if space:
        align = dict(action="align", axis="x", mode="start", tolerance=0.5,
                     **{"from": {"selector": "h2.title"}, "to": {"selector": "#city"}})
        reply = app.canopy(space, **align)
        rep = result(reply)
        finding = rep.get("finding", {})
        check = rep.get("proposedCheck")
        r.check("A9 alignment finding: fail, 6 px, tolerance 0.5 px, units px, proposed check",
                ok(reply) and finding.get("status") == "fail" and finding.get("observed", {}).get("maxAbsDelta") == 6
                and finding.get("tolerance") == 0.5 and finding.get("units") == "px"
                and check and check.get("assert") is True, rep)
        params = {k: v for k, v in (check or {}).items() if k != "op"}
        reply = app.canopy(space, **params)
        r.check("A9 the check fails on the defect (EXPECT_FAILED, misaligned, out-of-tolerance pairs)",
                code(reply) == "EXPECT_FAILED" and reply["error"]["reason"] == "misaligned"
                and reply["error"]["outOfTolerance"] and reply["error"]["finding"]["status"] == "fail", reply)
        reply = app.raw("plan", {"space": space, "steps": [check]})
        r.check("A9 the check as a plan step fails the plan", not ok(reply) or
                any(step.get("ok") is False for step in result(reply).get("steps", [])), reply)
        missing = dict(params, to={"selector": "#nowhere"})
        r.check("A9 a missing element stays NO_MATCH (not a measurement failure)",
                code(app.canopy(space, **missing)) == "NO_MATCH")
        app.call("navigate", {"space": space, "url": f"{base}/defect?fixed=1"})
        app.call("wait", {"space": space, "condition": {"kind": "load"}, "timeoutMs": 30000}, timeout=40)
        time.sleep(0.5)
        reply = app.canopy(space, **params)
        r.check("A9 after fixing the fixture the same check passes", ok(reply)
                and result(reply)["finding"]["status"] == "pass"
                and result(reply)["finding"]["fingerprint"] == finding.get("fingerprint"), reply)
        reply = app.raw("plan", {"space": space, "steps": [check]})
        r.check("A9 and the plan step passes", ok(reply) and all(
            step.get("ok", True) for step in result(reply).get("steps", [])), reply)

    if mobile:
        out = mcp_call(binary, app.sock, env, "observe", {"action": "audit", "space": mobile,
                                                         "rules": ["img.alt"]})
        r.check("A10 MCP observe audit", out and not out.get("isError") and "img.alt" in json.dumps(out),
                json.dumps(out)[:300])
        if spaces.get("desktop"):
            out = mcp_call(binary, app.sock, env, "inspect", {"action": "canopy", "space": mobile, "canopy": {
                "action": "compare", "spaces": [spaces["desktop"]], "read": "style", "selector": ".cta"}})
            r.check("A10 MCP inspect canopy compare", out and not out.get("isError")
                    and "differences" in json.dumps(out), json.dumps(out)[:300])


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    args = parser.parse_args()
    binary = str(pathlib.Path(args.binary).resolve())
    work = pathlib.Path(tempfile.mkdtemp(prefix="nautaz-e2e-043-"))
    env = dict(os.environ)
    env["NAUTAZ_ARTIFACTS"] = str(work / "artifacts")
    env.setdefault("LD_LIBRARY_PATH", str(pathlib.Path(binary).parent))
    holder = [""]
    frame_server = serve(holder)
    server = serve(holder)
    holder[0] = f"http://127.0.0.1:{frame_server.server_address[1]}"
    base = f"http://127.0.0.1:{server.server_address[1]}"
    r = Results()
    app = App(binary, work, env)
    try:
        if not r.check("A0 headless daemon ready", app.wait_ready()):
            print((work / "nautaz.err").read_text()[-3000:])
            return 1
        run(app, base, r, binary, env)
    finally:
        app.stop()
        server.shutdown()
        frame_server.shutdown()
        shutil.rmtree(work, ignore_errors=True)
    print(f"\n{r.passed} PASS / {r.failed} FAIL")
    return 0 if r.failed == 0 else 1


if __name__ == "__main__":
    sys.exit(main())
