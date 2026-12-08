#!/usr/bin/env python3
"""Spec 044-A window E2E: Settings › «Informes» (saved report brands), real CEF window.

  B1  `ui.reportBrands {open:true}` opens Settings on «Informes»: only the built-in, read-only
      Nautaz brand, the default; empty state with «Añadir marca».
  B2  «Añadir marca» + typing: name, id, issuer (name, website, logo from a temp PNG),
      recipient, footer, Spanish; a text color with too little contrast is shown as
      adjusted («Se verá como #…») by the debounced `previewReportBrand`; the preview card
      uses the adjusted color; an invalid hex is refused next to its field.
  B3  «Guardar» writes the brand through `setReportBrand` (file, stored logo by content,
      thumbnail in the list); the color popup opens on the swatch.
  B4  «Usar por defecto» and an export by `nautaz cli` use the saved brand.
  B5  «Duplicar» creates «… (copia)» with a free id and the same logo (stored once).
  B6  «Eliminar» asks first (modal naming the brand) and deletes.
  B7  eyedropper: armed, the settings step aside; a click on the page of a space (real
      pointer events at the panel) takes the fixture's known color; `pick` at page
      coordinates does the same; Esc cancels.
  B8  «Restablecer» of one color uses `resetReportBrand`; «Volver a Nautaz» resets the
      default and the next export uses the built-in brand.
  B9  «Buscar…» next to each logo field: the system file chooser is detected
      (`chooserAvailable`); a simulated answer (`browse:{field,result}`, no dialog) fills
      the field as if typed (thumbnail and preview follow), a `file://` URI is decoded,
      a cancel leaves the field, a non-local URI is refused with a translated note.
      `--real-chooser` also opens the real chooser once (portal/zenity/kdialog), takes a
      root screenshot after ~2 s and closes it (`browseClose`); nothing is left open.
  Screenshots (--shots DIR): list, editor, color popup, contrast warning, preview card,
  delete confirmation and eyedropper bar, light ES and dark EN.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  DISPLAY=:1 python3 examples/e2e_s3_report_brands_ui.py $PWD/target/debug/nautaz --shots DIR
"""
import argparse
import http.server
import json
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile
import threading
import time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from e2e_s3_canopy import App, Results, own_window, wait_for  # noqa: E402
from e2e_s3_report044 import png  # noqa: E402

# The eyedropper must read exactly this color from the page.
KNOWN = "#C0392B"
PAGE = f"""<!doctype html><html lang=es><meta charset=utf-8><title>Paleta</title>
<style>html,body{{margin:0;height:100%;background:{KNOWN}}}
h1{{margin:0;padding:24px;color:#fff;font:700 28px sans-serif}}</style>
<h1>Paleta conocida</h1>"""


