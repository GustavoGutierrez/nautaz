#!/usr/bin/env python3
"""Spec 050 phase B E2E: the step viewer of the portable report (real CEF, headless, local
fixture, no network).

  V01 `evidence start {captureSnapshots:true}` keeps, after each mutating command, the visible
      text and the compact accessibility rows of the page; non-mutating steps keep none;
      `maxSnapshots` drops the rest and counts them; without the option nothing is kept.
  V02 the replay draws the frame before and after the selected event.
  V03 step tabs «Page» / «Network» / «Console» with the content of the step (the password
      echoed by the page shows as [redacted]; the request and the console error of the click),
      and each empty tab says why (no captureSnapshots, no request, no console error).
  V04 ← / → move between steps, `#paso-N` opens the report on a step, one hashed script; the
      ZIP opens from file:// in headless Chrome with the hash and no CSP violation.
  V05 a typed password and a plan secret are in no output (timeline, report en/es, ZIP),
      raw, URL-encoded, JSON-escaped or base64; the share profile hides the uploaded file name
      the page shows.
  D3  the «Repeatable case» section shows the .spec.ts with a Copy button.
  Shots (--shots DIR): replay light/dark, en/es, 420 px; network tab; case with the .spec.ts.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s3_viewer050.py $PWD/target/debug/nautaz [--shots DIR]
"""
import argparse
import http.server
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import zipfile

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from e2e_s3_canopy import App, Results, result  # noqa: E402
from e2e_s3_report044 import leaks  # noqa: E402
from e2e_s3_replay044b import find_ref, replay_position, serve_dir  # noqa: E402

PASSWORD = "Pw-Viewer-5531!"
TOKEN = "TokViewer-7720x"
FILE_STEM = "nomina-confidencial-0099"
SECRETS = [PASSWORD, TOKEN]

PAGE = """<!doctype html><html lang="en"><head><meta charset="utf-8"><title>Viewer fixture</title>
<style>body{font:16px/1.5 sans-serif;margin:24px}label{display:block;margin:8px 0}</style></head>
<body><h1>Sign in</h1>
<form onsubmit="return false">
<label>Email <input name="email" type="email"></label>
<label>Password <input name="password" type="password"></label>
<label>Access code <input name="code" type="text"></label>
<label>Attachment <input name="doc" type="file" onchange="att.textContent='Attached: '+this.files[0].name"></label>
<button type="button" id="go">Sign in</button>
</form>
<p id="att"></p><p id="out"></p>
<script>
document.getElementById('go').addEventListener('click', function () {
  var pw = document.querySelector('[name=password]').value;
  var code = document.querySelector('[name=code]').value;
  document.getElementById('out').textContent = 'Welcome back. Your password is ' + pw + ' and your code ' + code + '.';
  var copy = document.createElement('button');
  copy.textContent = 'Copy ' + code;
  document.body.appendChild(copy);
  fetch('/api/login?attempt=1').then(function (r) { return r.text(); });
  console.error('login warning: slow backend');
});
</script></body></html>"""


