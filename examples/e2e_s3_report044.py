#!/usr/bin/env python3
"""Spec 044-A E2E: portable evidence report (real CEF, headless, local fixture, no network).

  R1  capabilities: evidence exportPreview, report formats/profiles/locales, brands.
  R2  a recorded session with every secret source: password field, plan secret variable,
      URL query, route header, console text echoing the password and an uploaded file name; an `expect`
      screenshot diff and an `audit` finding.
  R3  exportPreview returns the manifest and writes nothing; export with `expect` of that
      hash writes report.html + ctrf-report.json; a changed selection is EXPORT_CHANGED.
  R4  redaction: no secret in the outputs, raw, base64 or URL-encoded.
  R5  the page: CSP with the script hash, no network, filters work (script ran), lang.
  R6  CTRF 0.3.0 shape; ZIP above maxHtmlBytes with index.html, data/ and the CTRF file,
      entries verified against the manifest hashes; plain export also writes the report.
  R7  saved brands by CLI (acme, globex) with generated PNG logos: export by id, default
      switch, deleting the default falls back to Nautaz, unknown id is BRAND_NOT_FOUND,
      logos under uploads with logoRoot, outside paths refused, reset.
  R8  MCP: inspect evidence exportPreview/export with a brand id, artifacts brand reads,
      inline brand refused.
  R9  screenshots of the report (light/dark, en/es, three brands) saved with --shots.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s3_report044.py $PWD/target/debug/nautaz [--shots DIR]
"""
import argparse
import base64
import hashlib
import http.server
import json
import os
import pathlib
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import threading
import time
import urllib.parse
import zipfile
import zlib

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from e2e_s3_canopy import App, Results, code, mcp_call, ok, result  # noqa: E402

PASSWORD = "Pw-Report-7731!"
PLAN_SECRET = "PlanSecret-5521"
QUERY_TOKEN = "QueryTok-9902"
HEADER_SECRET = "HdrSecret-3381"
FILE_STEM = "contrato-privado-6620"

PAGE = """<!doctype html><html lang="en"><meta charset="utf-8"><title>login</title>
<style>body{margin:0;font:16px sans-serif;background:#fff}#pw,#user{position:absolute;left:20px;width:220px;height:30px}
#user{top:20px}#pw{top:70px}#go{position:absolute;left:20px;top:120px;width:120px;height:40px}
#file{position:absolute;left:20px;top:180px}#hero{position:absolute;left:300px;top:20px;width:80px;height:80px}</style>
<input id="user" aria-label="User"><input id="pw" type="password" aria-label="Password">
<button id="go">Save</button><input id="file" type="file" aria-label="Contract">
<img id="hero" src="/dot.png">
<script>
document.getElementById('go').onclick = () => {
  console.error('login failed for ' + document.getElementById('pw').value);
  document.body.style.background = '#fdd';
};
</script></html>"""
# Reports are opened over the fixture server: `navigate` only takes HTTP(S).
REPORTS = {}


def png(width, height, rgb, accent=None):
    """A small RGB PNG: solid color with an optional accent square (logos and the fixture)."""
    rows = []
    for y in range(height):
        row = bytearray([0])
        for x in range(width):
            inside = accent and width // 4 <= x < 3 * width // 4 and height // 4 <= y < 3 * height // 4
            row += bytes(accent if inside else rgb)
        rows.append(bytes(row))
    raw = b"".join(rows)

    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)

    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b""))


