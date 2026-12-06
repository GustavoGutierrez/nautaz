#!/usr/bin/env python3
"""Spec 031 E2E: Gherkin follow-up against a real daemon.

Starts a local fixture server and `nautaz serve` (headless without DISPLAY), then checks:
R1 declarative aliases (`--steps skills/nautaz-browser/assets/steps.nautaz.json`) in
--list-steps, --dry-run, suggest and a real run, plus precise INVALID_STEPS_FILE errors;
R2 `@shared-space` Rules (cookies shared inside the Rule, a clean space elsewhere, the
Background runs once); R3 `--step-timeout` (an element after 7 s, a text after 32 s that
needs two 30 s protocol slices, range errors); R4 `${secret_NAME}` in a `plan.run`
DocString from --secret and NAUTAZ_SECRET_<NAME>, never printed in stdout, stderr, JSON,
JUnit, NDJSON or the daemon logs; R5 `suggest` templates with a concrete role; R6 a
`contenteditable` field filled by its accessible name. Cucumber Messages of the alias run are
validated with `jsonschema` against the official 35.0.0 schemas.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s3_gherkin031.py $PWD/target/debug/nautaz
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

SECRET = "s3cr3t-031-clave"
PIN = "pin-031-9876"

LOGIN = """<!doctype html><meta charset="utf-8"><title>Login 031</title>
<h1>Acceso</h1>
<label>Usuario <input aria-label="Usuario" autocomplete="off"></label>
<label>Clave <input aria-label="Clave" type="password"></label>
<button type="button" id="go">Entrar</button>
<p id="out"></p>
<script>
document.getElementById('go').addEventListener('click', () => {
  const user = document.querySelector('[aria-label=Usuario]').value;
  const ok = document.querySelector('[aria-label=Clave]').value === %SECRET%;
  if (ok) document.cookie = 'session=' + encodeURIComponent(user) + '; path=/';
  document.getElementById('out').textContent = ok ? 'Bienvenido ' + user : 'Clave incorrecta';
});
</script>
""".replace("%SECRET%", json.dumps(SECRET))

SESSION = """<!doctype html><meta charset="utf-8"><title>Session 031</title>
<p id="s"></p>
<script>
const m = document.cookie.match(/(?:^|; )session=([^;]*)/);
document.getElementById('s').textContent = 'session=' + (m ? decodeURIComponent(m[1]) : 'none');
</script>
"""

SECRET_FORM = """<!doctype html><meta charset="utf-8"><title>Secret form 031</title>
<label>Clave <input aria-label="Clave" type="password"></label>
<label>PIN <input aria-label="PIN" type="password"></label>
<button type="button" id="send">Enviar</button>
<p id="out"></p>
<script>
document.getElementById('send').addEventListener('click', () => {
  const v = (n) => document.querySelector(`[aria-label="${n}"]`).value;
  document.getElementById('out').textContent =
    'clave=' + (v('Clave') === %SECRET% ? 'ok' : 'mal') + ' pin=' + (v('PIN') === %PIN% ? 'ok' : 'mal');
});
</script>
""".replace("%SECRET%", json.dumps(SECRET)).replace("%PIN%", json.dumps(PIN))

EDITABLE = """<!doctype html><meta charset="utf-8"><title>Editable 031</title>
<style>[contenteditable]{border:1px solid #888;min-height:2em;margin:8px 0;padding:4px}</style>
<h1>Notas</h1>
<div contenteditable aria-label="Comentario" id="c"></div>
<div contenteditable="true" title="Biografía" id="b"><p>Texto previo</p></div>
<p id="echo">Eco: </p>
<p id="bio"></p>
<script>
document.getElementById('c').addEventListener('input', (e) => {
  document.getElementById('echo').textContent = 'Eco: ' + e.target.innerText.trim();
});
document.getElementById('b').addEventListener('input', (e) => {
  document.getElementById('bio').textContent = 'Bio: ' + e.target.innerText.trim();
});
</script>
"""

LATE = """<!doctype html><meta charset="utf-8"><title>Late 031</title>
<div id="slot"></div><p id="t"></p>
<script>
setTimeout(() => {
  const b = document.createElement('button');
  b.type = 'button'; b.textContent = 'Tarde';
  b.addEventListener('click', () => { document.getElementById('t').append(' Tarde pulsado'); });
  document.getElementById('slot').append(b);
}, 7000);
setTimeout(() => { document.getElementById('t').append(' Muy tarde'); }, 32000);
</script>
"""

COOKIE_SET = """<!doctype html><meta charset="utf-8"><title>Cookie set</title>
<p>cookie set</p><script>document.cookie = 'r2=yes; path=/';</script>
"""
COOKIE_SHOW = """<!doctype html><meta charset="utf-8"><title>Cookie show</title>
<p id="c"></p><script>
document.getElementById('c').textContent = /(?:^|; )r2=yes/.test(document.cookie) ? 'cookie=yes' : 'cookie=none';
</script>
"""

HITS = {}

PAGES = {
    "/login": LOGIN,
    "/session": SESSION,
    "/secret-form": SECRET_FORM,
    "/editable": EDITABLE,
    "/late": LATE,
    "/cookie-set": COOKIE_SET,
    "/cookie-show": COOKIE_SHOW,
    "/bg": "<!doctype html><title>bg</title><p>background</p>",
}

SHARED = """Feature: Spec 031 shared space

  Background:
    Given a clean space of 1024 by 700

  @shared-space
  Rule: Shared
    Background:
      Given the fixture app at "/bg"

    Scenario: Set a cookie
      When I navigate to "/cookie-set"
      Then I see "cookie set"

    Scenario: The cookie is still there
      When I navigate to "/cookie-show"
      Then I see "cookie=yes"

  Rule: Separate
    Background:
      Given the fixture app at "/bg"

    Scenario: Set a cookie again
      When I navigate to "/cookie-set"
      Then I see "cookie set"

    Scenario: A clean space has no cookie
      When I navigate to "/cookie-show"
      Then I see "cookie=none"
"""

LATE_FEATURE = """Feature: Spec 031 step timeout
  Scenario: Late button
    Given a clean space of 1024 by 700
    And the fixture app at "/late"
    When I click the button "Tarde"
    Then I see "Tarde pulsado"
"""

VERY_LATE_FEATURE = """Feature: Spec 031 long step timeout
  Scenario: Very late text
    Given a clean space of 1024 by 700
    And the fixture app at "/late"
    Then I see "Muy tarde"
"""

PLAN_FAIL = """Feature: Spec 031 failing plan with secrets
  Scenario: Plan that fails on a secret text
    Given a clean space of 1024 by 700
    And the fixture app at "/secret-form"
    When I run the plan:
      ```json
      {"steps": [
        {"op": "expect", "assert": {"kind": "text", "text": "${secret_PIN} ${secret_PASSWORD}"}, "timeoutMs": 300}
      ]}
      ```
"""

EDITABLE_FEATURE = """Feature: Spec 031 contenteditable
  Scenario: Fill contenteditable fields by accessible name
    Given a clean space of 1024 by 700
    And the fixture app at "/editable"
    When I fill "Comentario" with "hola mundo"
    Then I see "Eco: hola mundo"
    And the field "Comentario" has value "hola mundo"
    When I fill "Biografía" with "Nueva bio"
    Then I see "Bio: Nueva bio"
    And I see 2 elements with role textbox
"""


class Fixture(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        path = self.path.split("?")[0]
        HITS[path] = HITS.get(path, 0) + 1
        page = PAGES.get(path)
        if page is None:
            self.send_response(404)
            self.end_headers()
            return
        body = page.encode()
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
    import jsonschema
    from referencing import Registry, Resource

    schemas = {}
    for path in sorted(root.glob("*.schema.json")):
        schemas[path.name] = json.loads(path.read_text())
    resources = [(s["$id"], Resource.from_contents(s)) for s in schemas.values()]
    registry = Registry().with_resources(resources)
    return jsonschema.Draft202012Validator(schemas["Envelope.schema.json"], registry=registry)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    args = parser.parse_args()

    binary = pathlib.Path(args.binary).resolve()
    root = pathlib.Path(__file__).resolve().parent.parent
    assets = root / "skills" / "nautaz-browser" / "assets"
    steps_file = assets / "steps.nautaz.json"
    schemas = root / "crates" / "nautaz-interfaces" / "tests" / "fixtures" / "cucumber-messages-35.0.0"
    session = pathlib.Path(f"/tmp/nautaz-e2e-gherkin031-{os.getpid()}")
    session.mkdir(mode=0o700)
    for sub in ("home", "tmp", "artifacts"):
        (session / sub).mkdir()
    socket_path = session / "nautaz.sock"
    print(f"session: {session}")

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Fixture)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    base = f"http://127.0.0.1:{server.server_port}"
    serve = None
    results = []
    outputs = []
    files = []

    def check(name, condition, detail=""):
        results.append((name, bool(condition)))
        print(("PASS " if condition else "FAIL ") + name + (f"  [{detail}]" if detail and not condition else ""))

    def env(pin=True):
        value = os.environ.copy()
        value["LD_LIBRARY_PATH"] = str(binary.parent) + (
            ":" + value["LD_LIBRARY_PATH"] if value.get("LD_LIBRARY_PATH") else ""
        )
        value["HOME"] = str(session / "home")
        value["TMPDIR"] = str(session / "tmp")
        value["XDG_CONFIG_HOME"] = str(session / "home" / ".config")
        value["XDG_CACHE_HOME"] = str(session / "home" / ".cache")
        value["NAUTAZ_ARTIFACTS"] = str(session / "artifacts")
        value.pop("NAUTAZ_SECRET_PASSWORD", None)
        if pin:
            value["NAUTAZ_SECRET_PIN"] = PIN
        else:
            value.pop("NAUTAZ_SECRET_PIN", None)
        return value

    def gherkin(*extra, socket=True, timeout=240):
        command = [str(binary), "gherkin", *extra]
        if socket:
            command += ["--socket", str(socket_path)]
        done = subprocess.run(command, capture_output=True, text=True, timeout=timeout, env=env())
        outputs.extend([done.stdout, done.stderr])
        return done

    def write(name, text):
        path = session / name
        path.write_text(text)
        return path

    def run(path, *extra, name):
        report = session / f"{name}.json"
        junit = session / f"{name}.xml"
        messages = session / f"{name}.ndjson"
        files.extend([report, junit, messages])
        done = gherkin(
            str(path), "--base-url", base, "--secret", f"PASSWORD={SECRET}",
            "--json-report", str(report), "--junit", str(junit), "--messages", str(messages), *extra,
        )
        value = json.loads(report.read_text()) if report.exists() else {}
        return done, value, messages

    def failures(value):
        return [
            (sc["name"], st["text"], st.get("error"))
            for sc in value.get("scenarios", []) for st in sc["steps"] if st["status"] != "passed"
        ]

    try:
        # --- Daemon-free modes ---
        listed = gherkin("--list-steps", "--steps", str(steps_file), socket=False)
        steps = json.loads(listed.stdout) if listed.returncode == 0 else {}
        aliases = [s for s in steps.get("steps", []) if s.get("alias")]
        check(
            "R1 --list-steps --steps lists the aliases with source and steps (no daemon)",
            listed.returncode == 0 and len(aliases) == 3
            and aliases[0]["id"] == "login.as" and aliases[0]["source"].endswith("steps.nautaz.json:7")
            and aliases[0]["params"] == ["string", "secret"] and len(aliases[0]["steps"]) == 5
            and len(steps["steps"]) == 65 + 3,
            listed.stdout[-300:] + listed.stderr[-300:],
        )
        demo = assets / "demo_aliases.feature"
        dry = gherkin(str(demo), "--dry-run", "--steps", str(steps_file), socket=False)
        dry_value = json.loads(dry.stdout) if dry.stdout.strip() else {}
        dry_steps = [s for sc in dry_value.get("scenarios", []) for s in sc["steps"]]
        alias_entry = next((s for s in dry_steps if s.get("id") == "login.as"), {})
        plan_entry = next((s for s in dry_steps if s.get("id") == "plan.run"), {})
        check(
            "R1 --dry-run resolves alias steps and shows the expanded steps",
            dry.returncode == 0 and dry_value.get("status") == "resolved"
            and alias_entry.get("alias", {}).get("steps", [None])[1] == 'I fill "Usuario" with "ana"',
            dry.stdout[-400:] + dry.stderr[-300:],
        )
        check(
            "R4 --dry-run lists the plan's secret names, never values",
            plan_entry.get("secrets") == ["PASSWORD", "PIN"] and SECRET not in dry.stdout and PIN not in dry.stdout,
            plan_entry,
        )
        no_steps = gherkin(str(demo), "--dry-run", socket=False)
        check(
            "R1 without --steps the alias phrase is UNKNOWN_STEP with suggestions",
            no_steps.returncode == 1 and "UNKNOWN_STEP" in no_steps.stdout,
            no_steps.stdout[-300:],
        )
        bad_steps = write("bad.steps.json", json.dumps({
            "schema": "nautaz.steps/v1",
            "steps": [
                {"id": "ok", "expression": "I do the thing", "steps": ["I see \"thing\""]},
                {"id": "typing", "expression": "I type {string}", "steps": ["I see {1}"]},
            ],
        }, indent=2))
        bad = gherkin("--list-steps", "--steps", str(bad_steps), socket=False)
        check(
            "R1 an alias overlapping a built-in step fails with INVALID_STEPS_FILE file:line",
            bad.returncode == 2 and "INVALID_STEPS_FILE" in bad.stderr
            and f"{bad_steps}:13: alias \"typing\" overlaps" in bad.stderr,
            bad.stderr[-300:],
        )
        nested = write("nested.steps.json", json.dumps({
            "schema": "nautaz.steps/v1",
            "steps": [
                {"id": "a", "expression": "I do a", "steps": ["I see \"a\""]},
                {"id": "b", "expression": "I do b", "steps": ["I do a"]},
            ],
        }, indent=2))
        nested_run = gherkin(str(demo), "--dry-run", "--steps", str(nested), socket=False)
        check(
            "R1 an alias calling an alias is rejected (one level)",
            nested_run.returncode == 2 and "calls the alias \"a\"" in nested_run.stderr,
            nested_run.stderr[-300:],
        )
        suggested = gherkin("suggest", "--steps", str(steps_file), 'I log in as "ana" with secret', socket=False)
        suggestion = json.loads(suggested.stdout or "{}")
        check(
            "R1 suggest includes aliases",
            suggested.returncode == 0 and suggestion["suggestions"][0]["id"] == "login.as"
            and suggestion["suggestions"][0]["template"] == 'I log in as "ana" with secret {secret}',
            suggested.stdout[-300:],
        )
        role = gherkin("suggest", 'I clik the link "Ayuda"', socket=False)
        role_value = json.loads(role.stdout or "{}")
        first = role_value.get("suggestions", [{}])[0]
        check(
            "R5 suggest fills {role} with the role named in the step, deterministically",
            role.returncode == 0 and first.get("id") == "click.role"
            and first.get("template") == 'I click the link "Ayuda"'
            and gherkin("suggest", 'I clik the link "Ayuda"', socket=False).stdout == role.stdout,
            role.stdout[-300:],
        )
        timeout_bad = gherkin(str(demo), "--dry-run", "--step-timeout", "999", socket=False)
        timeout_high = gherkin(str(demo), "--dry-run", "--step-timeout", "60001", socket=False)
        check(
            "R3 --step-timeout outside 1000..=60000 is INVALID_ARGUMENT (exit 2)",
            timeout_bad.returncode == 2 and timeout_high.returncode == 2
            and "1000..=60000" in timeout_bad.stderr,
            timeout_bad.stderr[-200:],
        )
        shared_path = write("shared.feature", SHARED)
        misplaced = write("misplaced.feature", "@shared-space\n" + SHARED)
        misplaced_run = gherkin(str(misplaced), "--dry-run", socket=False)
        check(
            "R2 @shared-space outside a Rule is INVALID_FEATURE",
            misplaced_run.returncode == 2 and "INVALID_FEATURE" in misplaced_run.stderr,
            misplaced_run.stderr[-200:],
        )

        with open(session / "serve.stdout", "wb") as stdout, open(session / "serve.stderr", "wb") as stderr:
            serve = subprocess.Popen(
                [str(binary), "serve", "--socket", str(socket_path), "--profile", str(session / "profile")],
                stdin=subprocess.DEVNULL, stdout=stdout, stderr=stderr, env=env(),
            )
        assert wait_until(lambda: socket_path.exists(), 30), "serve socket timeout"

        # --- R1 + R2 + R4 + R6: the documented example, end to end ---
        demo_run, demo_value, demo_messages = run(
            demo, "--steps", str(steps_file), "--step-timeout", "9000", name="demo"
        )
        by_name = {sc["name"]: sc for sc in demo_value.get("scenarios", [])}
        check(
            "R1/R2/R4/R6 demo_aliases.feature passes with --steps (4 scenarios)",
            demo_run.returncode == 0 and demo_value.get("status") == "passed" and len(by_name) == 4,
            f"exit {demo_run.returncode} {failures(demo_value)[:3]} {demo_run.stderr[-300:]}",
        )
        session_scenario = by_name.get("The same space keeps the session cookie", {})
        check(
            "R2 the second scenario of the shared Rule sees the login cookie, without a Background",
            session_scenario.get("status") == "passed"
            and [st["text"] for st in session_scenario.get("steps", [])][0] == 'I navigate to "/session"',
            session_scenario,
        )
        alias_step = next(
            (st for sc in demo_value.get("scenarios", []) for st in sc["steps"]
             if st["text"] == 'I log in as "ana" with secret PASSWORD'), {},
        )
        check(
            "R1 the alias step reports its definition",
            alias_step.get("status") == "passed" and alias_step.get("definition") == "login.as/en",
            alias_step,
        )
        envelopes = [json.loads(line) for line in demo_messages.read_text().splitlines()] if demo_messages.exists() else []
        try:
            validator = schema_validator(schemas)
            errors = [
                f"#{i} {e.message[:160]}" for i, envelope in enumerate(envelopes) for e in validator.iter_errors(envelope)
            ]
        except ImportError as error:
            errors = [f"jsonschema unavailable: {error}"]
        alias_defs = [
            e["stepDefinition"] for e in envelopes
            if "stepDefinition" in e and e["stepDefinition"]["id"].startswith("login.as/")
        ]
        check(
            "R1 NDJSON valid (Messages 35.0.0) with alias step definitions pointing at the steps file",
            envelopes and not errors and len(alias_defs) == 2
            and alias_defs[0]["sourceReference"]["uri"] == str(steps_file)
            and alias_defs[0]["sourceReference"]["location"]["line"] == 7
            and envelopes[-1]["testRunFinished"]["success"] is True,
            errors[:3] or alias_defs[:1],
        )

        # --- R2: shared vs separate Rule, Background once ---
        HITS.clear()
        shared_run, shared_value, _ = run(shared_path, name="shared")
        check(
            "R2 shared Rule shares cookies; a normal Rule gets clean spaces",
            shared_run.returncode == 0 and shared_value.get("status") == "passed"
            and shared_value["summary"]["scenarios"] == 4,
            f"exit {shared_run.returncode} {failures(shared_value)[:3]} {shared_run.stderr[-300:]}",
        )
        check(
            "R2 the shared Rule's Background ran once (3 loads of /bg: 1 shared + 2 separate)",
            HITS.get("/bg") == 3,
            HITS,
        )

        # --- R3: step timeout ---
        late_path = write("late.feature", LATE_FEATURE)
        default_run, default_value, _ = run(late_path, name="late-default")
        late_click = next((st for sc in default_value.get("scenarios", []) for st in sc["steps"]
                           if st["text"] == 'I click the button "Tarde"'), {})
        check(
            "R3 default 5000 ms: an element after 7 s fails with ELEMENT_NOT_FOUND",
            default_run.returncode == 1 and late_click.get("code") == "ELEMENT_NOT_FOUND"
            and "within 5000 ms" in (late_click.get("error") or ""),
            late_click,
        )
        started = time.monotonic()
        long_run, long_value, _ = run(late_path, "--step-timeout", "9000", name="late-9000")
        check(
            "R3 --step-timeout 9000: the element after 7 s is clicked",
            long_run.returncode == 0 and long_value.get("status") == "passed",
            f"{failures(long_value)[:2]} {long_run.stderr[-200:]}",
        )
        very_late = write("very-late.feature", VERY_LATE_FEATURE)
        started = time.monotonic()
        very_run, very_value, _ = run(very_late, "--step-timeout", "40000", name="late-40000")
        elapsed = time.monotonic() - started
        check(
            "R3 --step-timeout 40000: a text after 32 s passes across two expect slices",
            very_run.returncode == 0 and very_value.get("status") == "passed" and elapsed > 30,
            f"{elapsed:.1f}s {failures(very_value)[:2]} {very_run.stderr[-200:]}",
        )

        # --- R4: a failing plan that carries both secrets in its assertion ---
        plan_fail = write("plan-fail.feature", PLAN_FAIL)
        fail_run, fail_value, fail_messages = run(plan_fail, name="plan-fail")
        plan_step = next((st for sc in fail_value.get("scenarios", []) for st in sc["steps"]
                          if st["text"] == "I run the plan:"), {})
        check(
            "R4 a failing plan with secrets reports PLAN_FAILED",
            fail_run.returncode == 1 and plan_step.get("code") == "PLAN_FAILED",
            plan_step,
        )
        missing = subprocess.run(
            [str(binary), "gherkin", str(plan_fail), "--base-url", base, "--socket", str(socket_path),
             "--secret", f"PASSWORD={SECRET}"],
            capture_output=True, text=True, timeout=120, env=env(pin=False),
        )
        outputs.extend([missing.stdout, missing.stderr])
        check(
            "R4 a plan secret that is not configured fails with SECRET_NOT_FOUND",
            missing.returncode == 1 and "SECRET_NOT_FOUND" in missing.stdout,
            missing.stdout[-300:],
        )

        # --- R6: contenteditable ---
        editable = write("editable.feature", EDITABLE_FEATURE)
        edit_run, edit_value, _ = run(editable, name="editable")
        check(
            "R6 contenteditable fields without role are filled by accessible name (aria-label, title)",
            edit_run.returncode == 0 and edit_value.get("status") == "passed",
            f"{failures(edit_value)[:3]} {edit_run.stderr[-200:]}",
        )

        logs = (session / "serve.stdout").read_text(errors="replace") + (session / "serve.stderr").read_text(
            errors="replace"
        )
        written = "".join(path.read_text(errors="replace") for path in files if path.exists())
        everything = logs + "".join(outputs) + written
        check(
            "R4 neither secret appears in stdout, stderr, JSON, JUnit, NDJSON or daemon logs",
            SECRET not in everything and PIN not in everything and "[redacted]" in written,
            [name for name, text in (("logs", logs), ("out", "".join(outputs)), ("files", written))
             if SECRET in text or PIN in text],
        )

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
        print("PASS spec 031 Gherkin")
        return 0
    print("FAIL spec 031 Gherkin")
    return 1


if __name__ == "__main__":
    sys.exit(main())
