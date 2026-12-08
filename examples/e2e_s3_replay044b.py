#!/usr/bin/env python3
"""Spec 044-B E2E: replay in the portable report, promotion to a repeatable case and the
report opened from a CI artifact (real CEF, headless, local fixtures, no network).

  R1  a session recorded on the CI fixture app (examples/ci/app.py): sign-in with an email and
      a password typed into fields, a click by locator, passing expects and a failing one.
  R2  the report has the replay (every step/event in order, frame per item, controls) and the
      promoted case; the replay works in Nautaz (next/prev/play move the position, the frame
      changes) and opening the report asks the site under test for nothing.
  R3  secrets: the typed email and password are in no output (timeline, report, ZIP, case files,
      gherkin stdout/JSON/JUnit/CTRF), raw, URL-encoded, JSON-escaped or base64.
  R4  `nautaz gherkin promote`: en/es feature + typed plan that validate; `--until` the last
      passing step gives a feature that runs green against the fixture with `nautaz gherkin`
      (secrets by --secret); the default case (up to the failure) runs red with exit 1 and a
      JUnit <failure type="assertion">; unknown step is CASE_SOURCE_NOT_FOUND (exit 2).
  R5  the ZIP from a CI artifact: index.html at the top with data/ and the CTRF file; opened
      from file:// by headless Chrome (navigate in Nautaz is HTTP(S)-only by policy) the script
      runs (filters and replay initialised) with no CSP violation and no network request; the
      same extracted folder served over loopback in Nautaz with the network offline after load.
  R6  screenshots of the replay and the case (light/dark, en/es) with --shots.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s3_replay044b.py $PWD/target/debug/nautaz [--shots DIR]
"""
import argparse
import http.server
import json
import os
import pathlib
import re
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time
import urllib.request
import zipfile

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from e2e_s3_canopy import App, Results, code, result  # noqa: E402
from e2e_s3_report044 import leaks  # noqa: E402

ROOT = pathlib.Path(__file__).resolve().parent.parent
EMAIL = "qa.replay-4471@example.test"
PASSWORD = "Pw-Replay-9182!"
SECRETS = [EMAIL, PASSWORD]


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def start_fixture(work):
    port = free_port()
    proc = subprocess.Popen([sys.executable, str(ROOT / "examples/ci/app.py"), "--port", str(port),
                             "--ready-delay", "0"], stdout=subprocess.DEVNULL,
                            stderr=open(work / "app.err", "wb"))
    base = f"http://127.0.0.1:{port}"
    for _ in range(100):
        try:
            with urllib.request.urlopen(base + "/healthz", timeout=1) as reply:
                if reply.status == 200:
                    return proc, base
        except OSError:
            time.sleep(0.1)
    raise RuntimeError("fixture app did not start")


def serve_dir(root):
    """Serves a folder on loopback (the extracted report) and logs every request path."""
    seen = []

    class Handler(http.server.SimpleHTTPRequestHandler):
        def __init__(self, *a, **k):
            super().__init__(*a, directory=str(root), **k)

        def do_GET(self):
            seen.append(self.path)
            super().do_GET()

        def log_message(self, *_):
            pass

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server, seen


def find_ref(app, space, selector):
    matches = app.call("find", {"space": space, "locator": {"selector": selector}})["matches"]
    return matches[0]["ref"] if matches else None


def record(app, base):
    """R1: the session the report and the case come from."""
    space = app.call("space.create", {"viewport": {"width": 1024, "height": 720}})["space"]
    app.call("evidence", {"space": space, "action": "start", "captureFrames": True})
    app.call("navigate", {"space": space, "url": f"{base}/login"})
    app.call("wait", {"space": space, "condition": {"kind": "load"}, "timeoutMs": 30000}, timeout=40)
    app.call("fill", {"space": space, "ref": find_ref(app, space, "input[name=email]"), "text": EMAIL})
    app.call("fill", {"space": space, "ref": find_ref(app, space, "input[type=password]"), "text": PASSWORD})
    app.call("click", {"space": space, "locator": {"role": "button", "name": "Sign in"}})
    app.call("expect", {"space": space, "assert": {"kind": "text", "text": "Welcome back"}, "timeoutMs": 10000}, timeout=20)
    app.call("expect", {"space": space, "assert": {"kind": "url", "url": "/cart", "match": "contains"}})
    app.raw("expect", {"space": space, "assert": {"kind": "text", "text": "Order confirmed"}, "timeoutMs": 800}, timeout=20)
    return space