def start_fixture():
    class Handler(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            body, kind = (PAGE.encode(), "text/html; charset=utf-8")
            if self.path.startswith("/api/"):
                body, kind = (b'{"ok":true}', "application/json")
            elif self.path != "/app":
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
    return server, f"http://127.0.0.1:{server.server_address[1]}"


def load(app, space, url):
    app.call("navigate", {"space": space, "url": url})
    app.call("wait", {"space": space, "condition": {"kind": "load"}, "timeoutMs": 30000}, timeout=40)


def record(app, base):
    """The main session: every kind of step, a typed password and a plan secret."""
    space = app.call("space.create", {"viewport": {"width": 1024, "height": 720}})["space"]
    start = app.call("evidence", {"space": space, "action": "start", "captureFrames": True,
                                  "captureSnapshots": True})
    seqs = {}
    load(app, space, f"{base}/app")
    app.call("fill", {"space": space, "ref": find_ref(app, space, "input[name=email]"), "text": "qa@example.test"})
    app.call("fill", {"space": space, "ref": find_ref(app, space, "input[type=password]"), "text": PASSWORD})
    code_ref = find_ref(app, space, "input[name=code]")
    app.call("plan", {"space": space, "variables": {"apiToken": TOKEN},
                      "steps": [{"op": "fill", "ref": code_ref, "text": "${apiToken}"}]}, timeout=60)
    app.call("upload", {"space": space, "files": [f"{FILE_STEM}.pdf"]})
    app.call("click", {"space": space, "ref": find_ref(app, space, "input[name=doc]")})
    time.sleep(0.5)
    app.call("click", {"space": space, "locator": {"role": "button", "name": "Sign in"}})
    time.sleep(0.6)
    app.call("expect", {"space": space, "assert": {"kind": "text", "text": "Welcome back"}, "timeoutMs": 10000}, timeout=20)
    app.call("hover", {"space": space, "locator": {"role": "heading", "name": "Sign in"}})
    app.raw("expect", {"space": space, "assert": {"kind": "text", "text": "Order confirmed"}, "timeoutMs": 800}, timeout=20)
    app.call("evidence", {"space": space, "action": "stop"})
    return space, start, seqs


def short_session(app, base, **options):
    space = app.call("space.create", {"viewport": {"width": 800, "height": 600}})["space"]
    app.call("evidence", {"space": space, "action": "start", "captureFrames": True, **options})
    load(app, space, f"{base}/app")
    app.call("hover", {"space": space, "locator": {"role": "heading", "name": "Sign in"}})
    app.call("hover", {"space": space, "locator": {"role": "button", "name": "Sign in"}})
    app.call("evidence", {"space": space, "action": "stop"})
    return space


def open_report(app, url, width=1200, height=900, scheme=None):
    viewer = app.call("space.create", {"viewport": {"width": width, "height": height}})["space"]
    if scheme:
        app.call("emulation", {"space": viewer, "colorScheme": scheme})
    load(app, viewer, url)
    time.sleep(0.3)
    return viewer


def current_seq(app, viewer):
    dom = app.call("html", {"space": viewer, "selector": "#rp-events"}).get("html", "")
    found = re.search(r'<li id="rp-(\d+)"[^>]*class="[^"]*rp-current', dom) or \
        re.search(r'<li id="rp-(\d+)" class="[^"]*rp-current', dom)
    return int(found.group(1)) if found else None


def visible_text(app, viewer):
    return app.call("text", {"space": viewer, "maxChars": 100000}).get("text", "")


def shoot(app, url, out, scheme, width=1200, tab=None, selector="#replay"):
    height = 2150 if selector == "#case" or width < 600 else 1300
    viewer = open_report(app, url, width, height, scheme)
    ref = find_ref(app, viewer, selector)
    app.call("scrollTo", {"space": viewer, "ref": ref})
    if tab:
        # With the section in view the tab is below the sticky filter bar.
        app.call("click", {"space": viewer, "ref": find_ref(app, viewer, f"#rp-tab-{tab}")})
        app.call("scrollTo", {"space": viewer, "ref": ref})
    time.sleep(0.3)
    shot = app.call("screenshot", {"space": viewer, "mode": "element", "ref": ref}, timeout=90)
    shutil.copy(shot["path"], out)
    app.call("space.close", {"space": viewer})


def run(app, base, r, work, shots):
    space, start, _ = record(app, base)
    r.check("V01 evidence start echoes captureSnapshots in its config",
            start.get("config", {}).get("captureSnapshots") is True, start.get("config"))
    plain = app.call("evidence", {"space": space, "action": "export"}, timeout=120)
    timeline_path = pathlib.Path(plain["timeline"])
    timeline = json.loads(timeline_path.read_text())
    commands = [e for e in timeline["entries"] if e.get("kind") == "command"]
    by_op = {}
    for entry in commands:
        by_op.setdefault(entry["op"], []).append(entry)
    effectful = [e for e in commands if e.get("effects")]
    kept = [e for e in effectful if isinstance(e.get("snapshot"), dict) and "dropped" not in e["snapshot"]]
    r.check("V01 every mutating command kept a page snapshot", len(kept) == len(effectful) and kept,
            [(e["seq"], e["op"], e.get("snapshot", {}).get("dropped")) for e in effectful])
    r.check("V01 non-mutating steps (expect) keep none",
            all("snapshot" not in e for e in by_op.get("expect", [])), [e["seq"] for e in by_op.get("expect", [])])
    click = [e for e in by_op["click"] if "locator" in e.get("args", {})][-1]
    snap = click["snapshot"]
    names = [row.get("name") for row in snap.get("ax", [])]
    r.check("V01 the snapshot has the visible text, the URL/title and the controls (no values)",
            "Welcome back" in snap.get("text", "") and snap.get("title") == "Viewer fixture"
            and "Sign in" in names and all("value" not in row for row in snap["ax"]), snap)
    r.check("V01 the echoed password and plan secret are [redacted] in the snapshot",
            "Your password is [redacted] and your code [redacted]" in snap.get("text", "")
            and any(n == "Copy [redacted]" for n in names), snap.get("text"))
    counts = timeline["counts"]
    r.check("V01 counts and limits in the timeline",
            counts.get("snapshots") == len(kept) and counts.get("droppedSnapshots") == 0
            and timeline["limits"].get("maxSnapshots") == 200 and timeline["limits"].get("maxSnapshotBytes"),
            (counts, timeline["limits"]))

    limited = short_session(app, base, captureSnapshots=True, maxSnapshots=1)
    status = app.call("evidence", {"space": limited, "action": "status"})
    limited_doc = json.loads(pathlib.Path(app.call("evidence", {"space": limited, "action": "export"},
                                                    timeout=120)["timeline"]).read_text())
    dropped = [e.get("snapshot") for e in limited_doc["entries"] if e.get("kind") == "command" and e.get("effects")]
    r.check("V01 maxSnapshots:1 keeps one and counts the rest with the reason",
            status["counts"]["snapshots"] == 1 and status["counts"]["droppedSnapshots"] == 2
            and status["counts"]["snapshotDropReasons"].get("maxSnapshots") == 2
            and dropped[1:] == [{"dropped": "maxSnapshots"}] * 2 and status.get("truncated") is True,
            (status["counts"], dropped))
    bad = app.raw("evidence", {"space": limited, "action": "start", "maxSnapshots": 201})
    r.check("V01 maxSnapshots over 200 is INVALID_ARGUMENT", (bad.get("error") or {}).get("code") == "INVALID_ARGUMENT", bad)
    off = short_session(app, base)
    off_doc = json.loads(pathlib.Path(app.call("evidence", {"space": off, "action": "export"},
                                               timeout=120)["timeline"]).read_text())
    r.check("V01 without captureSnapshots nothing is kept",
            not any("snapshot" in e for e in off_doc["entries"]) and off_doc["config"]["captureSnapshots"] is False,
            off_doc["config"])

    # --- report (en/es) ---------------------------------------------------------------------------
    exported = {}
    for locale in ["en", "es"]:
        exported[locale] = result(app.raw("evidence", {"space": space, "action": "export", "format": "html",
                                                        "locale": locale}, timeout=120))["report"]
        own = pathlib.Path(exported[locale]["path"]).with_name(f"report-{locale}.html")
        shutil.copy(exported[locale]["path"], own)
        exported[locale]["path"] = str(own)
    html = pathlib.Path(exported["en"]["path"]).read_text()
    click_seq = click["seq"]
    hover_seq = by_op["hover"][-1]["seq"]
    expect_seq = by_op["expect"][0]["seq"]
    first_seq = commands[0]["seq"]
    r.check("V02 the replay draws the frame pair",
            'id="rp-before-img"' in html and 'id="rp-img"' in html and ">Before</div>" in html, exported["en"]["path"])
    item = re.search(rf'<li id="rp-{click_seq}"[^>]*>', html).group(0)
    r.check("V02 the click names its own frame and the one before it",
            re.search(r'data-frame="frame-\d+"', item) and re.search(r'data-before="frame-\d+"', item)
            and re.search(r'data-frame="([^"]+)"', item).group(1) != re.search(r'data-before="([^"]+)"', item).group(1),
            item)
    r.check("V04 every step has its #paso-N link",
            all(f'id="paso-{e["seq"]}" href="#paso-{e["seq"]}"' in html for e in commands), [e["seq"] for e in commands])
    r.check("V04 still one script, hashed in the CSP",
            html.count("<script") == 1 and "script-src &#39;sha256-" in html and "fetch(" not in html, "")
    r.check("D3 the case section has the .spec.ts and a Copy button",
            'id="case-spec"' in html and "@playwright/test" in html and 'data-copy="case-spec"' in html, "")
    r.check("V05 the share report hides the uploaded file name the page showed",
            FILE_STEM not in html and FILE_STEM in json.dumps(timeline), "")
    es_html = pathlib.Path(exported["es"]["path"]).read_text()
    r.check("V03 Spanish tabs and empty reasons",
            ">Página</button>" in es_html and ">Red</button>" in es_html and ">Consola</button>" in es_html
            and "Ninguna petición empezó durante este paso" in es_html, "")

    report_dir = pathlib.Path(exported["en"]["path"]).parent
    server, seen = serve_dir(report_dir)
    url = f"http://127.0.0.1:{server.server_address[1]}/report-en.html"
    viewer = open_report(app, f"{url}#paso-{click_seq}")
    r.check("V04 #paso-N opens the report on that step", current_seq(app, viewer) == click_seq,
            current_seq(app, viewer))
    text = visible_text(app, viewer)
    r.check("V03 «Page» shows the text and the controls of the step, secrets redacted",
            "Your password is [redacted]" in text and 'button "Sign in"' in text and PASSWORD not in text,
            text[text.find("Visible text"):][:400])
    app.call("click", {"space": viewer, "ref": find_ref(app, viewer, "#rp-tab-network")})
    text = visible_text(app, viewer)
    r.check("V03 «Network» lists the request the click started", "/api/login?attempt=1" in text,
            text[text.find("Network"):][:600])
    app.call("click", {"space": viewer, "ref": find_ref(app, viewer, "#rp-tab-console")})
    text = visible_text(app, viewer)
    r.check("V03 «Console» lists the error after the click", "login warning: slow backend" in text,
            text[text.find("Console"):][:600])
    def goto(seq, tab=None):
        # A full load per step (the query makes it one): the fragment picks the step.
        load(app, viewer, f"{url}?n={seq}#paso-{seq}")
        time.sleep(0.3)
        if tab:
            app.call("click", {"space": viewer, "ref": find_ref(app, viewer, f"#rp-tab-{tab}")})
        return visible_text(app, viewer)

    # Keyboard with the focus on the page: → goes to the next step (events in between are
    # skipped) and ← back.
    goto(click_seq)
    app.call("press", {"space": viewer, "key": "ArrowRight"})
    after_right = current_seq(app, viewer)
    app.call("press", {"space": viewer, "key": "ArrowLeft"})
    after_left = current_seq(app, viewer)
    steps_after = [e["seq"] for e in commands if e["seq"] > click_seq]
    r.check("V04 → and ← move between steps", after_right == steps_after[0] and after_left == click_seq,
            (click_seq, after_right, after_left))
    text = goto(expect_seq)
    r.check("V03 a non-mutating step shows the page the previous step left, with a note",
            re.search(r"The page as step #\d+ left it", text) is not None and "Welcome back" in text,
            text[text.find("Before"):][:600])
    text = goto(hover_seq, "network")
    r.check("V03 an empty «Network» says why", "No request started during or after this step." in text,
            text[text.find("Network"):][:600])
    text = goto(first_seq)
    r.check("V02 the first step has no frame before it", "No frame before this event." in text,
            text[text.find("Before"):][:300])
    console = app.call("console", {"space": viewer, "level": "error"})
    r.check("V04 no console error (CSP) while using the viewer", not console.get("messages"), console)
    r.check("V04 the report loads only itself", all(p.startswith("/report-en.html") or p == "/favicon.ico" for p in seen),
            seen)
    app.call("space.close", {"space": viewer})

    off_report = result(app.raw("evidence", {"space": off, "action": "export", "format": "html"}, timeout=120))["report"]
    off_html = pathlib.Path(off_report["path"]).read_text()
    r.check("V03 without captureSnapshots «Page» says how to get it",
            "start the evidence with captureSnapshots:true" in off_html and 'data-page="off"' in off_html, "")

    # --- ZIP from file:// --------------------------------------------------------------------------
    zipped = result(app.raw("evidence", {"space": space, "action": "export", "format": "zip"}, timeout=120))["report"]
    extract = work / "artifact"
    with zipfile.ZipFile(zipped["path"]) as z:
        z.extractall(extract)
    chrome = shutil.which("google-chrome") or shutil.which("chromium")
    if chrome:
        run_chrome = subprocess.run([chrome, "--headless=new", f"--user-data-dir={work / 'chrome-profile'}",
                                     "--no-first-run", "--disable-background-networking",
                                     "--disable-component-update", "--enable-logging=stderr", "--v=0",
                                     "--virtual-time-budget=3000", "--dump-dom",
                                     (extract / "index.html").as_uri() + f"#paso-{click_seq}"],
                                    capture_output=True, text=True, timeout=120)
        dom = run_chrome.stdout
        current = re.search(r'<li id="rp-(\d+)"[^>]*rp-current', dom)
        block = re.search(r'<div class="rp-block" data-key="%d">' % click_seq, dom)
        r.check("V04 file:// in headless Chrome: #paso-N selects the step and shows its page",
                current is not None and int(current.group(1)) == click_seq and block is not None,
                (current and current.group(1), dom[:200], run_chrome.stderr[-400:]))
        r.check("V04 file://: no CSP violation and no blocked resource",
                "Content Security Policy" not in run_chrome.stderr and "Refused to" not in run_chrome.stderr,
                run_chrome.stderr[-1200:])
    else:
        print("GAP V04 no google-chrome/chromium installed: file:// check skipped")

    # --- V05 secrets -------------------------------------------------------------------------------
    blobs = {"timeline": timeline_path.read_bytes(), "report-en": pathlib.Path(exported["en"]["path"]).read_bytes(),
             "report-es": pathlib.Path(exported["es"]["path"]).read_bytes(),
             "zip": pathlib.Path(zipped["path"]).read_bytes()}
    with zipfile.ZipFile(zipped["path"]) as z:
        for n in z.namelist():
            if not n.endswith(".png"):
                blobs["zip:" + n] = z.read(n)
    leaked = {k: leaks(v, SECRETS) for k, v in blobs.items()}
    r.check("V05 no typed password or plan secret in any output (raw/URL/JSON/base64)",
            not any(leaked.values()), {k: v for k, v in leaked.items() if v})

    # --- shots -------------------------------------------------------------------------------------
    if shots:
        for locale in ["en", "es"]:
            path = pathlib.Path(exported[locale]["path"])
            srv, _ = serve_dir(path.parent)
            page = f"http://127.0.0.1:{srv.server_address[1]}/{path.name}#paso-{click_seq}"
            for scheme in ["light", "dark"]:
                shoot(app, page, shots / f"viewer-{locale}-{scheme}.png", scheme)
            if locale == "es":
                shoot(app, page, shots / "viewer-es-420.png", "light", width=420)
                shoot(app, page, shots / "viewer-es-network.png", "dark", tab="network")
            else:
                shoot(app, page, shots / "viewer-en-console.png", "light", tab="console")
                shoot(app, page, shots / "case-en-light.png", "light", selector="#case")
            srv.shutdown()
    server.shutdown()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    parser.add_argument("--shots", help="folder for the viewer screenshots")
    args = parser.parse_args()
    binary = str(pathlib.Path(args.binary).resolve())
    work = pathlib.Path(tempfile.mkdtemp(prefix="nautaz-e2e-050b-"))
    shots = pathlib.Path(args.shots).resolve() if args.shots else None
    if shots:
        shots.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ)
    env["NAUTAZ_ARTIFACTS"] = str(work / "artifacts")
    env["NAUTAZ_CONFIG_DIR"] = str(work / "config")
    env["NAUTAZ_UPLOADS"] = str(work / "uploads")
    (work / "uploads").mkdir()
    (work / "uploads" / f"{FILE_STEM}.pdf").write_bytes(b"%PDF-1.4\n%viewer\n")
    env.setdefault("LD_LIBRARY_PATH", str(pathlib.Path(binary).parent))
    fixture, base = start_fixture()
    r = Results()
    app = App(binary, work, env)
    try:
        if not r.check("V00 headless daemon ready", app.wait_ready()):
            print((work / "nautaz.err").read_text()[-3000:])
            return 1
        run(app, base, r, work, shots)
    finally:
        app.stop()
        fixture.shutdown()
        if r.failed == 0:
            shutil.rmtree(work, ignore_errors=True)
        else:
            print(f"work kept: {work}")
    print(f"\n{r.passed} PASS / {r.failed} FAIL")
    return 0 if r.failed == 0 else 1


if __name__ == "__main__":
    sys.exit(main())
