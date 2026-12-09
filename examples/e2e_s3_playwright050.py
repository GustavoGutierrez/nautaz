#!/usr/bin/env python3
"""Spec 050 E2E (phase A): a session promoted to a `@playwright/test` file that runs with
`npx playwright test` against the CI fixture (real CEF, headless, local fixture, no network
for the browsers).

  W1  a session recorded on the CI fixture app (examples/ci/app.py): sign-in with an email and
      a password typed into fields, a hover (role+name of the element reached), a click by
      role+name, a wait by CSS selector only, a click by visible text, passing
      expects (text, URL, title) and a failing one.
  W2  `nautaz gherkin promote --format playwright|all`: `<name>.spec.ts` written, one test,
      only `@playwright/test` imported, secrets as NAUTAZ_SECRET_* variables listed in the
      header, the CSS-selector step (selectorOnly in Gherkin) exported as `page.locator`, no
      test.fixme in the green case; the same timeline gives the same bytes twice (P09) and
      the file matches the golden after normalising the port, the session and the step
      numbers (`--update-golden` rewrites it).
  W3  `tsc --noEmit` (strict) accepts the generated files (P01).
  W4  `npx playwright test` (pinned @playwright/test, installed in a temp dir outside the
      repository): the green case (`--until` the last passing step) passes; the default case
      (up to the failure) fails, and in the same assertion as `nautaz gherkin` on the same
      case (the `expect` of the failing step).
  W5  secrets: the typed email and password appear in no generated file or promote output
      (raw, URL-encoded, JSON-escaped, base64).

Node, npm and npx are needed for W3/W4; without them the script reports a GAP, not a pass.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s3_playwright050.py $PWD/target/debug/nautaz [--update-golden]
"""
import argparse
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from e2e_s3_canopy import App, Results  # noqa: E402
from e2e_s3_replay044b import find_ref, gherkin, start_fixture  # noqa: E402
from e2e_s3_report044 import leaks  # noqa: E402

ROOT = pathlib.Path(__file__).resolve().parent.parent
GOLDEN = ROOT / "examples/golden/playwright050-checkout.spec.ts"
EMAIL = "qa.playwright-5013@example.test"
PASSWORD = "Pw-Export-7741!"
SECRETS = [EMAIL, PASSWORD]
# Pinned: @playwright/test 1.65.2 uses the chromium/headless-shell 1255 builds.
PACKAGES = ["@playwright/test@1.65.2", "typescript@5.9.3", "@types/node@24.19.4"]
TSCONFIG = {"compilerOptions": {"strict": True, "noEmit": True, "target": "ES2022", "module": "ESNext",
                                "moduleResolution": "Bundler", "types": ["node"], "skipLibCheck": True},
            "include": ["tests/*.ts"]}


def record(app, base):
    """W1: the session the cases come from."""
    space = app.call("space.create", {"viewport": {"width": 1024, "height": 720}})["space"]
    app.call("evidence", {"space": space, "action": "start"})
    app.call("navigate", {"space": space, "url": f"{base}/login"})
    app.call("wait", {"space": space, "condition": {"kind": "load"}, "timeoutMs": 30000}, timeout=40)
    app.call("fill", {"space": space, "ref": find_ref(app, space, "input[name=email]"), "text": EMAIL})
    app.call("fill", {"space": space, "ref": find_ref(app, space, "input[type=password]"), "text": PASSWORD})
    app.call("hover", {"space": space, "locator": {"selector": "form#f button"}})
    app.call("click", {"space": space, "locator": {"role": "button", "name": "Sign in"}})
    app.call("expect", {"space": space, "assert": {"kind": "text", "text": "Welcome back"}, "timeoutMs": 10000}, timeout=20)
    app.call("expect", {"space": space, "assert": {"kind": "url", "url": "/cart", "match": "contains"}})
    app.call("wait", {"space": space, "condition": {"kind": "selector", "selector": "ul li"}, "timeoutMs": 10000},
             timeout=20)
    app.call("click", {"space": space, "locator": {"text": "Checkout"}})
    app.call("expect", {"space": space, "assert": {"kind": "title", "title": "Checkout", "match": "exact"},
                        "timeoutMs": 10000}, timeout=20)
    app.raw("expect", {"space": space, "assert": {"kind": "text", "text": "Order confirmed"}, "timeoutMs": 800},
            timeout=20)
    app.call("evidence", {"space": space, "action": "stop"})
    exported = app.call("evidence", {"space": space, "action": "export"}, timeout=120)
    app.call("space.close", {"space": space})
    return pathlib.Path(exported["timeline"])