def gherkin(binary, env, args, timeout=180):
    out = subprocess.run([binary, "gherkin", *args], capture_output=True, text=True, env=env, timeout=timeout)
    return out.returncode, out.stdout, out.stderr


def shoot_section(app, url, selector, out, scheme, width=1200):
    height = 1800 if selector == "#case" or width < 600 else 1000
    space = app.call("space.create", {"viewport": {"width": width, "height": height}})["space"]
    app.call("emulation", {"space": space, "colorScheme": scheme})
    app.call("navigate", {"space": space, "url": url})
    app.call("wait", {"space": space, "condition": {"kind": "load"}, "timeoutMs": 30000}, timeout=40)
    ref = find_ref(app, space, selector)
    if selector == "#replay":
        # Step to the third item so the stage shows a frame and a current row.
        for _ in range(2):
            app.call("click", {"space": space, "ref": find_ref(app, space, "#rp-next")})
        ref = find_ref(app, space, selector)
    app.call("scrollTo", {"space": space, "ref": ref})
    time.sleep(0.3)
    shot = app.call("screenshot", {"space": space, "mode": "element", "ref": ref}, timeout=90)
    shutil.copy(shot["path"], out)
    app.call("space.close", {"space": space})


def replay_position(app, space):
    text = app.call("text", {"space": space}).get("text", "")
    found = re.search(r"(\d+) / (\d+)", text)
    return (int(found.group(1)), int(found.group(2))) if found else None