def serve():
    class Handler(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            data = PAGE.encode()
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        def log_message(self, *_):
            pass

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    parser.add_argument("--shots", default=None)
    parser.add_argument("--monitor", default=None)
    parser.add_argument("--real-chooser", action="store_true",
                        help="also open the real system file chooser once (and close it)")
    options = parser.parse_args()
    binary = str(pathlib.Path(options.binary).resolve())
    shots = pathlib.Path(options.shots) if options.shots else None
    if shots:
        shots.mkdir(parents=True, exist_ok=True)
    work = pathlib.Path(tempfile.mkdtemp(prefix="nautaz-e2e-brandsui-"))
    home = work / "home"
    home.mkdir()
    config = work / "config"
    env = dict(os.environ, LD_LIBRARY_PATH=str(pathlib.Path(binary).parent), HOME=str(home),
               XDG_CONFIG_HOME=str(home / ".config"), XDG_DATA_HOME=str(home / ".local/share"),
               NAUTAZ_ARTIFACTS=str(work / "artifacts"), NAUTAZ_CONFIG_DIR=str(config),
               NAUTAZ_PROFILE=str(work / "profile"))
    xauth = pathlib.Path(os.environ.get("XAUTHORITY") or pathlib.Path.home() / ".Xauthority")
    if xauth.exists():
        env["XAUTHORITY"] = str(xauth)
    env.pop("NAUTAZ_THEME", None)
    logos = work / "logos"
    logos.mkdir()
    logo = logos / "acme.png"
    logo.write_bytes(png(96, 48, (10, 92, 54), (214, 174, 96)))
    second = logos / "cliente dos.png"
    second.write_bytes(png(64, 64, (40, 63, 153), (246, 248, 247)))
    not_image = logos / "notas.txt"
    not_image.write_text("not an image\n")
    server = serve()
    base = f"http://127.0.0.1:{server.server_address[1]}"
    r = Results()
    app = App(binary, work, env, window=True, monitor=options.monitor)
    wid = None

    def capture(name):
        if shots and wid:
            time.sleep(1.2)
            subprocess.run(["import", "-window", wid, str(shots / name)], check=False)
            print("shot:", shots / name, flush=True)

    def hook(params=None):
        return app.stdin("ui.reportBrands", params or {}, timeout=90)

    def section():
        return hook()["result"]["section"]

    def settled(predicate, timeout=10):
        return wait_for(lambda: (lambda s: s if predicate(s) else None)(section()), timeout)

    def cli(method, params):
        out = subprocess.run([binary, "cli", method, json.dumps(params), "--socket", str(app.sock)],
                             capture_output=True, text=True, env=env, timeout=120)
        try:
            return json.loads(out.stdout.strip().splitlines()[-1])
        except (ValueError, IndexError):
            return {"ok": False, "stdout": out.stdout, "stderr": out.stderr[-2000:]}

    def view():
        return app.stdin("ui.view")["result"]

    try:
        if not r.check("B0 window ready on its own socket", app.wait_ready()):
            print((work / "nautaz.err").read_text()[-3000:])
            return 1
        wid = own_window(app.process.pid) if shots else None
        app.stdin("ui.settings", {"locale": "es", "theme": "light"})
        # A space with a known color for the eyedropper, recording evidence for the exports.
        space = app.call("space.create", {"viewport": {"width": 800, "height": 500}})["space"]
        app.call("evidence", {"space": space, "action": "start"})
        app.call("navigate", {"space": space, "url": f"{base}/palette"})
        app.call("wait", {"space": space, "condition": {"kind": "load"}, "timeoutMs": 30000}, timeout=40)

        # B1: open, empty state.
        hook({"open": True})
        sec = settled(lambda s: s["loaded"] and s["selected"] == "nautaz" and s["form"] and s["open"])
        r.check("B1 «Informes» opens with only the built-in Nautaz brand, default and read-only",
                sec and [b["id"] for b in sec["brands"]] == ["nautaz"] and sec["brands"][0]["readOnly"]
                and sec["default"] == "nautaz" and sec["actions"]["add"] and not sec["actions"]["delete"], sec)
        r.check("B1 the section is in the settings navigation", view()["prefs"]["section"] == "reports")
        capture("brands-list-empty-light-es.png")

        # B2: add and type.
        sec = hook({"add": True})["result"]["section"]
        r.check("B2 «Añadir marca» starts a new brand with a free id",
                sec["creating"] and sec["form"]["name"] == "Marca nueva" and sec["form"]["id"] == "marca-nueva", sec)
        sec = hook({"set": {"name": "Acme QA", "id": "acme", "footer": "Confidencial", "locale": "es",
                            "issuer": {"name": "Acme QA", "url": "https://acme.test", "logo": str(logo)},
                            "recipient": {"name": "Cliente SA"},
                            "colors": {"primary": "#0A5C36", "text": "#12345"}}})["result"]["section"]
        r.check("B2 an invalid hex is refused next to its field and «Guardar» is disabled",
                any(p["field"] == "colors.text" for p in sec["problems"]) and not sec["actions"]["save"], sec["problems"])
        refused = hook({"save": True})
        r.check("B2 saving an invalid form is refused (INVALID_ARGUMENT)",
                (refused.get("error") or {}).get("code") == "INVALID_ARGUMENT", refused)
        hook({"set": {"colors": {"text": "#9AD0F5"}}})
        sec = settled(lambda s: s["preview"] and s["preview"].get("current") and not s["previewPending"], 15)
        adjusted = {a["color"]: a for a in (sec or {}).get("preview", {}).get("adjusted", [])}
        text = adjusted.get("text", {})
        r.check("B2 a pale text color is shown as adjusted («Se verá como #…») by previewReportBrand",
                text.get("given") == "#9AD0F5" and text.get("used") not in (None, "#9AD0F5")
                and text.get("adjustedRatio", 0) >= 4.5 and text.get("text", "").startswith("Se verá como #"), sec and sec["preview"])
        r.check("B2 the preview card uses the adjusted text color and the brand names",
                sec and sec["card"]["text"] == text.get("used") and sec["card"]["primary"] == "#0A5C36"
                and sec["card"]["issuer"] == "Acme QA" and sec["card"]["recipient"] == "Cliente SA"
                and sec["card"]["credit"] == "Generado con Nautaz Browser", sec and sec["card"])
        r.check("B2 nothing is written before «Guardar»", not (config / "report-brands.json").exists())
        capture("brands-editor-new-light-es.png")

        # B3: save.
        saved = hook({"save": True})
        res = saved.get("result") or {}
        sec = res.get("section") or {}
        stored = list((config / "report-brand").glob("*.png")) if (config / "report-brand").exists() else []
        r.check("B3 «Guardar» creates the brand through setReportBrand (file + logo stored by content)",
                saved.get("ok") and res.get("created") is True and (config / "report-brands.json").exists()
                and len(stored) == 1 and stored[0].read_bytes() == logo.read_bytes(), saved)
        r.check("B3 the editor shows the saved brand (clean, not creating)",
                sec.get("selected") == "acme" and not sec.get("creating") and not sec.get("dirty")
                and sec["form"]["issuer"]["logo"].get("stored"), sec.get("form"))
        sec = settled(lambda s: any(b["id"] == "acme" and b["thumbnail"] for b in s["brands"]), 10)
        r.check("B3 the list shows acme with its logo thumbnail", bool(sec), section()["brands"])
        capture("brands-editor-saved-light-es.png")
        hook({"reveal": "colors"})
        hook({"popup": "primary"})
        sec = settled(lambda s: s["popup"] == "primary", 5)
        r.check("B3 the swatch opens the color popup", bool(sec))
        capture("brands-color-popup-light-es.png")
        hook({"popup": None})

        # B4: default + export.
        reply = hook({"setDefault": "acme"})
        r.check("B4 «Usar por defecto» makes acme the default",
                reply.get("ok") and reply["result"]["section"]["default"] == "acme", reply)
        exported = cli("evidence", {"space": space, "action": "export", "format": "html"})
        report = (exported.get("result") or {}).get("report", {})
        html = pathlib.Path(report.get("path", "/nonexistent")).read_text() if report.get("path") else ""
        r.check("B4 an export by the CLI uses the default saved brand",
                report.get("brand", {}).get("id") == "acme" and report.get("brand", {}).get("source") == "saved"
                and "Acme QA" in html and "Cliente SA" in html and "--primary:#0A5C36" in html, report)

        # B5: duplicate.
        sec = hook({"duplicate": True})["result"]["section"]
        r.check("B5 «Duplicar» names the copy and picks a free id",
                sec["creating"] and sec["form"]["name"] == "Acme QA (copia)" and sec["form"]["id"] == "acme-qa-copia"
                and sec["form"]["issuer"]["logo"].get("path", "").startswith(str(config)), sec["form"])
        dup = hook({"save": True})
        ids = [b["id"] for b in (dup.get("result") or {}).get("section", {}).get("brands", [])]
        r.check("B5 the copy is saved and shares the stored logo",
                dup.get("ok") and ids == ["nautaz", "acme", "acme-qa-copia"]
                and len(list((config / "report-brand").iterdir())) == 1, (dup, ids))

        # B6: delete with confirmation.
        sec = hook({"delete": True})["result"]["section"]
        r.check("B6 «Eliminar» opens a confirmation naming the brand", sec["confirmDelete"] == "Acme QA (copia)", sec)
        capture("brands-delete-confirm-light-es.png")
        gone = hook({"confirmDelete": True})
        sec = settled(lambda s: [b["id"] for b in s["brands"]] == ["nautaz", "acme"] and s["selected"] == "acme", 10)
        r.check("B6 confirming deletes it and selects the default brand",
                gone.get("ok") and gone["result"].get("deleted") == "acme-qa-copia" and bool(sec), gone)

        # B7: eyedropper.
        sec = hook({"eyedropper": "accent"})["result"]["section"]
        time.sleep(0.6)
        v = view()
        r.check("B7 arming the eyedropper steps the settings aside",
                sec["eyedropper"] == "accent" and v["prefs"]["open"] is False, (sec["eyedropper"], v["prefs"]))
        capture("brands-eyedropper-bar-light-es.png")
        panel = next(p for p in v["panels"] if p["id"] == space)
        x, y, w, h = panel["rect"]
        app.stdin("ui.view", {"prefs": {"clickAt": [x + w / 2, y + h / 2]}})
        sec = settled(lambda s: s["eyedropper"] is None and s["form"]["colors"]["accent"] == KNOWN, 10)
        r.check(f"B7 a click on the page takes its color ({KNOWN}) and the settings come back",
                bool(sec) and wait_for(lambda: view()["prefs"]["open"], 5), section()["form"]["colors"])
        hook({"eyedropper": "border"})
        picked = hook({"pick": {"space": space, "x": 400, "y": 400}})
        r.check("B7 pick at page coordinates reads the same pixel",
                picked.get("ok") and picked["result"]["section"]["form"]["colors"]["border"] == KNOWN, picked)
        hook({"eyedropper": "primary"})
        app.stdin("ui.view", {"prefs": {"key": "Escape"}})
        sec = settled(lambda s: s["eyedropper"] is None, 5)
        r.check("B7 Esc cancels and keeps the color",
                bool(sec) and sec["form"]["colors"]["primary"] == "#0A5C36", sec and sec["form"]["colors"])
        sec = settled(lambda s: s["preview"] and s["preview"].get("current") and not s["previewPending"], 15)
        hook({"reveal": "preview"})
        capture("brands-preview-card-light-es.png")
        hook({"reveal": "colors"})
        capture("brands-contrast-warning-light-es.png")
        hook({"reveal": "contrast"})
        capture("brands-contrast-table-light-es.png")
        reply = hook({"save": True})
        r.check("B7 the picked colors are saved", reply.get("ok")
                and json.loads((config / "report-brands.json").read_text())["brands"]["acme"]["colors"]["accent"] == KNOWN, reply)

        # B8: field reset + back to Nautaz.
        reply = hook({"resetField": "colors.accent"})
        saved_colors = json.loads((config / "report-brands.json").read_text())["brands"]["acme"]["colors"]
        r.check("B8 «Restablecer» of a color uses resetReportBrand (accent back to Nautaz)",
                reply.get("ok") and "accent" not in saved_colors and reply["result"]["section"]["form"]["colors"]["accent"] == "",
                (reply.get("error"), saved_colors))

        # B9: «Buscar…» (system file chooser), simulated answers.
        sec = settled(lambda s: s["chooserAvailable"] is not None, 10)
        r.check("B9 the system file chooser is detected for «Buscar…»",
                bool(sec) and sec["chooserAvailable"] is True and sec["chooser"] in ("portal", "zenity", "kdialog")
                and sec["browsing"] is None, sec and (sec["chooserAvailable"], sec["chooser"]))
        before = section()["form"]["issuer"]["logo"]
        sec = hook({"browse": {"field": "issuer", "result": "cancel"}})["result"]["section"]
        r.check("B9 a cancelled chooser leaves the field as it was",
                sec["form"]["issuer"]["logo"] == before and not sec["dirty"] and sec["browseNote"] is None, sec["form"]["issuer"])
        sec = hook({"browse": {"field": "recipient", "result": str(second)}})["result"]["section"]
        r.check("B9 a chosen file fills the field as if typed",
                sec["form"]["recipient"]["logo"].get("path") == str(second) and sec["dirty"], sec["form"]["recipient"])
        sec = settled(lambda s: s["form"]["recipient"]["logo"].get("thumbnail")
                      and s["preview"] and s["preview"].get("current") and not s["previewPending"], 15)
        r.check("B9 the logo thumbnail and the preview follow the chosen file",
                bool(sec) and not sec["problems"] and "error" not in sec["preview"], section()["form"]["recipient"])
        uri = "file://" + str(second).replace(" ", "%20")
        sec = hook({"browse": {"field": "issuer", "result": uri}})["result"]["section"]
        r.check("B9 a file:// URI is decoded to the local path (%20 → space)",
                sec["form"]["issuer"]["logo"].get("path") == str(second), sec["form"]["issuer"])
        settled(lambda s: s["form"]["issuer"]["logo"].get("thumbnail"), 10)
        hook({"reveal": "logos"})
        capture("brands-browse-light-es.png")
        sec = hook({"browse": {"field": "issuer", "result": str(not_image)}})["result"]["section"]
        sec = settled(lambda s: s["form"]["issuer"]["logo"].get("thumbError"), 10)
        r.check("B9 a file that is not an image is flagged next to the field",
                bool(sec) and sec["form"]["issuer"]["logo"]["path"] == str(not_image), section()["form"]["issuer"])
        sec = hook({"browse": {"field": "issuer", "result": "sftp://servidor/logo.png"}})["result"]["section"]
        note = sec["browseNote"] or {}
        r.check("B9 a non-local file is refused with a translated note; the field keeps its value",
                note.get("field") == "issuer" and "no está en este equipo" in note.get("text", "")
                and sec["form"]["issuer"]["logo"].get("path") == str(not_image), sec["browseNote"])
        capture("brands-browse-note-light-es.png")
        bad = hook({"browse": {"field": "footer", "result": "/tmp/x.png"}})
        r.check("B9 browse checks the field", (bad.get("error") or {}).get("code") == "INVALID_ARGUMENT", bad)
        if options.real_chooser:
            opened = hook({"browse": {"field": "issuer", "real": True}})
            ok = opened.get("ok") and opened["result"]["section"]["browsing"] == "issuer"
            r.check("B9 real: the system chooser opens (button disabled while open)", ok, opened)
            if ok:
                time.sleep(2.5)
                if shots:
                    subprocess.run(["import", "-window", "root", str(shots / "chooser-real-root.png")], check=False)
                    print("shot:", shots / "chooser-real-root.png", flush=True)
                capture("brands-browse-open-light-es.png")
                closed = hook({"browseClose": True})
                sec = settled(lambda s: s["browsing"] is None, 15)
                r.check("B9 real: closing the chooser is a cancel (field unchanged, nothing left open)",
                        closed.get("ok") and bool(sec) and sec["form"]["issuer"]["logo"].get("path") == str(not_image),
                        (closed, sec and sec["browsing"]))
        hook({"discard": True})

        # Dark EN screenshots of the same states.
        app.stdin("ui.settings", {"locale": "en", "theme": "dark"})
        hook({"open": True})
        settled(lambda s: s["open"] and s["form"], 5)
        capture("brands-editor-dark-en.png")
        hook({"browse": {"field": "issuer", "result": str(second)}})
        settled(lambda s: s["form"]["issuer"]["logo"].get("thumbnail"), 10)
        hook({"reveal": "logos"})
        capture("brands-browse-dark-en.png")
        hook({"discard": True})
        hook({"set": {"colors": {"text": "#9AD0F5"}}})
        settled(lambda s: s["preview"] and s["preview"].get("current") and not s["previewPending"], 15)
        hook({"reveal": "colors"})
        capture("brands-contrast-warning-dark-en.png")
        hook({"reveal": "preview"})
        capture("brands-preview-card-dark-en.png")
        hook({"reveal": "colors"})
        hook({"popup": "primary"})
        settled(lambda s: s["popup"] == "primary", 5)
        capture("brands-color-popup-dark-en.png")
        hook({"popup": None})
        hook({"discard": True})
        hook({"select": "nautaz"})
        settled(lambda s: s["selected"] == "nautaz" and s["form"], 5)
        capture("brands-builtin-dark-en.png")
        hook({"select": "acme"})
        settled(lambda s: s["selected"] == "acme" and s["form"], 5)
        hook({"delete": True})
        capture("brands-delete-confirm-dark-en.png")
        hook({"confirmDelete": False})
        hook({"eyedropper": "surface"})
        capture("brands-eyedropper-bar-dark-en.png")
        hook({"eyedropper": "cancel"})
        app.stdin("ui.settings", {"locale": "es", "theme": "light"})

        reply = hook({"setDefault": "nautaz"})
        exported = cli("evidence", {"space": space, "action": "export", "format": "html"})
        report = (exported.get("result") or {}).get("report", {})
        r.check("B8 «Volver a Nautaz» resets the default; the next export uses the built-in brand",
                reply.get("ok") and reply["result"]["section"]["default"] == "nautaz"
                and report.get("brand", {}).get("id") == "nautaz", (reply.get("error"), report.get("brand")))
    finally:
        app.stop()
        server.shutdown()
        shutil.rmtree(work, ignore_errors=True)
    print(f"\n{r.passed} PASS / {r.failed} FAIL")
    return 0 if r.failed == 0 else 1


if __name__ == "__main__":
    sys.exit(main())