def normalise(text, base, session):
    text = text.replace(base, "http://127.0.0.1:PORT").replace(session, "SESSION")
    return re.sub(r"#\d+", "#N", text)


def tool(cmd, cwd, env, timeout=600):
    out = subprocess.run(cmd, cwd=cwd, env=env, capture_output=True, text=True, timeout=timeout)
    return out.returncode, out.stdout, out.stderr


def marker_before(text, line):
    """The `// #N op` marker of the step a 1-based line of the spec belongs to."""
    lines = text.splitlines()[:line]
    for candidate in reversed(lines):
        found = re.match(r"\s*// #(\d+) (\w+)", candidate)
        if found:
            return int(found.group(1)), found.group(2)
    return None


def first_error(report):
    """(message, line) of the first failing result of a Playwright JSON report."""
    for suite in report.get("suites", []):
        stack = [suite]
        while stack:
            node = stack.pop()
            stack.extend(node.get("suites", []))
            for spec in node.get("specs", []):
                for test in spec.get("tests", []):
                    for res in test.get("results", []):
                        for err in res.get("errors", []):
                            loc = err.get("location") or {}
                            return err.get("message", ""), loc.get("line")
    return None, None


def run(app, base, r, work, binary, env, update_golden):
    timeline_path = record(app, base)
    timeline = json.loads(timeline_path.read_text())
    session = timeline["session"]
    commands = [e for e in timeline["entries"] if e.get("kind") == "command"]
    failed = [e["seq"] for e in commands if not e.get("ok")]
    last_ok = max(e["seq"] for e in commands if e.get("ok") and (not failed or e["seq"] < failed[0]))
    r.check("W1 session recorded with one failed expect at the end",
            len(failed) == 1 and failed[0] == commands[-1]["seq"], failed)

    # --- W2 promote ---------------------------------------------------------------------------
    green, red = work / "green", work / "red"
    rc, out, err = gherkin(binary, env, ["promote", str(timeline_path), "--base-url", base, "--until", str(last_ok),
                                         "--format", "all", "--name", "Checkout flow", "--out-dir", str(green)])
    summary = json.loads(out) if out.strip() else {}
    spec_green = green / "checkout-flow.spec.ts"
    r.check("W2 promote --format all writes the feature, the plan and <name>.spec.ts",
            rc == 0 and all((green / f).exists() for f in ["case.feature", "case.plan.json", "checkout-flow.spec.ts"]),
            (rc, out[-800:], err[-400:]))
    text = spec_green.read_text() if spec_green.exists() else ""
    imports = [line for line in text.splitlines() if line.startswith("import ")]
    r.check("W2 one test, importing only @playwright/test",
            imports == ["import { test, expect } from '@playwright/test';"] and text.count("\ntest(") == 1, imports)
    env_vars = summary.get("playwright", {}).get("env", [])
    header = "\n".join(line for line in text.splitlines() if line.startswith("//"))
    r.check("W2 secrets are NAUTAZ_SECRET_* variables listed in the header",
            len(env_vars) == 2 and all(v.startswith("NAUTAZ_SECRET_") and v in header and f"process.env.{v}" in text
                                       for v in env_vars), (env_vars, header))
    selector_only = [u["seq"] for u in summary.get("unsupported", []) if u.get("reason") == "selectorOnly"]
    r.check("W2 locators: role+name, visible text and the CSS selector (selectorOnly in Gherkin) exported",
            "page.getByRole('button', { name: 'Sign in', exact: true }).click();" in text
            and "page.getByText('Checkout').click();" in text
            and "await expect(page.locator('ul li').first()).toBeVisible({ timeout: 10000 });" in text
            and len(selector_only) >= 1
            and all(re.search(rf"// #{seq} \w+\n\s+await .*page\.locator\('ul li'\)", text) for seq in selector_only),
            (selector_only, text[text.find("test("):]))
    r.check("W2 expects: text, URL and title; relative goto under baseURL",
            "toContainText('Welcome back'" in text and r"toHaveURL(/\/cart/)" in text
            and "toHaveTitle('Checkout'" in text and "await page.goto('/login');" in text
            and "test.use({ baseURL: " in text, text)
    r.check("W2 green case has no test.fixme and lists no unsupported step",
            "test.fixme" not in text and summary.get("validation", {}).get("playwright", {}).get("fixme") is False
            and summary.get("playwright", {}).get("unsupported") == [], summary.get("playwright"))
    rc_red, out_red, err_red = gherkin(binary, env, ["promote", str(timeline_path), "--base-url", base,
                                                     "--format", "playwright", "--out-dir", str(red)])
    spec_red = red / "case.spec.ts"
    red_summary = json.loads(out_red) if out_red.strip() else {}
    r.check("W2 promote --format playwright writes only case.spec.ts",
            rc_red == 0 and spec_red.exists() and not (red / "case.feature").exists(), (rc_red, out_red[-600:], err_red))
    again = work / "again"
    gherkin(binary, env, ["promote", str(timeline_path), "--base-url", base, "--format", "playwright",
                          "--out-dir", str(again)])
    r.check("W2 P09: the same timeline gives the same bytes",
            spec_red.exists() and (again / "case.spec.ts").read_bytes() == spec_red.read_bytes())
    normal = normalise(text, base, session)
    if update_golden:
        GOLDEN.parent.mkdir(parents=True, exist_ok=True)
        GOLDEN.write_text(normal)
        print(f"golden written: {GOLDEN}")
    r.check("W2 P09: the green spec matches the golden (port, session and step numbers normalised)",
            GOLDEN.exists() and GOLDEN.read_text() == normal,
            "run with --update-golden after reviewing the diff" if GOLDEN.exists() else "no golden")

    # --- W5 secrets ---------------------------------------------------------------------------
    blobs = {"green.spec.ts": text.encode(), "red.spec.ts": spec_red.read_bytes() if spec_red.exists() else b"",
             "promote stdout": (out + out_red + err + err_red).encode()}
    for f in green.glob("*"):
        blobs[f"green/{f.name}"] = f.read_bytes()
    leaked = {k: leaks(v, SECRETS) for k, v in blobs.items()}
    r.check("W5 no typed email or password in the spec files or promote output (raw/URL/JSON/base64)",
            not any(leaked.values()), {k: v for k, v in leaked.items() if v})

    # --- W3/W4 TypeScript and Playwright -------------------------------------------------------
    npx, npm = shutil.which("npx"), shutil.which("npm")
    if not (npx and npm and shutil.which("node")):
        print("GAP W3/W4 node/npm/npx not installed: tsc and npx playwright test not run")
        return
    pw = work / "pw"
    (pw / "tests").mkdir(parents=True)
    (pw / "package.json").write_text(json.dumps({"name": "nautaz-e2e-050", "private": True}))
    (pw / "tsconfig.json").write_text(json.dumps(TSCONFIG))
    shutil.copy(spec_green, pw / "tests" / "green.spec.ts")
    shutil.copy(spec_red, pw / "tests" / "red.spec.ts")
    node_env = {k: v for k, v in env.items() if not k.startswith("NAUTAZ_")}
    rc, out, err = tool([npm, "install", "--no-audit", "--no-fund", "--save-exact", *PACKAGES], pw, node_env)
    if rc != 0:
        print(f"GAP W3/W4 npm install of {PACKAGES} failed: {err[-600:]}")
        return
    version = json.loads((pw / "node_modules/@playwright/test/package.json").read_text())["version"]
    r.check("W4 pinned @playwright/test installed outside the repository",
            version == "1.65.2" and ROOT not in pw.resolve().parents, (version, pw))
    rc, out, err = tool([npx, "--no-install", "tsc", "-p", "tsconfig.json"], pw, node_env)
    r.check("W3 tsc --noEmit (strict) accepts both generated files", rc == 0, (out + err)[-1500:])

    secret_env = dict(node_env)
    for var in env_vars:
        secret_env[var] = EMAIL if "MAIL" in var else PASSWORD
    report_green = pw / "green.json"
    secret_env["PLAYWRIGHT_JSON_OUTPUT_NAME"] = str(report_green)
    rc, out, err = tool([npx, "--no-install", "playwright", "test", "tests/green.spec.ts", "--reporter=json",
                         "--retries=0", "--workers=1"], pw, secret_env)
    stats = json.loads(report_green.read_text()).get("stats", {}) if report_green.exists() else {}
    r.check("W4 npx playwright test: the green case passes",
            rc == 0 and stats.get("expected") == 1 and stats.get("unexpected") == 0 and stats.get("skipped") == 0,
            (rc, stats, (out + err)[-1500:]))
    report_red = pw / "red.json"
    secret_env["PLAYWRIGHT_JSON_OUTPUT_NAME"] = str(report_red)
    rc_pw, out, err = tool([npx, "--no-install", "playwright", "test", "tests/red.spec.ts", "--reporter=json",
                            "--retries=0", "--workers=1"], pw, secret_env)
    report = json.loads(report_red.read_text()) if report_red.exists() else {}
    message, line = first_error(report)
    red_text = spec_red.read_text() if spec_red.exists() else ""
    at = marker_before(red_text, line) if line else None
    r.check("W4 npx playwright test: the default case fails on the expect of the failing step",
            rc_pw == 1 and report.get("stats", {}).get("unexpected") == 1 and at == (failed[0], "expect")
            and "Order confirmed" in (message or ""), (rc_pw, at, failed, (message or "")[:400]))

    # The same case in Nautaz: Gherkin fails on the same expect (044-B pattern).
    red_feature = work / "red-gherkin"
    gherkin(binary, env, ["promote", str(timeline_path), "--base-url", base, "--out-dir", str(red_feature)])
    secret_args = []
    for name in [s["name"] for s in red_summary.get("secrets", [])]:
        secret_args += ["--secret", f"{name}={EMAIL if 'MAIL' in name else PASSWORD}"]
    jreport = work / "red-gherkin.json"
    rc_g, out_g, err_g = gherkin(binary, env, [str(red_feature / "case.feature"), "--socket", str(app.sock),
                                               "--base-url", base, *secret_args, "--json-report", str(jreport)])
    steps = []
    if jreport.exists():
        for scenario in json.loads(jreport.read_text()).get("scenarios", []):
            steps += scenario.get("steps", [])
    failing = [s for s in steps if s.get("status") == "failed"]
    r.check("W4 nautaz gherkin fails the same case on the same assertion",
            rc_g == 1 and len(failing) == 1 and "Order confirmed" in failing[0].get("text", ""),
            (rc_g, failing, (out_g + err_g)[-600:]))
    blobs = {"playwright output": (out + err).encode()}
    for f in [report_green, report_red]:
        if f.exists():
            blobs[f.name] = f.read_bytes()
    leaked = {k: leaks(v, SECRETS) for k, v in blobs.items()}
    print("INFO secrets in Playwright's own reports (run-time output, not the file):",
          {k: v for k, v in leaked.items() if v} or "none")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    parser.add_argument("--update-golden", action="store_true")
    args = parser.parse_args()
    binary = str(pathlib.Path(args.binary).resolve())
    work = pathlib.Path(tempfile.mkdtemp(prefix="nautaz-e2e-050-"))
    env = dict(os.environ)
    env["NAUTAZ_ARTIFACTS"] = str(work / "artifacts")
    env["NAUTAZ_CONFIG_DIR"] = str(work / "config")
    env.setdefault("LD_LIBRARY_PATH", str(pathlib.Path(binary).parent))
    fixture, base = start_fixture(work)
    r = Results()
    app = App(binary, work, env)
    try:
        if not r.check("W0 headless daemon ready", app.wait_ready()):
            print((work / "nautaz.err").read_text()[-3000:])
            return 1
        run(app, base, r, work, binary, env, args.update_golden)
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
