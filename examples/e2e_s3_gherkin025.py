#!/usr/bin/env python3
"""Spec 025 E2E: deterministic Gherkin with Cucumber Expressions against a real daemon.

Starts a local fixture server and `nautaz serve` (headless without DISPLAY), then runs
`nautaz gherkin` on `examples/features/s025_vocabulary.feature` (EN) and
`s025_vocabulario.feature` (ES). Covers typed steps, role+name lookup with a late element
(800 ms) under DOM mutations, DataTable form fill (text and secret), DocString typing and an
embedded JSON plan, select/check/uncheck/hover/drag/upload, expect-based assertions, element
errors (not found / ambiguous with candidates), unknown step + suggest, --list-steps,
--dry-run without a daemon, argument errors and the Cucumber Messages NDJSON report
(validated with `jsonschema` against the official 35.0.0 schemas copied as test fixtures).
No secret value is printed.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s3_gherkin025.py $PWD/target/debug/nautaz
"""
import argparse
import http.server
import json
import os
import pathlib
import subprocess
import sys
import threading
import time

SECRET = "s3cr3t-025-value"

FORM = """<!doctype html><meta charset="utf-8"><title>Fixture 025</title>
<style>body{margin:20px;font:16px sans-serif}label{display:block;margin:8px 0}
#drag{display:inline-block;width:120px;height:40px;background:#9cf}
#done{display:inline-block;width:160px;height:60px;margin-left:80px;background:#cfc}
#submenu{display:none}</style>
<h1>Formulario 025</h1>
<p>Tick <span id="tick">0</span></p>
<label>Email <input aria-label="Email" autocomplete="off"></label>
<label>Nombre <input aria-label="Nombre" autocomplete="off"></label>
<label>Clave <input aria-label="Clave" type="password"></label>
<label>Ciudad <select aria-label="Ciudad"><option>Elegir</option><option>Madrid</option><option>Lisboa</option></select></label>
<label><input type="checkbox" id="terms"> Acepto los términos</label>
<label><input type="checkbox" id="news"> Boletín</label>
<button id="send" type="button">Enviar</button>
<p id="sent"></p>
<label>Notas <textarea aria-label="Notas"></textarea></label>
<p id="notes"></p>
<button id="menu" type="button" aria-label="Menú">Menú</button>
<p id="submenu">Submenú abierto</p>
<div>
  <div id="drag" role="button" aria-label="Tarea A">Tarea A</div>
  <div id="done" role="region" aria-label="Hecho">Hecho</div>
</div>
<p id="dropped"></p>
<label>Archivo <input type="file" aria-label="Archivo"></label>
<p id="uploaded"></p>
<table>
  <tr><th>Nombre</th><th>Edad</th><th>Ciudad</th></tr>
  <tr><td>Ana</td><td>42</td><td>Madrid</td></tr>
  <tr><td>Luis</td><td>37</td><td>Lisboa</td></tr>
</table>
<button type="button">Duplicado</button><button type="button">Duplicado</button>
<div id="late"></div>
<script>
const $ = (id) => document.getElementById(id);
let ticks = 0;
setInterval(() => { $('tick').textContent = String(++ticks); }, 50);
setTimeout(() => {
  const late = document.createElement('button');
  late.type = 'button';
  late.textContent = 'Más tarde';
  late.addEventListener('click', () => { $('late').append(' Más tarde pulsado'); });
  $('late').append(late);
}, 800);
$('send').addEventListener('click', () => {
  const v = (name) => document.querySelector(`[aria-label="${name}"]`).value;
  const clave = v('Clave') === %SECRET% ? 'ok' : 'mal';
  $('sent').textContent = `Enviado: ${v('Email')} / ${v('Ciudad')} / términos=${$('terms').checked}` +
    ` / boletín=${$('news').checked} / clave=${clave}`;
});
document.querySelector('textarea').addEventListener('input', (e) => {
  $('notes').textContent = e.target.value.split('\\n').join(' ');
});
$('menu').addEventListener('mouseenter', () => { $('submenu').style.display = 'block'; });
let dragging = false;
$('drag').addEventListener('mousedown', () => { dragging = true; });
document.addEventListener('mouseup', (e) => {
  if (dragging && $('done').contains(e.target)) $('dropped').textContent = 'Hecho: Tarea A';
  dragging = false;
});
document.querySelector('input[type=file]').addEventListener('change', (e) => {
  $('uploaded').textContent = 'Subido: ' + [...e.target.files].map((f) => f.name).join(',');
});
</script>
""".replace("%SECRET%", json.dumps(SECRET))