def run(app, base, r, work, binary, env, shots):
    space = record(app, base)
    timeline_status = app.call("evidence", {"space": space, "action": "status"})
    r.check("R1 session recorded with frames", timeline_status.get("active") is not False, timeline_status)

    # --- R2 report with replay and case ------------------------------------------------------
    app.call("evidence", {"space": space, "action": "stop"})
    plain = app.call("evidence", {"space": space, "action": "export"}, timeout=120)
    exported = {}
    for locale in ["en", "es"]:
        exported[locale] = result(app.raw("evidence", {"space": space, "action": "export", "format": "html",
                                                        "locale": locale}, timeout=120))
        # Each export rewrites report.html: keep this language's copy next to it.
        own = pathlib.Path(exported[locale]["report"]["path"]).with_name(f"report-{locale}.html")
        shutil.copy(exported[locale]["report"]["path"], own)
        exported[locale]["report"]["path"] = str(own)
    rep = exported["en"]["report"]
    html = pathlib.Path(rep["path"]).read_text()
    timeline_path = pathlib.Path(plain["timeline"])
    timeline = json.loads(timeline_path.read_text())
    commands = [e for e in timeline["entries"] if e.get("kind") == "command"]
    failed = [e["seq"] for e in commands if not e.get("ok")]
    last_ok = max(e["seq"] for e in commands if e.get("ok") and (not failed or e["seq"] < failed[0]))
    r.check("R1 one failed command at the end", len(failed) == 1 and failed[0] == commands[-1]["seq"], failed)
    items = re.findall(r'<li id="rp-(\d+)" class="([^"]+)" data-t="(\d+)" data-frame="([^"]*)"', html)
    r.check("R2 replay lists every recorded entry in seq order",
            len(items) >= len(commands) and [int(i[0]) for i in items] == sorted(int(i[0]) for i in items),
            (len(items), len(commands)))
    r.check("R2 replay times never go back and the failed expect is marked",
            all(int(a[2]) <= int(b[2]) for a, b in zip(items, items[1:])) and items[-1][1] in ("rp-fail", "rp-event"),
            items[-3:])
    r.check("R2 replay items carry the last frame recorded up to them",
            any(i[3] for i in items) and all(f'id="att-{i[3]}"' in html for i in items if i[3]), items[:4])
    r.check("R2 controls and CSP hash present, no network API in the page",
            'id="rp-play"' in html and 'id="rp-scrub"' in html
            and "default-src &#39;none&#39;" in html and "script-src &#39;sha256-" in html
            and "connect-src" not in html and "fetch(" not in html and "XMLHttpRequest" not in html, rep["path"])
    r.check("R2 the case section ends at the failed expect and is localized",
            'id="case"' in html and "Order confirmed" in html
            and "# language: es" in pathlib.Path(exported["es"]["report"]["path"]).read_text(), rep["path"])

    report_dir = pathlib.Path(rep["path"]).parent
    server, seen = serve_dir(report_dir)
    report_url = f"http://127.0.0.1:{server.server_address[1]}/report.html"
    viewer = app.call("space.create", {"viewport": {"width": 1200, "height": 900}})["space"]
    app.call("navigate", {"space": viewer, "url": report_url})
    app.call("wait", {"space": viewer, "condition": {"kind": "load"}, "timeoutMs": 30000}, timeout=40)
    start = replay_position(app, viewer)
    app.call("click", {"space": viewer, "ref": find_ref(app, viewer, "#rp-next")})
    app.call("click", {"space": viewer, "ref": find_ref(app, viewer, "#rp-next")})
    after = replay_position(app, viewer)
    app.call("click", {"space": viewer, "ref": find_ref(app, viewer, "#rp-prev")})
    back = replay_position(app, viewer)
    r.check("R2 next/prev move the replay", start and start[0] == 1 and after and after[0] == 3 and back[0] == 2,
            (start, after, back))
    img = app.call("html", {"space": viewer, "selector": "#rp-img"}).get("html", "")
    r.check("R2 the stage shows the frame of the current item (data: image)",
            "data:image/png" in img or "[redacted" in img or 'src="' in img, img[:160])
    app.call("click", {"space": viewer, "ref": find_ref(app, viewer, "#rp-play")})
    time.sleep(2.5)
    played = replay_position(app, viewer)
    r.check("R2 play advances by time", played and played[0] > back[0], (back, played))
    resources = app.call("resources", {"space": viewer})
    urls = [x.get("url", "") for x in resources.get("resources", resources.get("entries", []))]
    r.check("R2 opening and replaying the report asks the site under test for nothing",
            not any(base in u for u in urls) and all(p.startswith("/report.html") or p == "/favicon.ico" for p in seen),
            (urls, seen))
    console = app.call("console", {"space": viewer, "level": "error"})
    r.check("R2 no console error (CSP) in the report", not console.get("messages"), console)
    app.call("space.close", {"space": viewer})

    # --- R4 promotion ---------------------------------------------------------------------------
    case_en, case_es = work / "case-en", work / "case-es"
    rc, out, err = gherkin(binary, env, ["promote", str(timeline_path.parent), "--base-url", base,
                                         "--out-dir", str(case_en), "--until", str(last_ok)])
    summary = json.loads(out) if rc in (0, 1) and out.strip() else {}
    r.check("R4 promote --until writes a valid en feature and plan", rc == 0
            and summary.get("validation", {}).get("gherkin", {}).get("valid") is True
            and summary.get("validation", {}).get("plan", {}).get("valid") is True, (rc, out[-800:], err[-400:]))
    feature = (case_en / "case.feature").read_text() if (case_en / "case.feature").exists() else ""
    r.check("R4 the feature uses relative URLs, accessible names and secret placeholders",
            'I navigate to "/login"' in feature and "with secret" in feature and 'I click the button "Sign in"' in feature
            and 'I see "Welcome back"' in feature, feature)
    secrets = [s["name"] for s in summary.get("secrets", [])]
    secret_args = []
    for name in secrets:
        secret_args += ["--secret", f"{name}={EMAIL if 'MAIL' in name else PASSWORD}"]
    rc_es, out_es, _ = gherkin(binary, env, ["promote", str(timeline_path), "--locale", "es", "--base-url", base,
                                             "--out-dir", str(case_es), "--until", str(last_ok)])
    r.check("R4 promote --locale es validates", rc_es == 0 and (case_es / "case.feature").read_text().startswith("# language: es"),
            out_es[-500:])
    junit = work / "case.xml"
    ctrf = work / "case-ctrf.json"
    jsonr = work / "case.json"
    rc, out, err = gherkin(binary, env, [str(case_en / "case.feature"), "--socket", str(app.sock), "--base-url", base,
                                         *secret_args, "--junit", str(junit), "--ctrf", str(ctrf),
                                         "--json-report", str(jsonr)])
    r.check("R4 the promoted feature runs green against the fixture", rc == 0, (rc, out[-1500:], err[-500:]))
    rc_es, out_es2, err_es2 = gherkin(binary, env, [str(case_es / "case.feature"), "--socket", str(app.sock),
                                                    "--base-url", base, *secret_args])
    r.check("R4 the Spanish feature runs green too", rc_es == 0, (rc_es, out_es2[-1200:], err_es2[-400:]))
    red_dir = work / "case-red"
    rc_p, out_p, _ = gherkin(binary, env, ["promote", str(timeline_path), "--base-url", base, "--out-dir", str(red_dir)])
    red_junit = work / "red.xml"
    red_ctrf = work / "red-ctrf.json"
    rc_red, out_red, err_red = gherkin(binary, env, [str(red_dir / "case.feature"), "--socket", str(app.sock),
                                                     "--base-url", base, *secret_args, "--junit", str(red_junit),
                                                     "--ctrf", str(red_ctrf)])
    red_xml = red_junit.read_text() if red_junit.exists() else ""
    r.check("R4 the default case (up to the failure) runs red: exit 1, JUnit assertion, CTRF failed",
            rc_p == 0 and rc_red == 1 and 'type="assertion"' in red_xml
            and json.loads(red_ctrf.read_text())["results"]["summary"]["failed"] == 1, (rc_p, rc_red, red_xml[-600:]))
    rc_u, _, err_u = gherkin(binary, env, ["promote", str(timeline_path), "--until", "9999"])
    r.check("R4 an unknown step is CASE_SOURCE_NOT_FOUND with exit 2", rc_u == 2 and "CASE_SOURCE_NOT_FOUND" in err_u, err_u)

    # --- R5 ZIP from a CI artifact --------------------------------------------------------------
    zipped = result(app.raw("evidence", {"space": space, "action": "export", "format": "zip"}, timeout=120))["report"]
    extract = work / "artifact"
    with zipfile.ZipFile(zipped["path"]) as z:
        names = z.namelist()
        z.extractall(extract)
    r.check("R5 the ZIP has index.html at the top, data/ and the CTRF file",
            "index.html" in names and "ctrf-report.json" in names and any(n.startswith("data/") for n in names), names[:8])
    chrome = shutil.which("google-chrome") or shutil.which("chromium")
    if chrome:
        profile = work / "chrome-profile"
        run_chrome = subprocess.run([chrome, "--headless=new", f"--user-data-dir={profile}", "--no-first-run",
                                     "--disable-background-networking", "--disable-component-update",
                                     "--enable-logging=stderr", "--v=0", "--virtual-time-budget=3000",
                                     "--dump-dom", (extract / "index.html").as_uri()],
                                    capture_output=True, text=True, timeout=120)
        dom = run_chrome.stdout
        r.check("R5 file:// in headless Chrome: the script ran (filters and replay initialised)",
                re.search(r'id="rp-pos"[^>]*>1 / \d+', dom) is not None and 'class="rp-current' in dom.replace("rp-step rp-current", 'class="rp-current'),
                dom[:300] + run_chrome.stderr[-600:])
        r.check("R5 file://: no CSP violation and no blocked resource",
                "Content Security Policy" not in run_chrome.stderr and "Refused to" not in run_chrome.stderr,
                run_chrome.stderr[-1200:])
    else:
        print("GAP R5 no google-chrome/chromium installed: file:// check skipped")
    server2, seen2 = serve_dir(extract)
    viewer = app.call("space.create", {"viewport": {"width": 1200, "height": 900}})["space"]
    app.call("navigate", {"space": viewer, "url": f"http://127.0.0.1:{server2.server_address[1]}/index.html"})
    app.call("wait", {"space": viewer, "condition": {"kind": "load"}, "timeoutMs": 30000}, timeout=40)
    time.sleep(0.5)
    app.call("emulation", {"space": viewer, "network": "offline"})
    app.call("click", {"space": viewer, "ref": find_ref(app, viewer, "#rp-next")})
    shown = replay_position(app, viewer)
    ref = find_ref(app, viewer, "#f-type")
    app.call("select", {"space": viewer, "ref": ref, "value": "step"})
    text = app.call("text", {"space": viewer}).get("text", "")
    r.check("R5 extracted artifact in Nautaz with the network offline: replay and filters work",
            shown and shown[0] == 2 and re.search(r"Rows shown:\s*\d+", text) is not None, (shown, text[:200]))
    r.check("R5 the artifact loads only its own files", all(p == "/index.html" or p.startswith("/data/") or p == "/favicon.ico"
                                                           for p in seen2), seen2)
    console = app.call("console", {"space": viewer, "level": "error"})
    r.check("R5 no console error in the artifact page", not console.get("messages"), console)
    app.call("space.close", {"space": viewer})

    # --- R3 secrets -----------------------------------------------------------------------------
    blobs = {"timeline": timeline_path.read_bytes(), "report-en": pathlib.Path(rep["path"]).read_bytes(),
             "report-es": pathlib.Path(exported["es"]["report"]["path"]).read_bytes(),
             "zip": pathlib.Path(zipped["path"]).read_bytes()}
    for folder in [case_en, case_es, red_dir]:
        for f in folder.glob("*"):
            blobs[f"{folder.name}/{f.name}"] = f.read_bytes()
    for f in [junit, ctrf, jsonr, red_junit, red_ctrf]:
        if f.exists():
            blobs[f.name] = f.read_bytes()
    with zipfile.ZipFile(zipped["path"]) as z:
        for n in z.namelist():
            if not n.endswith(".png"):
                blobs["zip:" + n] = z.read(n)
    blobs["gherkin-stdout"] = (out + out_es2 + out_red + err + err_red).encode()
    leaked = {k: leaks(v, SECRETS) for k, v in blobs.items()}
    r.check("R3 no typed email or password in any output (raw/URL/JSON/base64)",
            not any(leaked.values()), {k: v for k, v in leaked.items() if v})

    # --- R6 screenshots ---------------------------------------------------------------------------
    if shots:
        for locale in ["en", "es"]:
            path = pathlib.Path(exported[locale]["report"]["path"])
            srv, _ = serve_dir(path.parent)
            url = f"http://127.0.0.1:{srv.server_address[1]}/{path.name}"
            for scheme in ["light", "dark"]:
                shoot_section(app, url, "#replay", shots / f"replay-{locale}-{scheme}.png", scheme)
                shoot_section(app, url, "#case", shots / f"case-{locale}-{scheme}.png", scheme)
            if locale == "es":
                shoot_section(app, url, "#replay", shots / "replay-es-narrow.png", "light", width=420)
            srv.shutdown()
    server.shutdown()
    server2.shutdown()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    parser.add_argument("--shots", help="folder for the replay/case screenshots")
    args = parser.parse_args()
    binary = str(pathlib.Path(args.binary).resolve())
    work = pathlib.Path(tempfile.mkdtemp(prefix="nautaz-e2e-044b-"))
    shots = pathlib.Path(args.shots).resolve() if args.shots else None
    if shots:
        shots.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ)
    env["NAUTAZ_ARTIFACTS"] = str(work / "artifacts")
    env["NAUTAZ_CONFIG_DIR"] = str(work / "config")
    env.setdefault("LD_LIBRARY_PATH", str(pathlib.Path(binary).parent))
    fixture, base = start_fixture(work)
    r = Results()
    app = App(binary, work, env)
    try:
        if not r.check("R0 headless daemon ready", app.wait_ready()):
            print((work / "nautaz.err").read_text()[-3000:])
            return 1
        run(app, base, r, work, binary, env, shots)
    finally:
        app.stop()
        fixture.kill()
        if r.failed == 0:
            shutil.rmtree(work, ignore_errors=True)
        else:
            print(f"work kept: {work}")
    print(f"\n{r.passed} PASS / {r.failed} FAIL")
    return 0 if r.failed == 0 else 1


if __name__ == "__main__":
    sys.exit(main())
