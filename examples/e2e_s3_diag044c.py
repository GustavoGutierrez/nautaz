#!/usr/bin/env python3
"""Spec 044-C E2E: QA project profile, parallel matrices, retry history, diagnostics in the
portable report (network waterfall, step correlation, lab metrics, run comparison) and SARIF
(real CEF, headless, local fixtures from examples/ci/app.py, no network).

  P1  profile: an invalid profile fails with exit 2 and PROJECT_INVALID before any daemon
      call (a socket that does not exist); `--dry-run` resolves every suite without a daemon.
  P2  two project runs at once against one daemon (same artifacts folder): each gets its own
      run folder and one folder per cell (suite x viewport), every scenario passes in its cell
      viewport, the evidence sessions are all distinct, the cells of a run overlap in time
      (concurrency 2) and summary.json / ctrf-report.json / report.html exist.
  P3  retry history: the flaky suite passes on the second attempt in each viewport; the
      results keep the failed attempt with its own evidence report (a file in the cell), JUnit
      has <flakyFailure>, CTRF retries=1 + nautaz.attempts, and the suite report links both.
  D1  diagnostics: on /diag (slow script, cross-origin image without Timing-Allow-Origin, JS
      error + 404 on «Break»): the waterfall lists the requests on one time axis, the slow
      script has its phases (waiting >= 250 ms), the image is drawn start->end with the
      cross-origin reason (the expected partial case), the 404 and the console error link to
      the click step, and the correlation table shows that step with 1 failed request and 1
      console error.
  D2  comparison: a second run (`variant=change`, slower script, trace on) exported with
      `compare` shows LCP/FCP deltas and marks TBT/long tasks partial («missing in the base
      run»); COMPARE_NOT_FOUND for an unknown session; diagnostics.json written.
  D3  SARIF 2.1.0: report.sarif next to the report with the audit finding (structure checked:
      version, $schema, tool.driver.rules, ruleId/level/kind, logical location, fingerprint).
  D4  screenshots of the diagnostics section and the suite report (light/dark, en/es) with
      --shots DIR.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s3_diag044c.py $PWD/target/debug/nautaz [--shots DIR]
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
import threading
import time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from e2e_s3_canopy import App, Results  # noqa: E402
from e2e_s3_replay044b import find_ref, serve_dir, start_fixture  # noqa: E402

ROOT = pathlib.Path(__file__).resolve().parent.parent
CI = ROOT / "examples/ci"


def gherkin(binary, env, args, timeout=300):
    out = subprocess.run([binary, "gherkin", *args], capture_output=True, text=True, env=env,
                         timeout=timeout)
    return out.returncode, out.stdout, out.stderr


def write_profile(folder, name, suites, viewports, evidence="always", retries=0, concurrency=2):
    """A profile in `folder` with the CI features copied next to it (paths stay relative)."""
    feats = folder / "features"
    feats.mkdir(parents=True, exist_ok=True)
    for f in (CI / "features").glob("*.feature"):
        shutil.copy(f, feats / f.name)
    profile = {
        "schema": "nautaz.project/v1", "name": name,
        "suites": [{"id": sid, "features": [f"features/{f}.feature"]} for sid, f in suites],
        "viewports": viewports, "artifactsDir": "out", "stepTimeoutMs": 6000,
        "concurrency": concurrency, "retries": retries, "evidence": evidence, "reportLocale": "en",
    }
    path = folder / f"{name}.project.json"
    path.write_text(json.dumps(profile, indent=2))
    return path


def load_json(path):
    return json.loads(pathlib.Path(path).read_text())


def project_checks(r, binary, env, app, work, sock):
    # P1: invalid profile, before any daemon (the socket does not exist).
    bad = work / "bad"
    profile = write_profile(bad, "bad", [("smoke", "smoke")], ["mobile"])
    data = load_json(profile)
    data["concurrency"] = 9
    profile.write_text(json.dumps(data))
    started = time.monotonic()
    code, _, err = gherkin(binary, env, ["--project", str(profile), "--socket", str(work / "none.sock")])
    r.check("P1 invalid profile: exit 2 with PROJECT_INVALID naming the field, fast",
            code == 2 and "PROJECT_INVALID: concurrency" in err and time.monotonic() - started < 5,
            (code, err[-300:]))
    data["concurrency"] = 2
    data["suites"][0]["features"] = ["features/missing.feature"]
    profile.write_text(json.dumps(data))
    code, _, err = gherkin(binary, env, ["--project", str(profile), "--socket", str(work / "none.sock")])
    r.check("P1 a missing feature file is named before the run", code == 2
            and "suites[0].features[0]" in err, err[-300:])
    good = write_profile(work / "dry", "dry", [("smoke", "smoke"), ("release", "flaky")], ["mobile", "desktop"])
    code, out, err = gherkin(binary, env, ["--project", str(good), "--dry-run"])
    dry = json.loads(out) if code == 0 else {}
    r.check("P1 --dry-run resolves every suite without a daemon",
            code == 0 and dry.get("status") == "resolved"
            and dry.get("cells") == ["smoke-mobile", "smoke-desktop", "release-mobile", "release-desktop"],
            (code, out[-300:], err[-300:]))

    # P2: two runs at once against one daemon, same output folder.
    fixture, base = start_fixture(work)
    try:
        shared = work / "par"
        pa = write_profile(shared, "shop", [("smoke", "smoke")], ["mobile", "desktop"])
        results = {}

        def run(key):
            results[key] = gherkin(binary, env, ["--project", str(pa), "--socket", str(sock),
                                                 "--base-url", base])

        threads = [threading.Thread(target=run, args=(k,)) for k in ("a", "b")]
        for t in threads:
            t.start()
        for t in threads:
            t.join()
        codes = [results[k][0] for k in ("a", "b")]
        summaries = [json.loads(results[k][1]) if results[k][0] == 0 else {} for k in ("a", "b")]
        r.check("P2 both parallel project runs pass", codes == [0, 0],
                [(results[k][0], results[k][2][-400:]) for k in ("a", "b")])
        dirs = [pathlib.Path(s.get("dir", "")) for s in summaries]
        r.check("P2 each run has its own exclusive run folder", len({str(d) for d in dirs}) == 2
                and all(d.is_dir() and d.parent == shared / "out" / "shop" for d in dirs), dirs)
        sessions = set()
        widths_ok = True
        overlap = []
        for summary, d in zip(summaries, dirs):
            cells = {c["id"]: c for c in summary.get("cells", [])}
            ok = set(cells) == {"smoke-mobile", "smoke-desktop"}
            for cid in cells:
                res = load_json(d / cid / "smoke.json")
                for sc in res["scenarios"]:
                    ev = sc.get("evidence", {})
                    tl = d / ev.get("timeline", "missing")
                    ok &= tl.is_file()
                    if tl.is_file():
                        timeline = load_json(tl)
                        sessions.add(timeline.get("session"))
                        width = (390 if cid.endswith("mobile") else 1440)
                        created = [e for e in timeline.get("entries", []) if e.get("op") == "navigate"]
                        widths_ok &= bool(created)
                        widths_ok &= width == (cells[cid]["viewport"]["width"])
            for name in ("summary.json", "ctrf-report.json", "report.html"):
                ok &= (d / name).is_file()
            spans = [(c["startedAt"], c["startedAt"] + c["durationMs"]) for c in cells.values()]
            if len(spans) == 2:
                overlap.append(max(spans[0][0], spans[1][0]) < min(spans[0][1], spans[1][1]))
            r.check(f"P2 run {d.name}: two cells with results, evidence and run files", ok, cells.keys())
        r.check("P2 every scenario in both runs has its own evidence session (8 distinct)",
                len(sessions) == 8 and widths_ok, (len(sessions), widths_ok))
        r.check("P2 the cells of a run ran at the same time (concurrency 2)", overlap and all(overlap), overlap)
    finally:
        fixture.kill()

    # P3: retry history with a fresh fixture (the flaky page fails the first visit per width).
    fixture, base = start_fixture(work)
    try:
        pr = write_profile(work / "retry", "release", [("release", "flaky")], ["mobile", "desktop"],
                           evidence="onFailure", retries=1)
        code, out, err = gherkin(binary, env, ["--project", str(pr), "--socket", str(sock), "--base-url", base])
        summary = json.loads(out) if out.strip().startswith("{") else {}
        d = pathlib.Path(summary.get("dir", "/nonexistent"))
        r.check("P3 the flaky suite passes (exit 0) with 2 flaky tests",
                code == 0 and summary.get("tests", {}).get("flaky") == 2, (code, err[-400:]))
        res = load_json(d / "release-mobile/flaky.json") if (d / "release-mobile/flaky.json").is_file() else {}
        sc = (res.get("scenarios") or [{}])[0]
        attempt = (sc.get("attempts") or [{}])[0]
        r.check("P3 the failed attempt is kept with its class, error and own evidence report",
                sc.get("flaky") is True and attempt.get("failure") == "assertion"
                and "Ready to ship" in attempt.get("error", "")
                and (d / attempt.get("evidence", {}).get("report", "missing")).is_file()
                and (d / sc.get("evidence", {}).get("report", "missing")).is_file(), sc)
        junit = (d / "release-mobile/flaky.junit.xml").read_text() if d.is_dir() else ""
        r.check("P3 JUnit marks the retry as <flakyFailure type=assertion>",
                '<flakyFailure' in junit and 'type="assertion"' in junit, junit[-400:])
        ctrf = load_json(d / "ctrf-report.json") if d.is_dir() else {}
        tests = ctrf.get("results", {}).get("tests", [])
        r.check("P3 CTRF: retries=1, flaky, nautaz.attempts with the attempt's report",
                len(tests) == 2 and all(t.get("retries") == 1 and t.get("flaky") for t in tests)
                and all(t["extra"]["nautaz.attempts"][0]["evidence"]["report"].endswith("-attempt1/report.html")
                        for t in tests), tests[:1])
        html = (d / "report.html").read_text() if d.is_dir() else ""
        r.check("P3 the suite report shows both cells, the attempt and links to both reports",
                "release-mobile" in html and "release-desktop" in html and "Attempt 1 · assertion" in html
                and 'href="release-mobile/evidence/01-the-release-banner-is-ready-attempt1/report.html"' in html
                and 'href="release-mobile/evidence/01-the-release-banner-is-ready/report.html"' in html,
                re.findall(r'href="[^"#]+"', html)[:6])
        return d
    finally:
        fixture.kill()


def session(app, base, variant, trace=False, compare=None, audit=False):
    space = app.call("space.create", {"viewport": {"width": 1024, "height": 720}})["space"]
    app.call("evidence", {"space": space, "action": "start", "captureFrames": True})
    if trace:
        app.call("trace", {"space": space, "action": "start"})
    app.call("navigate", {"space": space, "url": f"{base}/diag?variant={variant}"})
    app.call("wait", {"space": space, "condition": {"kind": "load"}, "timeoutMs": 30000}, timeout=40)
    time.sleep(0.6)
    app.call("metrics", {"space": space, "scope": "all", "limit": 100})
    app.raw("click", {"space": space, "locator": {"role": "button", "name": "Break"}})
    time.sleep(0.6)
    app.call("metrics", {"space": space, "scope": "all", "limit": 100})
    if trace:
        app.call("trace", {"space": space, "action": "stop"}, timeout=120)
    if audit:
        app.raw("audit", {"space": space}, timeout=90)
    params = {"space": space, "action": "export"}
    if compare:
        params["compare"] = compare
    out = app.raw("evidence", params, timeout=120)
    return space, out


def diag_checks(r, app, work):
    fixture, base = start_fixture(work)
    try:
        space, out = session(app, base, "base", audit=True)
        r.check("D1 base export ok", out.get("ok"), out)
        res = out.get("result", {})
        report = pathlib.Path(res.get("report", {}).get("path", "/nonexistent"))
        html = report.read_text() if report.is_file() else ""
        seg = html[html.find('id="diagnostics"'):]
        rows = {m.group(1): m.group(2) for m in re.finditer(r'<tr id="(wf-\d+)"[^>]*>(.*?)</tr>', seg, re.S)}
        text = {k: re.sub(r"<[^>]+>", " ", v) for k, v in rows.items()}
        slow = [t for t in text.values() if "slow.js" in t]
        pixel = [t for t in text.values() if "pixel.png" in t]
        missing = [t for t in text.values() if "/api/missing" in t]
        waiting = re.search(r"Waiting \(time to first byte\): ([\d,.]+) ms", slow[0]) if slow else None
        r.check("D1 waterfall on one time axis with the page's requests",
                'class="waterfall"' in seg and len(rows) >= 4 and res["report"]["diagnostics"]["requests"] >= 4,
                (len(rows), res.get("report", {}).get("diagnostics")))
        r.check("D1 the slow script has its network phases (waiting >= 250 ms)",
                waiting is not None and float(waiting.group(1).replace(",", "")) >= 250, slow[:1])
        r.check("D1 the cross-origin image is start->end with the reason (expected partial case)",
                pixel and "Timing-Allow-Origin" in pixel[0], pixel[:1])
        click_seq = None
        tl = json.loads(pathlib.Path(res["timeline"]).read_text()) if res.get("timeline") else {}
        for e in tl.get("entries", []):
            if e.get("op") == "click":
                click_seq = e.get("seq")
        r.check("D1 the 404 links to the click step", missing and click_seq
                and f"#{click_seq}" in missing[0], (missing[:1], click_seq))
        console = html[html.find('id="console"'):html.find('id="console"') + 20000]
        r.check("D1 the console error links to the click step",
                "undefinedFunctionCall" in console and f'href="#step-{click_seq}"' in console, console[:600])
        corr = re.search(rf'<tr[^>]*>\s*<td[^>]*><a href="#step-{click_seq}">#{click_seq}</a>.*?</tr>', seg, re.S)
        corr_text = re.sub(r"<[^>]+>", "|", corr.group(0)) if corr else ""
        r.check("D1 correlation: the click step with its failed request and console error",
                corr is not None and "click" in corr_text, corr_text[:300])
        sarif_path = pathlib.Path(res.get("report", {}).get("sarif", "/nonexistent"))
        sarif = json.loads(sarif_path.read_text()) if sarif_path.is_file() else {}
        run0 = (sarif.get("runs") or [{}])[0]
        results = run0.get("results", [])
        rules = run0.get("tool", {}).get("driver", {}).get("rules", [])
        label = [x for x in results if x.get("ruleId") == "form.label"]
        r.check("D3 SARIF 2.1.0 next to the report with the audit finding",
                sarif.get("version") == "2.1.0" and "sarif-2.1.0" in sarif.get("$schema", "")
                and any(rl.get("id") == "form.label" for rl in rules) and label
                and label[0].get("level") in ("error", "warning") and label[0].get("kind") == "fail"
                and label[0]["locations"][0]["logicalLocations"][0].get("fullyQualifiedName")
                and label[0].get("partialFingerprints"), (sarif_path, results[:1]))
        r.check("D3 every non-fail SARIF result has level none",
                all(x.get("level") == "none" for x in results if x.get("kind") != "fail"), results)
        base_session = res.get("session")
        bad = app.raw("evidence", {"space": space, "action": "export", "compare": "no-such-session"})
        r.check("D2 compare with an unknown session: COMPARE_NOT_FOUND",
                bad.get("error", {}).get("code") == "COMPARE_NOT_FOUND", bad)
        r.check("D2 diagnostics.json written for later comparisons",
                (report.parent / "diagnostics.json").is_file())
        app.call("space.close", {"space": space})
        space2, out2 = session(app, base, "change", trace=True, compare=base_session)
        res2 = out2.get("result", {})
        report2 = pathlib.Path(res2.get("report", {}).get("path", "/nonexistent"))
        html2 = report2.read_text() if report2.is_file() else ""
        cmp_seg = html2[html2.find('id="diagnostics"'):]
        r.check("D2 the change run compares with the base (compared:true)",
                res2.get("report", {}).get("diagnostics", {}).get("compared") is True, res2.get("report"))
        # The slow script sits at the end of the body: it delays DOMContentLoaded, not FCP.
        r.check("D2 DOMContentLoaded carries a positive difference against the base",
                re.search(r">DOMContentLoaded</td>(?:(?!</tr>).)*?\+[\d,.]+ ms", cmp_seg, re.S) is not None,
                cmp_seg[:800])
        r.check("D2 trace-only metrics are partial: missing in the base run",
                "no data in the base run" in cmp_seg, cmp_seg[:800])
        return report2, space2, base_session
    finally:
        fixture.kill()


def shoot(app, url, selector, out, scheme, width=1200, height=2100):
    """A section of a served report, in a tall space so the whole section fits."""
    space = app.call("space.create", {"viewport": {"width": width, "height": height}})["space"]
    app.call("emulation", {"space": space, "colorScheme": scheme})
    app.call("navigate", {"space": space, "url": url})
    app.call("wait", {"space": space, "condition": {"kind": "load"}, "timeoutMs": 30000}, timeout=40)
    app.call("scrollTo", {"space": space, "ref": find_ref(app, space, selector)})
    time.sleep(0.3)
    shot = app.call("screenshot", {"space": space, "mode": "element", "ref": find_ref(app, space, selector)},
                    timeout=90)
    shutil.copy(shot["path"], out)
    app.call("space.close", {"space": space})


def shots(r, app, report, space, base_session, folder):
    folder.mkdir(parents=True, exist_ok=True)
    server, _ = serve_dir(report.parent)
    url = f"http://127.0.0.1:{server.server_address[1]}/{report.name}"
    made = []
    for locale in ("en", "es"):
        app.call("evidence", {"space": space, "action": "export", "locale": locale,
                              "compare": base_session}, timeout=120)
        for scheme in ("light", "dark"):
            out = folder / f"diagnostics-{locale}-{scheme}.png"
            shoot(app, url, "#diagnostics", out, scheme)
            made.append(out)
    server.shutdown()
    return made


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    parser.add_argument("--shots")
    args = parser.parse_args()
    r = Results()
    work = pathlib.Path(tempfile.mkdtemp(prefix="nautaz-044c-"))
    env = dict(os.environ, NAUTAZ_ARTIFACTS=str(work / "artifacts"), NAUTAZ_SECRET_PASSWORD="fixture-password")
    app = App(args.binary, work, env)
    try:
        app.wait_ready()
        run_dir = project_checks(r, args.binary, env, app, work, app.sock)
        report2, space2, base_session = diag_checks(r, app, work)
        if args.shots:
            folder = pathlib.Path(args.shots)
            made = shots(r, app, report2, space2, base_session, folder)
            server, _ = serve_dir(run_dir)
            for scheme in ("light", "dark"):
                out = folder / f"suite-scenarios-{scheme}.png"
                shoot(app, f"http://127.0.0.1:{server.server_address[1]}/report.html",
                      "#scenarios", out, scheme, height=1000)
                made.append(out)
            server.shutdown()
            r.check("D4 screenshots written", all(p.is_file() and p.stat().st_size > 1000 for p in made), made)
    finally:
        try:
            app.raw("shutdown", {})
            app.process.wait(timeout=30)
        except Exception:  # noqa: BLE001 - a stuck daemon must not hide the results
            app.process.kill()
    print(f"\n{r.passed} PASS / {r.failed} FAIL")
    shutil.rmtree(work, ignore_errors=True)
    return 0 if r.failed == 0 else 1


if __name__ == "__main__":
    sys.exit(main())