def serve():
    seen = []

    class Handler(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            seen.append((self.path, dict(self.headers)))
            path = urllib.parse.urlparse(self.path).path
            if path == "/login":
                body, kind = PAGE.encode(), "text/html; charset=utf-8"
            elif path in REPORTS:
                body, kind = REPORTS[path].read_bytes(), "text/html; charset=utf-8"
            elif path == "/dot.png":
                body, kind = png(8, 8, (35, 111, 122)), "image/png"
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
    return server, seen


def forms(secret):
    """The secret as it could leak: raw, URL-encoded, JSON-escaped and base64 (3 phases)."""
    out = {secret, urllib.parse.quote(secret), urllib.parse.quote_plus(secret), json.dumps(secret)[1:-1]}
    data = secret.encode()
    for shift in range(3):
        chunk = base64.b64encode(b"\0" * shift + data).decode()
        # Drop the characters that depend on the padding bytes or the next byte.
        start = {0: 0, 1: 2, 2: 3}[shift]
        out.add(chunk[start:len(chunk) - 4])
    return {f for f in out if len(f) >= 6}


def leaks(blob, secrets):
    text = blob.decode("latin-1")
    return sorted({s for s in secrets for f in forms(s) if f in text})


def cli(binary, sock, env, method, params):
    out = subprocess.run([binary, "cli", method, json.dumps(params), "--socket", str(sock)],
                         capture_output=True, text=True, env=env, timeout=60)
    try:
        return json.loads(out.stdout)
    except ValueError:
        return {"ok": False, "error": {"code": "CLI", "message": out.stderr[-500:]}}


def mcp_json(reply):
    if reply.get("isError"):
        return None
    structured = reply.get("structuredContent")
    if structured is not None:
        return structured
    for item in reply.get("content", []):
        if item.get("type") == "text":
            try:
                return json.loads(item["text"])
            except ValueError:
                return None
    return None


def record_session(app, base, work, lease_holder):
    """R2: one evidence session that touches every secret source."""
    space = app.call("space.create", {"viewport": {"width": 1024, "height": 700}})["space"]
    app.call("evidence", {"space": space, "action": "start", "captureFrames": True})
    app.call("policy", {"space": space, "routes": "allow"})
    app.call("route", {"space": space, "action": "add",
                       "rule": {"url": "*/login*", "continue": {"headers": {"Authorization": f"Bearer {HEADER_SECRET}"}}}})
    app.call("navigate", {"space": space, "url": f"{base}/login?token={QUERY_TOKEN}&v=1"})
    app.call("wait", {"space": space, "condition": {"kind": "load"}, "timeoutMs": 30000}, timeout=40)
    time.sleep(0.4)
    app.call("expect", {"space": space, "assert": {"kind": "screenshot", "baseline": "report044", "updateBaseline": True}})
    app.call("click", {"space": space, "x": 120, "y": 85})
    app.call("fill", {"space": space, "text": PASSWORD})
    app.call("click", {"space": space, "x": 120, "y": 35})
    app.call("plan", {"space": space, "variables": {"password": PLAN_SECRET},
                      "steps": [{"op": "type", "text": "${password}"}]})
    app.call("upload", {"space": space, "files": [f"{FILE_STEM}.pdf"]})
    app.call("click", {"space": space, "x": 80, "y": 140})
    time.sleep(0.5)
    app.raw("expect", {"space": space, "assert": {"kind": "screenshot", "baseline": "report044"}, "timeoutMs": 1000})
    app.raw("audit", {"space": space})
    app.raw("click", {"space": space, "locator": {"selector": "#does-not-exist"}})
    return space


def export(app, space, **report):
    return app.raw("evidence", {"space": space, "action": "export", **report}, timeout=120)


def report_url(path):
    key = f"/report/{len(REPORTS)}.html"
    REPORTS[key] = pathlib.Path(path)
    return BASE[0] + key


BASE = [""]


def shoot(app, path, out, scheme="light", width=1200, mode="fullPage"):
    """Screenshot a report file with Nautaz itself (fullPage), in the given color scheme."""
    space = app.call("space.create", {"viewport": {"width": width, "height": 900}})["space"]
    app.call("emulation", {"space": space, "colorScheme": scheme})
    app.call("navigate", {"space": space, "url": report_url(path)})
    app.call("wait", {"space": space, "condition": {"kind": "load"}, "timeoutMs": 30000}, timeout=40)
    time.sleep(0.6)
    shot = app.raw("screenshot", {"space": space, "mode": mode}, timeout=90)
    if not shot.get("ok") and shot.get("error", {}).get("code") == "CAPTURE_TOO_LARGE":
        # Since 044-C the diagnostics section can make the page taller than one capture.
        shot = app.raw("screenshot", {"space": space, "mode": "viewport"}, timeout=90)
    assert shot.get("ok"), shot
    shot = shot["result"]
    if out:
        shutil.copy(shot["path"], out)
    console = app.call("console", {"space": space, "level": "error"})
    app.call("space.close", {"space": space})
    return shot, console


def run(app, base, r, work, binary, env, shots):
    secrets = [PASSWORD, PLAN_SECRET, QUERY_TOKEN, HEADER_SECRET, FILE_STEM]
    caps = app.call("capabilities")["evidence"]
    r.check("R1 capabilities: exportPreview and report options",
            "exportPreview" in caps["actions"] and caps["report"]["ctrf"] == "0.3.0"
            and caps["report"]["locales"] == ["en", "es"] and caps["report"]["brands"]["builtin"] == "nautaz", caps)

    (work / "uploads").mkdir(exist_ok=True)
    (work / "uploads" / f"{FILE_STEM}.pdf").write_bytes(b"%PDF-1.4\n%secret\n")
    space = record_session(app, base, work, None)
    status = app.call("evidence", {"space": space, "action": "status"})
    r.check("R2 session recorded with frames", status["counts"]["entries"] >= 10 and status["counts"]["frames"] >= 3, status)

    # --- R3 preview / export / expect -------------------------------------------------------
    evidence_dir = pathlib.Path(env["NAUTAZ_ARTIFACTS"]) / "evidence"
    before = sorted(p.name for p in evidence_dir.rglob("*") if p.is_file())
    preview = app.raw("evidence", {"space": space, "action": "exportPreview"})
    manifest = result(preview)
    after = sorted(p.name for p in evidence_dir.rglob("*") if p.is_file())
    r.check("R3 exportPreview returns the manifest and writes nothing",
            ok(preview) and manifest.get("schema") == "nautaz.report-export/v1" and len(manifest.get("manifestHash", "")) == 64
            and before == after and manifest["brand"]["id"] == "nautaz", (preview, before, after))
    items = manifest.get("items", [])
    kinds = {i["kind"] for i in items}
    r.check("R3 manifest lists frames and the expect images with sha256",
            {"frame", "baseline", "actual", "diff"} <= kinds
            and all(i.get("sha256") or not i["included"] for i in items), items[:6])
    r.check("R3 manifest counts the findings, steps and redactions",
            manifest["summary"]["findings"] >= 1 and manifest["summary"]["steps"] >= 8
            and manifest["redaction"]["count"] >= 1, manifest.get("summary"))
    stop = app.call("evidence", {"space": space, "action": "stop"})
    # The preview takes the same options as the export it approves (they are in the hash).
    preview = result(app.raw("evidence", {"space": space, "action": "exportPreview", "format": "html"}))
    again = result(app.raw("evidence", {"space": space, "action": "exportPreview", "format": "html"}))
    r.check("R3 a stopped session previews to the same hash", preview["manifestHash"] == again["manifestHash"], stop)
    frame_id = next(i["id"] for i in items if i["kind"] == "frame")
    changed = export(app, space, expect=preview["manifestHash"], format="html", exclude=[frame_id])
    r.check("R3 a different selection than the previewed one is EXPORT_CHANGED",
            code(changed) == "EXPORT_CHANGED" and changed["error"]["expected"] == preview["manifestHash"], changed)
    done = export(app, space, expect=preview["manifestHash"], format="html")
    report = result(done).get("report", {})
    html_path = pathlib.Path(report.get("path", "/nonexistent"))
    ctrf_path = pathlib.Path(report.get("ctrf", "/nonexistent"))
    r.check("R3 export with the previewed hash writes report.html and ctrf-report.json",
            ok(done) and report.get("format") == "html" and html_path.is_file() and ctrf_path.is_file()
            and report["manifestHash"] == preview["manifestHash"], done)
    if not html_path.is_file():
        return
    html = html_path.read_bytes()
    r.check("R3 report files are private (0600)",
            (html_path.stat().st_mode & 0o777) == 0o600 and (ctrf_path.stat().st_mode & 0o777) == 0o600)
    r.check("R3 export reports its sha256", hashlib.sha256(html).hexdigest() == report["sha256"])

    # --- R4 redaction -----------------------------------------------------------------------
    found = leaks(html, secrets) + leaks(ctrf_path.read_bytes(), secrets)
    r.check("R4 no secret in report.html or ctrf-report.json (raw, base64, URL-encoded)", not found, found)
    r.check("R4 console text that echoed the password is kept, redacted",
            b"login failed for" in html, html.count(b"login failed"))
    r.check("R4 redaction banner with the count",
            b"Redaction applied: " in html and report["redactions"] >= 1, report.get("redactions"))
    full = result(export(app, space, profile="full", format="html")).get("report", {})
    full_html = pathlib.Path(full["path"]).read_bytes()
    r.check("R4 the full profile still hides secrets (only file names come back)",
            not leaks(full_html, secrets[:-1]) and FILE_STEM.encode() in full_html, leaks(full_html, secrets))

    # --- R5 the page ------------------------------------------------------------------------
    text = html.decode()
    script = text.split("<script>")[1].split("</script>")[0]
    digest = base64.b64encode(hashlib.sha256(script.encode()).digest()).decode()
    r.check("R5 CSP: default-src none, data: images, only the hashed script",
            "default-src &#39;none&#39;" in text and f"script-src &#39;sha256-{digest}&#39;" in text
            and text.count("<script") == 1, text[:600])
    r.check("R5 no network: no http(s) in src/href",
            not any(a in text for a in ('src="http', 'href="http', 'url(http', 'src="//')))
    r.check("R5 lang en, every section present",
            '<html lang="en">' in text and all(f'id="{s}"' in text for s in
                                                ("summary", "charts", "conditions", "steps", "assertions", "findings",
                                                 "console", "network", "frames", "coverage")))
    _, console = shoot(app, html_path, None)
    r.check("R5 opening the report raises no CSP or script error", console.get("total", 0) == 0, console)
    viewer = app.call("space.create", {"viewport": {"width": 1200, "height": 900}})["space"]
    app.call("navigate", {"space": viewer, "url": report_url(html_path)})
    app.call("wait", {"space": viewer, "condition": {"kind": "load"}, "timeoutMs": 30000}, timeout=40)
    def shown():
        found = re.search(r"Rows shown:\s*(\d+)", app.call("text", {"space": viewer}).get("text", ""))
        return int(found.group(1)) if found else -1

    all_rows = shown()
    ref = app.call("find", {"space": viewer, "locator": {"selector": "#f-type"}})["matches"][0]["ref"]
    app.call("select", {"space": viewer, "ref": ref, "value": "finding"})
    time.sleep(0.3)
    narrowed = shown()
    r.check("R5 the filter script runs under the CSP (type=finding narrows the rows)",
            0 < narrowed < all_rows, (all_rows, narrowed))
    app.call("space.close", {"space": viewer})

    # --- R6 CTRF and ZIP --------------------------------------------------------------------
    ctrf = json.loads(ctrf_path.read_text())
    statuses = {t["status"] for t in ctrf["results"]["tests"]}
    extra_keys = set(ctrf.get("extra", {})) | {k for t in ctrf["results"]["tests"] for k in t.get("extra", {})}
    r.check("R6 CTRF 0.3.0: required fields, statuses and nautaz.* extras only",
            ctrf["reportFormat"] == "CTRF" and ctrf["specVersion"] == "0.3.0"
            and ctrf["results"]["tool"]["name"] == "nautaz"
            and statuses <= {"passed", "failed", "skipped", "pending", "other"}
            and all(k.startswith("nautaz.") for k in extra_keys)
            and ctrf["results"]["summary"]["tests"] == len(ctrf["results"]["tests"]), (statuses, extra_keys))
    zipped = result(export(app, space, maxHtmlBytes=65536))
    zrep = zipped.get("report", {})
    zpath = pathlib.Path(zrep.get("path", "/nonexistent"))
    r.check("R6 auto above maxHtmlBytes writes a ZIP", zrep.get("format") == "zip" and zpath.is_file(), zipped)
    if zpath.is_file():
        with zipfile.ZipFile(zpath) as z:
            names = z.namelist()
            data = {n: z.read(n) for n in names}
        hashes = {i["id"]: i["sha256"] for i in preview["items"] if i["included"]}
        # Since 044-C a session with audit findings also carries report.sarif at the end.
        tail = [n for n in names[1:] if not n.startswith("data/")]
        r.check("R6 ZIP: index.html first, data/<id>.png, ctrf-report.json, safe names",
                names[0] == "index.html" and "ctrf-report.json" in names
                and set(tail) <= {"ctrf-report.json", "report.sarif"}
                and all(n.endswith(".png") for n in names if n.startswith("data/"))
                and not any(".." in n or n.startswith("/") for n in names), names)
        r.check("R6 ZIP images match the manifest sha256",
                all(hashlib.sha256(data[f"data/{i}.png"]).hexdigest() == h for i, h in hashes.items()), hashes)
        r.check("R6 ZIP: page uses relative data/ images and no secret",
                b'src="data/' in data["index.html"] and not leaks(b"".join(data.values()), secrets))
        zctrf = json.loads(data["ctrf-report.json"])
        r.check("R6 ZIP CTRF attachments point into data/",
                any(a["path"].startswith("data/") for t in zctrf["results"]["tests"] for a in t.get("attachments", [])))
    plain = result(app.raw("evidence", {"space": space, "action": "export"}))
    r.check("R6 plain export keeps the 038 files and adds the report",
            pathlib.Path(plain.get("timeline", "/x")).is_file() and pathlib.Path(plain.get("viewer", "/x")).is_file()
            and plain.get("report", {}).get("format") == "html", plain)
    es = result(export(app, space, locale="es", format="html")).get("report", {})
    es_html = pathlib.Path(es["path"]).read_text()
    r.check("R6 locale es: lang and translated chrome", '<html lang="es">' in es_html and "Redacción aplicada" in es_html)
    if shots:
        shoot(app, es["path"], shots / "report-es-light.png")
        shoot(app, es["path"], shots / "report-es-dark.png", "dark")
    en = result(export(app, space, format="html")).get("report", {})
    if shots:
        shoot(app, en["path"], shots / "report-en-light.png")
        shoot(app, en["path"], shots / "report-en-dark.png", "dark")
        shoot(app, en["path"], shots / "report-en-narrow.png", width=420, mode="viewport")

    # --- R7 saved brands --------------------------------------------------------------------
    logos = work / "logos"
    logos.mkdir()
    (logos / "acme.png").write_bytes(png(96, 48, (0, 85, 170), (255, 170, 0)))
    (logos / "globex.png").write_bytes(png(64, 64, (40, 120, 60), (240, 240, 240)))
    (logos / "client.png").write_bytes(png(64, 32, (120, 40, 90)))
    (work / "uploads" / "client.png").write_bytes((logos / "client.png").read_bytes())
    sock = app.sock
    acme = cli(binary, sock, env, "artifacts", {"action": "setReportBrand", "id": "acme", "brand": {
        "name": "Acme QA", "issuer": {"name": "Acme Corp", "url": "https://acme.example", "logo": str(logos / "acme.png")},
        "recipient": {"name": "Client Ltd", "logo": str(logos / "client.png")},
        "colors": {"primary": "#0055AA", "accent": "#FFAA00"}, "footer": "Confidential · Acme QA"}})
    r.check("R7 CLI setReportBrand creates acme with copied logos",
            acme.get("ok") and result(acme)["created"] is True
            and result(acme)["brand"]["fields"]["issuer"]["logo"]["sha256"] == hashlib.sha256((logos / "acme.png").read_bytes()).hexdigest(), acme)
    globex = cli(binary, sock, env, "artifacts", {"action": "setReportBrand", "id": "globex", "logoRoot": "uploads", "brand": {
        "name": "Globex", "issuer": {"name": "Globex Inc", "logo": "client.png"}, "colors": {"primary": "#AACCEE"}, "locale": "es"}})
    r.check("R7 logo under uploads with logoRoot; pale primary adjusted with a warning",
            globex.get("ok") and result(globex)["brand"]["warnings"][0]["code"] == "brandingWarning", globex)
    outside = cli(binary, sock, env, "artifacts", {"action": "setReportBrand", "id": "globex", "logoRoot": "uploads",
                                                   "brand": {"issuer": {"logo": str(logos / "acme.png")}}})
    r.check("R7 logoRoot uploads refuses a path outside the uploads folder", code(outside) == "PATH_NOT_ALLOWED", outside)
    brand_dir = pathlib.Path(env["NAUTAZ_CONFIG_DIR"]) / "report-brand"
    r.check("R7 shared logo stored once", len(list(brand_dir.iterdir())) == 2, list(brand_dir.iterdir()))
    listing = result(cli(binary, sock, env, "artifacts", {"action": "reportBrands"}))
    r.check("R7 reportBrands lists nautaz first, then acme and globex, default nautaz",
            [b["id"] for b in listing["brands"]] == ["nautaz", "acme", "globex"] and listing["default"] == "nautaz", listing)
    by_id = result(export(app, space, brand="acme", format="html")).get("report", {})
    acme_html = pathlib.Path(by_id["path"]).read_text()
    r.check("R7 export by id uses the acme brand",
            by_id["brand"]["id"] == "acme" and "Acme Corp" in acme_html and "Client Ltd" in acme_html
            and "--primary:#0055AA" in acme_html and "Generated with Nautaz Browser" in acme_html, by_id.get("brand"))
    if shots:
        shoot(app, by_id["path"], shots / "report-brand-acme.png")
    cli(binary, sock, env, "artifacts", {"action": "setDefaultReportBrand", "id": "globex"})
    default = result(export(app, space, format="html")).get("report", {})
    r.check("R7 the saved default applies without a param (and its locale)",
            default["brand"] == {"id": "globex", "source": "saved", "warnings": default["brand"]["warnings"]}
            and default["locale"] == "es", default.get("brand"))
    if shots:
        shoot(app, default["path"], shots / "report-brand-globex.png")
    missing = export(app, space, brand="initech")
    r.check("R7 unknown brand id is BRAND_NOT_FOUND (no silent fallback)", code(missing) == "BRAND_NOT_FOUND", missing)
    deleted = result(cli(binary, sock, env, "artifacts", {"action": "deleteReportBrand", "id": "globex"}))
    back = result(export(app, space, format="html")).get("report", {})
    r.check("R7 deleting the default falls back to the Nautaz brand",
            deleted.get("defaultCleared") is True and back["brand"]["id"] == "nautaz", (deleted, back.get("brand")))
    if shots:
        shoot(app, back["path"], shots / "report-brand-nautaz.png")
    r.check("R7 the deleted brand's own logo copy is gone, the shared one stays",
            len(list(brand_dir.iterdir())) == 2 and "client" not in "".join(deleted.get("removedLogos", [])),
            (deleted.get("removedLogos"), list(brand_dir.iterdir())))
    ro = cli(binary, sock, env, "artifacts", {"action": "deleteReportBrand", "id": "nautaz"})
    r.check("R7 the built-in brand is read-only", code(ro) == "BRAND_READ_ONLY", ro)
    reset = result(cli(binary, sock, env, "artifacts", {"action": "resetReportBrand", "id": "acme"}))
    r.check("R7 reset keeps the name and removes the logos",
            reset["brand"]["name"] == "Acme QA" and reset["brand"]["fields"]["issuer"]["source"] == "default"
            and not list(brand_dir.iterdir()), reset)

    # --- R8 MCP -----------------------------------------------------------------------------
    cli(binary, sock, env, "artifacts", {"action": "setReportBrand", "id": "globex", "brand": {"name": "Globex"}})
    listed = mcp_json(mcp_call(binary, sock, env, "inspect", {"action": "artifacts", "brand": "*"}))
    got = mcp_json(mcp_call(binary, sock, env, "inspect", {"action": "artifacts", "brand": "globex"}))
    r.check("R8 MCP inspect artifacts lists and reads brands",
            listed and [b["id"] for b in listed["brands"]] == ["nautaz", "acme", "globex"]
            and got and got["id"] == "globex", (listed, got))
    mprev = mcp_json(mcp_call(binary, sock, env, "inspect", {"action": "evidence", "space": space,
                                                             "evidenceAction": "exportPreview", "report": {"brand": "globex", "locale": "es"}}))
    r.check("R8 MCP exportPreview with a brand id", mprev and mprev["brand"]["id"] == "globex" and mprev["locale"] == "es", mprev)
    inline = mcp_call(binary, sock, env, "inspect", {"action": "evidence", "space": space, "evidenceAction": "export",
                                                     "report": {"brand": {"issuer": {"name": "x", "logo": "/etc/hostname"}}}})
    r.check("R8 MCP refuses an inline brand object", inline.get("isError"), inline)
    mexp = mcp_json(mcp_call(binary, sock, env, "inspect", {"action": "evidence", "space": space,
                                                            "evidenceAction": "export", "report": {"brand": "globex", "format": "html"}}))
    r.check("R8 MCP export by brand id", mexp and mexp["report"]["brand"]["id"] == "globex", mexp)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    parser.add_argument("--shots", help="folder for the report screenshots")
    args = parser.parse_args()
    binary = str(pathlib.Path(args.binary).resolve())
    work = pathlib.Path(tempfile.mkdtemp(prefix="nautaz-e2e-044-"))
    shots = pathlib.Path(args.shots).resolve() if args.shots else None
    if shots:
        shots.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ)
    env["NAUTAZ_ARTIFACTS"] = str(work / "artifacts")
    env["NAUTAZ_UPLOADS"] = str(work / "uploads")
    env["NAUTAZ_CONFIG_DIR"] = str(work / "config")
    env.setdefault("LD_LIBRARY_PATH", str(pathlib.Path(binary).parent))
    (work / "uploads").mkdir()
    server, _ = serve()
    base = f"http://127.0.0.1:{server.server_address[1]}"
    BASE[0] = base
    r = Results()
    app = App(binary, work, env)
    try:
        if not r.check("R0 headless daemon ready", app.wait_ready()):
            print((work / "nautaz.err").read_text()[-3000:])
            return 1
        run(app, base, r, work, binary, env, shots)
    finally:
        app.stop()
        server.shutdown()
        if r.failed == 0:
            shutil.rmtree(work, ignore_errors=True)
        else:
            print(f"work kept: {work}")
    print(f"\n{r.passed} PASS / {r.failed} FAIL")
    return 0 if r.failed == 0 else 1


if __name__ == "__main__":
    sys.exit(main())