FAILING = """@fail
Feature: Spec 025 failures

  Scenario: Element not found
    Given a clean space of 1024 by 700
    And the fixture app at "/form"
    When I click the button "No existe"

  Scenario: Ambiguous element
    Given a clean space of 1024 by 700
    And the fixture app at "/form"
    When I click the button "Duplicado"

  Scenario: Failed assertion
    Given a clean space of 1024 by 700
    And the fixture app at "/form"
    Then the title is "Otra cosa"

  Scenario: Unknown step
    Given a clean space of 1024 by 700
    When I clik the buton "Entrar"
"""

ARG_ERRORS = """Feature: Argument errors
  Scenario: Bad arguments
    Given a clean space of 1024 by 700
    When I fill the form:
    And I see "x"
      \"\"\"
      not allowed
      \"\"\"
    And I wait 999999 ms
"""


class Fixture(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        body = FORM.encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_):
        pass


def wait_until(fn, timeout=20.0, interval=0.05):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if fn():
            return True
        time.sleep(interval)
    return False


def schema_validator(root):
    """jsonschema validator for Envelope with every sibling schema registered."""
    import jsonschema
    from referencing import Registry, Resource

    schemas = {}
    for path in sorted(root.glob("*.schema.json")):
        schemas[path.name] = json.loads(path.read_text())
    resources = [(s["$id"], Resource.from_contents(s)) for s in schemas.values()]
    registry = Registry().with_resources(resources)
    envelope = schemas["Envelope.schema.json"]
    return jsonschema.Draft202012Validator(envelope, registry=registry), jsonschema.__name__


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    args = parser.parse_args()

    binary = pathlib.Path(args.binary).resolve()
    root = pathlib.Path(__file__).resolve().parent.parent
    features = root / "examples" / "features"
    schemas = root / "crates" / "nautaz-interfaces" / "tests" / "fixtures" / "cucumber-messages-35.0.0"
    session = pathlib.Path(f"/tmp/nautaz-e2e-gherkin025-{os.getpid()}")
    session.mkdir(mode=0o700)
    for sub in ("home", "tmp", "artifacts", "uploads"):
        (session / sub).mkdir()
    (session / "uploads" / "cv.txt").write_text("curriculum\n")
    socket_path = session / "nautaz.sock"
    print(f"session: {session}")

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Fixture)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    base = f"http://127.0.0.1:{server.server_port}"
    serve = None
    results = []

    def check(name, condition, detail=""):
        results.append((name, bool(condition)))
        print(("PASS " if condition else "FAIL ") + name + (f"  [{detail}]" if detail and not condition else ""))

    def env():
        value = os.environ.copy()
        value["LD_LIBRARY_PATH"] = str(binary.parent) + (
            ":" + value["LD_LIBRARY_PATH"] if value.get("LD_LIBRARY_PATH") else ""
        )
        value["HOME"] = str(session / "home")
        value["TMPDIR"] = str(session / "tmp")
        value["XDG_CONFIG_HOME"] = str(session / "home" / ".config")
        value["XDG_CACHE_HOME"] = str(session / "home" / ".cache")
        value["NAUTAZ_ARTIFACTS"] = str(session / "artifacts")
        value["NAUTAZ_UPLOADS"] = str(session / "uploads")
        value.pop("NAUTAZ_SECRET_PASSWORD", None)
        return value

    def gherkin(*extra, socket=True, timeout=180):
        command = [str(binary), "gherkin", *extra]
        if socket:
            command += ["--socket", str(socket_path)]
        return subprocess.run(command, capture_output=True, text=True, timeout=timeout, env=env())

    def run_feature(path, *extra):
        return gherkin(
            str(path), "--base-url", base, "--secret", f"PASSWORD={SECRET}", *extra
        )

    outputs = []
    try:
        # Daemon-free modes first: they must work with no daemon at all.
        listed = gherkin("--list-steps", socket=False)
        steps = json.loads(listed.stdout) if listed.returncode == 0 else {}
        ids = {step["id"] for step in steps.get("steps", [])}
        check(
            "--list-steps lists typed EN/ES steps without a daemon",
            listed.returncode == 0
            and {"click.role", "form.fill", "plan.run", "expect.state", "drag", "upload"} <= ids
            and {s["lang"] for s in steps["steps"]} == {"en", "es"}
            and any(p["name"] == "role" for p in steps.get("parameterTypes", []))
            and "button" in steps.get("roles", []),
            listed.stderr[-300:],
        )
        dry = gherkin(
            str(features / "s025_vocabulary.feature"), "--dry-run", "--secret", f"PASSWORD={SECRET}",
            socket=False,
        )
        dry_value = json.loads(dry.stdout) if dry.stdout.strip() else {}
        all_steps = [s for sc in dry_value.get("scenarios", []) for s in sc["steps"]]
        check(
            "--dry-run resolves every EN step without a daemon",
            dry.returncode == 0 and dry_value.get("status") == "resolved"
            and all("id" in s for s in all_steps) and len(all_steps) > 30,
            dry.stdout[-300:] + dry.stderr[-300:],
        )
        dry_es = gherkin(str(features / "s025_vocabulario.feature"), "--dry-run", socket=False)
        check("--dry-run resolves every ES step", dry_es.returncode == 0, dry_es.stdout[-300:])
        arg_path = session / "args.feature"
        arg_path.write_text(ARG_ERRORS)
        dry_args = gherkin(str(arg_path), "--dry-run", socket=False)
        codes = [
            s.get("error", {}).get("code")
            for sc in json.loads(dry_args.stdout or "{}").get("scenarios", [])
            for s in sc["steps"]
        ]
        check(
            "--dry-run reports MISSING/UNEXPECTED_STEP_ARGUMENT and INVALID_STEP_PARAMETER",
            dry_args.returncode == 1
            and codes == [None, "MISSING_STEP_ARGUMENT", "UNEXPECTED_STEP_ARGUMENT", "INVALID_STEP_PARAMETER"],
            codes,
        )
        suggested = gherkin("suggest", 'I clik the buton "Entrar"', socket=False)
        suggestion = json.loads(suggested.stdout or "{}")
        check(
            "suggest returns the closest typed step deterministically",
            suggested.returncode == 0
            and suggestion.get("matches") == 0
            and suggestion["suggestions"][0]["id"] == "click.role"
            and len(suggestion["suggestions"]) == 3
            and gherkin("suggest", 'I clik the buton "Entrar"', socket=False).stdout == suggested.stdout,
            suggested.stdout[-300:],
        )

        with open(session / "serve.stdout", "wb") as stdout, open(session / "serve.stderr", "wb") as stderr:
            serve = subprocess.Popen(
                [str(binary), "serve", "--socket", str(socket_path), "--profile", str(session / "profile")],
                stdin=subprocess.DEVNULL, stdout=stdout, stderr=stderr, env=env(),
            )
        assert wait_until(lambda: socket_path.exists(), 30), "serve socket timeout"

        report = session / "en.json"
        messages = session / "en.ndjson"
        junit = session / "en.xml"
        started = time.monotonic()
        en = run_feature(
            features / "s025_vocabulary.feature",
            "--json-report", str(report), "--messages", str(messages), "--junit", str(junit),
        )
        elapsed = time.monotonic() - started
        outputs += [en.stdout, en.stderr]
        value = json.loads(report.read_text()) if report.exists() else {}
        failed = [
            (sc["name"], st["text"], st.get("error"))
            for sc in value.get("scenarios", [])
            for st in sc["steps"]
            if st["status"] != "passed"
        ]
        check(
            "EN feature: every scenario passes (typed steps, table, DocString, plan, mouse, upload, rows)",
            en.returncode == 0 and value.get("status") == "passed" and value["summary"]["scenarios"] == 5,
            f"exit {en.returncode} {failed[:3]} {en.stderr[-400:]}",
        )
        by_text = {
            st["text"]: st for sc in value.get("scenarios", []) for st in sc["steps"]
        }
        late = by_text.get('I wait for the button "Más tarde"', {})
        check(
            "late element (800 ms) is awaited by role+name, refs survive DOM mutations",
            late.get("status") == "passed" and late.get("definition") == "wait.element/en",
            late,
        )
        check(
            "JSON report carries the matched definition per step",
            by_text.get('I select "Madrid" in "Ciudad"', {}).get("definition") == "select/en",
            by_text.get('I select "Madrid" in "Ciudad"'),
        )
        check("EN run takes a sane time", elapsed < 150, f"{elapsed:.1f}s")

        envelopes = [json.loads(line) for line in messages.read_text().splitlines()] if messages.exists() else []
        try:
            validator, _ = schema_validator(schemas)
            errors = [
                f"#{index} {error.message[:160]}"
                for index, envelope in enumerate(envelopes)
                for error in validator.iter_errors(envelope)
            ]
        except ImportError as error:
            errors = [f"jsonschema unavailable: {error}"]
        kinds = [next(iter(envelope)) for envelope in envelopes]
        statuses = {
            e["testStepFinished"]["testStepResult"]["status"] for e in envelopes if "testStepFinished" in e
        }
        check(
            "--messages writes NDJSON valid against Cucumber Messages 35.0.0 (jsonschema)",
            envelopes and not errors and kinds[0] == "meta" and kinds[-1] == "testRunFinished"
            and envelopes[0]["meta"]["protocolVersion"] == "35.0.0"
            and kinds.count("pickle") == 5 and kinds.count("testCase") == 5 and statuses == {"PASSED"}
            and envelopes[-1]["testRunFinished"]["success"] is True,
            errors[:3] or kinds[:5],
        )
        check(
            "secret absent from NDJSON, JSON, JUnit and output",
            all(
                SECRET not in text
                for text in [messages.read_text(), report.read_text(), junit.read_text(), en.stdout, en.stderr]
            ),
        )

        es_report = session / "es.json"
        es = run_feature(features / "s025_vocabulario.feature", "--json-report", str(es_report))
        outputs += [es.stdout, es.stderr]
        es_value = json.loads(es_report.read_text()) if es_report.exists() else {}
        es_failed = [
            (st["text"], st.get("error")) for sc in es_value.get("scenarios", []) for st in sc["steps"]
            if st["status"] != "passed"
        ]
        check(
            "ES feature: same vocabulary in Spanish passes",
            es.returncode == 0 and es_value.get("status") == "passed",
            f"exit {es.returncode} {es_failed[:3]} {es.stderr[-300:]}",
        )

        fail_path = session / "fail.feature"
        fail_path.write_text(FAILING)
        fail_report = session / "fail.json"
        fail_messages = session / "fail.ndjson"
        bad = run_feature(fail_path, "--json-report", str(fail_report), "--messages", str(fail_messages))
        outputs += [bad.stdout, bad.stderr]
        fail_value = json.loads(fail_report.read_text()) if fail_report.exists() else {}
        last = {sc["name"]: sc["steps"][-1] for sc in fail_value.get("scenarios", [])}
        missing = last.get("Element not found", {})
        check(
            "ELEMENT_NOT_FOUND names the locator and lists candidates",
            missing.get("code") == "ELEMENT_NOT_FOUND"
            and "No existe" in (missing.get("error") or "")
            and isinstance((missing.get("details") or {}).get("candidates"), list),
            missing,
        )
        ambiguous = last.get("Ambiguous element", {})
        check(
            "AMBIGUOUS_ELEMENT lists both candidates",
            ambiguous.get("code") == "AMBIGUOUS_ELEMENT"
            and len((ambiguous.get("details") or {}).get("candidates", [])) == 2,
            ambiguous,
        )
        assertion = last.get("Failed assertion", {})
        check(
            "failed expect step reports EXPECT_FAILED with expected/actual",
            assertion.get("code") == "EXPECT_FAILED" and "Fixture 025" in json.dumps(assertion.get("details")),
            assertion,
        )
        unknown = last.get("Unknown step", {})
        check(
            "unknown step fails with UNKNOWN_STEP and the closest suggestion",
            bad.returncode == 1
            and unknown.get("code") == "UNKNOWN_STEP"
            and (unknown.get("details") or {}).get("suggestions", [{}])[0].get("id") == "click.role",
            unknown,
        )
        fail_envelopes = (
            [json.loads(line) for line in fail_messages.read_text().splitlines()] if fail_messages.exists() else []
        )
        fail_statuses = [
            e["testStepFinished"]["testStepResult"]["status"] for e in fail_envelopes if "testStepFinished" in e
        ]
        check(
            "NDJSON maps failures to FAILED/UNDEFINED with a suggestion envelope",
            "FAILED" in fail_statuses and "UNDEFINED" in fail_statuses
            and any("suggestion" in e for e in fail_envelopes)
            and fail_envelopes[-1]["testRunFinished"]["success"] is False,
            fail_statuses,
        )

        legacy = gherkin(
            str(features / "login.feature"), "--dry-run", "--tags", "~@skip", socket=False,
        )
        check("legacy login.feature still resolves", legacy.returncode == 0, legacy.stdout[-300:])
        for demo in ("demo.feature", "demo_es.feature"):
            path = root / "skills" / "nautaz-browser" / "assets" / demo
            demo_dry = gherkin(str(path), "--dry-run", "--tags", "~@skip", socket=False)
            check(f"legacy {demo} still resolves", demo_dry.returncode == 0, demo_dry.stdout[-300:])

        logs = (session / "serve.stdout").read_text(errors="replace") + (session / "serve.stderr").read_text(
            errors="replace"
        )
        check("secret absent from daemon logs and runner output", SECRET not in logs + "".join(outputs))

        shutdown = subprocess.run(
            [str(binary), "cli", "shutdown", "--socket", str(socket_path)],
            capture_output=True, text=True, timeout=30, env=env(),
        )
        check("daemon shutdown", shutdown.returncode == 0, shutdown.stderr[-200:])
        serve.wait(timeout=30)
        check("serve exits cleanly", serve.returncode == 0, serve.returncode)
        serve = None
    finally:
        if serve is not None:
            serve.terminate()
            try:
                serve.wait(timeout=10)
            except subprocess.TimeoutExpired:
                serve.kill()
        server.shutdown()
        server.server_close()

    passed = sum(1 for _, ok in results if ok)
    print(f"\n{passed}/{len(results)} checks passed")
    if passed == len(results):
        print("PASS spec 025 Gherkin")
        return 0
    print("FAIL spec 025 Gherkin")
    return 1


if __name__ == "__main__":
    sys.exit(main())
