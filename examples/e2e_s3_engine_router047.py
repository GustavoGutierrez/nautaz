#!/usr/bin/env python3
"""Specs 047 and 056 (M01-M07, M16, M17) E2E: several engines in one Nautaz.

The real daemon with the real Chromium and the executor of the tests, a separate process with
a simulated page (`nautaz-test-executor`) that only a debug build of Nautaz can use. No
display, no network beyond the local fixture.

    cargo build --locked --features desktop,recording
    cargo build --locked -p nautaz-runtime --bin nautaz-test-executor
    env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s3_engine_router047.py $PWD/target/debug/nautaz

`NAUTAZ_BASE_BIN`: a debug build without CEF, to check the same without Chromium (M17).
"""
import json
import os
import pathlib
import signal
import statistics
import subprocess
import sys
import threading
import time
import xml.etree.ElementTree as ET

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from gate_common import Daemon, Fixture, Mcp, run_gate, wait_until  # noqa: E402

PAGE = """<!doctype html><title>Real</title><h1>Real page</h1>
<input aria-label="Name"><button onclick="document.querySelector('h1').textContent='clicked '+(++window.n)">Greet</button>
<button onclick="window.open('/')">Popup</button><script>window.n=0</script>"""
FEATURE = """Feature: Engines
  Scenario: The page greets
    Given the fixture app at "/"
    When I click the button "Greet"
"""


def executors(root):
    """Processes of the test executor (helpers included) started inside this session."""
    found = []
    for proc in pathlib.Path("/proc").iterdir():
        if not proc.name.isdigit():
            continue
        try:
            if b"nautaz-test-executor" not in (proc / "cmdline").read_bytes():
                continue
            if str(root).encode() in (proc / "environ").read_bytes():
                found.append(int(proc.name))
        except OSError:
            continue
    return found


def body(session, results):
    check = results.check
    executor = session.binary.parent / "nautaz-test-executor"
    if not executor.is_file():
        raise SystemExit(f"build it first: {executor}")
    os.environ.pop("DISPLAY", None)
    os.environ.pop("NAUTAZ_ENGINE", None)
    extra = {"NAUTAZ_TEST_EXECUTOR": str(executor)}
    fixture = Fixture({"/": PAGE, "/x": PAGE})
    work = session.root / "tmp"

    def serve(name, *args, binary=None, env=None):
        original = session.binary
        session.binary = pathlib.Path(binary) if binary else original
        try:
            daemon = Daemon(session, name, extra_args=("--headless", *args), extra_env={**extra, **(env or {})})
            return daemon, daemon.ready()
        finally:
            session.binary = original

    def errors(daemon, method, params):
        return daemon.call(method, params, ok=False)

    def on(daemon, engine, **more):
        return daemon.call("space.create", {"engine": engine, "viewport": {"width": 800, "height": 600}, **more})

    def button(name):
        return {"role": "button", "name": name}

    daemon, ready = serve("a")
    if not check("serve starts with both engines", ready, daemon.stderr_path.read_text()):
        return

    # --- M04: capabilities --------------------------------------------------------------
    caps = daemon.call("capabilities")
    engines = {engine["name"]: engine for engine in caps["engines"]}
    check("M04 capabilities lists both engines with version, build and execution",
          sorted(engines) == ["chromium", "test"] and engines["chromium"]["execution"] == "embedded"
          and engines["test"]["execution"] == "executor" and all(e["version"] and e["build"] for e in engines.values()), engines)
    check("M04 every command is classified, the same ones for both",
          engines["chromium"]["commands"].keys() == engines["test"]["commands"].keys()
          and set(engines["test"]["commands"].values()) <= {"verified", "unsupported", "unknown"})
    check("the fields clients already read are still there", caps["engine"] == "cef" and caps.get("browserAvailable", True))

    # --- M01, M02, M03: selection ---------------------------------------------------------
    plain = daemon.call("space.create", {"viewport": {"width": 800, "height": 600}})
    check("M03 without engine: the recommended Chromium",
          (plain["engine"], plain["engineSource"]) == ("chromium", "recommended"), plain)
    real = plain["space"]
    made = on(daemon, "test", name="shop")
    test = made["space"]
    check("M01 a space of the other engine in the same service",
          (made["engine"], made["engineSource"], made["engineBuild"]) == ("test", "request", "test-1"), made)
    check("M03 an engine that is not installed is an error", errors(daemon, "space.create", {"engine": "firefox"})["code"] == "ENGINE_NOT_INSTALLED")
    check("M03 an engine nobody knows is an error", errors(daemon, "space.create", {"engine": "netscape"})["code"] in ("ENGINE_UNKNOWN", "INVALID_REQUEST"))
    check("M02 a build that is not there is never replaced",
          errors(daemon, "space.create", {"engine": "test", "engineBuild": "old"})["code"] == "ENGINE_NOT_INSTALLED")
    check("M02 reuse:true does not change the engine",
          errors(daemon, "space.create", {"name": "shop", "reuse": True, "engine": "chromium"})["code"] == "ENGINE_MISMATCH")
    check("M02 reuse:true without engine gives the same space",
          daemon.call("space.create", {"name": "shop", "reuse": True})["space"] == test)

    # --- mixed work -------------------------------------------------------------------------
    daemon.goto(real, fixture.base + "/")
    daemon.goto(test, fixture.base + "/x")
    refs = {space: daemon.call("find", {"space": space, "locator": button("Greet")})["matches"][0]["ref"] for space in (real, test)}
    daemon.call("fill", {"space": test, "ref": daemon.call("find", {"space": test, "locator": {"role": "textbox", "name": "Name"}})["matches"][0]["ref"], "text": "Ana ñ"})
    for space in (real, test, real):
        daemon.call("click", {"space": space, "ref": refs[space]})
    check("M01 each engine works on its own page",
          daemon.try_call("expect", {"space": real, "assert": {"kind": "text", "locator": {"role": "heading"}, "text": "clicked 2"}})[0]
          and daemon.try_call("expect", {"space": test, "assert": {"kind": "text", "locator": {"role": "heading"}, "text": "Hello, Ana ñ"}})[0])
    for space, other in ((real, test), (test, real)):
        error = errors(daemon, "click", {"space": space, "ref": refs[other]})
        check("M16 a ref of the other engine is refused", error["code"] == "STALE_REFERENCE", error)
    second = on(daemon, "test")["space"]
    daemon.goto(second, fixture.base + "/x")
    check("M16 a ref of another space of the same engine is refused",
          errors(daemon, "click", {"space": second, "ref": refs[test]})["code"] == "STALE_REFERENCE")
    daemon.call("space.close", {"space": second})
    shot = daemon.call("screenshot", {"space": test})
    check("M01 screenshot of an executor space is a PNG of its size",
          pathlib.Path(shot["path"]).read_bytes()[:4] == b"\x89PNG" and shot["width"] == 800, shot)
    failed = errors(daemon, "expect", {"space": test, "assert": {"kind": "text", "locator": {"role": "heading"}, "text": "no"}, "timeoutMs": 100})
    check("M01 a failed expect says why", failed["code"] == "EXPECT_FAILED", failed)

    # --- M04, M06: refused before acting --------------------------------------------------------
    before = daemon.status(test)
    for method, params in [("snapshot", {}), ("plan", {"steps": [{"op": "find", "locator": button("Greet")}]}), ("reload", {}), ("evaluate", {"expression": "1"}),
                           ("evidence", {"action": "start"}), ("screenshot", {"mode": "fullPage"})]:
        error = errors(daemon, method, {"space": test, **params})
        check(f"M04 {method} is refused", error["code"] == "ENGINE_CAPABILITY_UNSUPPORTED" and error["engine"] == "test", error)
    for method, params in [("login", {"credential": "x"}), ("cookies", {"action": "import", "domains": ["example.com"]}),
                           ("state", {"action": "load", "name": "x"}), ("storage", {"action": "list"}),
                           ("fill", {"ref": refs[test], "credential": "x", "field": "password"})]:
        error = errors(daemon, method, {"space": test, **params})
        check(f"M06 {method} is refused", error["code"] == "ENGINE_CAPABILITY_UNSUPPORTED" and error.get("sensitiveData") is True, error)
    daemon.call("profiles", {"action": "create", "name": "qa"})
    check("M06 a QA profile is refused and stays free",
          errors(daemon, "space.create", {"engine": "test", "profile": "qa"})["code"] == "ENGINE_CAPABILITY_UNSUPPORTED"
          and daemon.call("profiles", {"action": "list"})["profiles"][0]["busy"] is False)
    after = daemon.status(test)
    check("nothing refused touched the page", (before["url"], before["navigationId"]) == (after["url"], after["navigationId"]))
    secret = "s3cret-value"
    daemon.call("fill", {"space": test, "ref": daemon.call("find", {"space": test, "locator": {"role": "textbox", "name": "Password"}})["matches"][0]["ref"], "text": secret})
    daemon.call("click", {"space": test, "locator": button("Reveal")})
    text = daemon.call("text", {"space": test})
    check("M06 a typed password never comes back", secret not in json.dumps([text, daemon.status(test), daemon.call("activity", {"space": test})]) and "Secret" in json.dumps(text))

    # --- M05: leases ------------------------------------------------------------------------------
    lease = daemon.call("space.claim", {"space": test, "owner": "a"})["lease"]
    check("M05 the lease holds in every engine", errors(daemon, "click", {"space": test, "locator": button("Greet")})["code"] == "LEASE_REQUIRED")
    daemon.call("click", {"space": test, "locator": button("Greet"), "lease": lease})
    daemon.call("space.release", {"space": test, "lease": lease})

    # --- M07: evidence and baselines ----------------------------------------------------------------
    status = daemon.status(real)
    check("M07 status says engine, version and build", status["engine"] == "chromium" and status["engineVersion"] == engines["chromium"]["version"], status.get("engine"))
    daemon.call("evidence", {"space": real, "action": "start"})
    daemon.call("click", {"space": real, "locator": button("Greet")})
    daemon.call("evidence", {"space": real, "action": "stop"})
    export = daemon.call("evidence", {"space": real, "action": "export"})
    ctrf = json.loads(pathlib.Path(export["report"]["ctrf"]).read_text())
    check("M07 the evidence report says the exact engine",
          ctrf["extra"]["nautaz.engine"]["chromium"] == engines["chromium"]["version"]
          and ctrf["extra"]["nautaz.engine"]["build"] == engines["chromium"]["build"], ctrf.get("extra"))
    visual = {"kind": "screenshot", "baseline": "home"}
    daemon.call("expect", {"space": real, "assert": {**visual, "updateBaseline": True}})
    error = errors(daemon, "expect", {"space": test, "assert": visual, "timeoutMs": 100})
    check("M07 the baseline of another engine has its own error", error["code"] == "EXPECT_BASELINE_ENGINE_MISMATCH", error)

    # --- M16: a hung executor holds nobody ----------------------------------------------------------
    hung = on(daemon, "test")["space"]
    daemon.goto(hung, fixture.base + "/x")
    answer = {}
    waiting = threading.Thread(target=lambda: answer.update(daemon.raw("click", {"space": hung, "locator": button("Hang")})))
    waiting.start()
    times = []
    for _ in range(40):
        started = time.monotonic()
        daemon.call("status", {"space": real})
        daemon.call("find", {"space": real, "locator": button("Greet")})
        daemon.call("find", {"space": test, "locator": button("Greet")})
        times.append((time.monotonic() - started) * 1000)
    check("M16 the other spaces answer while one engine hangs", waiting.is_alive() and statistics.median(times) < 200, times)
    print(f"     three commands on other spaces during the hang: median {statistics.median(times):.1f} ms, max {max(times):.1f} ms")
    started = time.monotonic()
    daemon.call("cancel", {"space": hung})
    waiting.join(10)
    took = time.monotonic() - started
    check("M16 cancel ends a command of a hung engine", answer.get("ok") is False and took < 4, (took, answer))
    check("M16 its space is lost and says so", errors(daemon, "click", {"space": hung, "locator": button("Greet")})["code"] == "ENGINE_WORKER_EXITED")
    daemon.call("space.close", {"space": hung})

    # --- M16: a crash ends only its space and nothing is repeated -------------------------------------
    dying = on(daemon, "test")["space"]
    daemon.goto(dying, fixture.base + "/x")
    error = errors(daemon, "click", {"space": dying, "locator": button("Exit")})
    check("M16 death in the middle of an action", error["code"] == "ENGINE_WORKER_EXITED" and error["effectsMayHaveApplied"] is True, error)
    check("M16 the space says its engine is gone", daemon.status(dying)["phase"] == "crashed", daemon.status(dying)["phase"])
    check("M16 the others go on", daemon.try_call("find", {"space": test, "locator": button("Greet")})[0]
          and daemon.try_call("find", {"space": real, "locator": button("Greet")})[0])
    daemon.call("space.close", {"space": dying})
    check("M16 nothing is left of a closed space", wait_until(lambda: len(executors(session.root)) == 2, 5), executors(session.root))

    # --- the limit of spaces, popups included -----------------------------------------------------------
    extra_spaces = [on(daemon, "test")["space"] for _ in range(6)]
    for engine in ("chromium", "test"):
        error = errors(daemon, "space.create", {"engine": engine})
        check(f"M05 the ninth space is refused in {engine}", "Maximum 8" in error["message"], error)
    daemon.call("click", {"space": real, "locator": button("Popup")})
    blocked = wait_until(lambda: [e for e in daemon.status(real)["popupEvents"] if "SPACE_LIMIT" in json.dumps(e)], 5)
    check("M05 a popup of Chromium counts the spaces of the other engine", blocked and len(daemon.call("space.list")) == 8, daemon.status(real)["popupEvents"])
    for space in extra_spaces:
        daemon.call("space.close", {"space": space})
    check("M05 closing them makes room", wait_until(lambda: daemon.try_call("space.create", {"engine": "chromium"})[0], 5))

    # --- M03, M07: the runner -------------------------------------------------------------------------------
    feature = session.root / "f.feature"
    feature.write_text(FEATURE)

    def gherkin(*args):
        done = subprocess.run([str(session.binary), "gherkin", *args, "--socket", str(daemon.socket_path)],
                              capture_output=True, text=True, timeout=90, env={**session.env(display=False), **extra})
        return done.returncode, done.stdout + done.stderr

    for engine in ("test", "chromium"):
        files = {kind: session.root / f"{engine}.{kind}" for kind in ("json", "xml", "ctrf")}
        code, output = gherkin(str(feature), "--engine", engine, "--base-url", fixture.base, "--json-report", str(files["json"]),
                               "--junit", str(files["xml"]), "--ctrf", str(files["ctrf"]))
        if not check(f"M03 gherkin --engine {engine} passes", code == 0, output):
            continue
        said = json.loads(files["json"].read_text())["scenarios"][0]["engine"]
        properties = {p.get("name"): p.get("value") for p in ET.parse(files["xml"]).iter("property")}
        test_case = json.loads(files["ctrf"].read_text())["results"]["tests"][0]
        check(f"M07 JSON, JUnit and CTRF say {engine} and its build",
              said["name"] == properties["nautaz.engine"] == engine and said["build"] == engines[engine]["build"]
              == properties["nautaz.engine.build"] == test_case["extra"]["nautaz.engine"]["build"]
              and test_case["browser"].startswith(engine), (said, properties, test_case))
    code, output = gherkin(str(feature), "--engine", "firefox", "--base-url", fixture.base)
    check("M03 gherkin with an engine that is missing: infrastructure (3)", code == 3 and "not installed" in output, (code, output))
    profile = session.root / "nautaz.project.json"
    profile.write_text(json.dumps({"schema": "nautaz.project/v1", "name": "engines", "baseUrl": fixture.base, "engines": ["chromium", "test"],
                                   "viewports": ["mobile", "desktop"], "suites": [{"id": "home", "features": ["f.feature"]}],
                                   "concurrency": 2, "evidence": "never", "artifactsDir": "runs"}))
    code, output = gherkin("--project", str(profile))
    summaries = list((session.root / "runs").rglob("summary.json"))
    summary = json.loads(summaries[0].read_text()) if summaries else {}
    check("M03 a project runs suites x viewports x engines",
          code == 0 and [c["id"] for c in summary["cells"]] == ["home-mobile-chromium", "home-mobile-test", "home-desktop-chromium", "home-desktop-test"], (code, output))
    check("M07 the run names each engine", sorted(e["name"] for e in summary.get("engines", [])) == ["chromium", "test"]
          and all(c["engine"]["build"] for c in summary["cells"]), summary.get("engines"))
    page = (summaries[0].parent / "report.html").read_text() if summaries else ""
    check("M07 the report of the run names them too", "test 1.0 (test-1)" in page)

    # --- MCP --------------------------------------------------------------------------------------------------
    mcp = Mcp(daemon)
    failed, made = mcp.tool("workspace", {"action": "create", "engine": "test"})
    check("MCP workspace create takes the engine", not failed and made["engine"] == "test", made)
    failed, error = mcp.tool("observe", {"action": "snapshot", "space": made["space"]})
    check("MCP gets the typed refusal", failed and "ENGINE_CAPABILITY_UNSUPPORTED" in json.dumps(error), error)
    mcp.close()

    # --- M16: nothing survives ----------------------------------------------------------------------------------
    def left():
        return executors(session.root) or [p.name for p in work.iterdir() if p.name.startswith("nautaz-executor-")]

    check("there are executors to clean up", len(executors(session.root)) >= 2, executors(session.root))
    daemon.shutdown()
    check("M16 shutdown leaves no process and no folder", wait_until(lambda: not left(), 5) is True, left())
    for name, kind in (("term", signal.SIGTERM), ("kill", signal.SIGKILL)):
        daemon, _ = serve(name, "--engine", "test")
        made = [daemon.call("space.create", {})["space"] for _ in range(2)]
        daemon.goto(made[0], fixture.base + "/x")
        busy = threading.Thread(target=lambda: _ignore(lambda: daemon.raw("click", {"space": made[0], "locator": button("Hang")})))
        busy.start()
        check(f"M16 executors run before {kind.name}", len(executors(session.root)) == 4, executors(session.root))
        daemon.process.send_signal(kind)
        daemon.process.wait(20)
        busy.join(10)
        check(f"M16 {kind.name} leaves no process, even with one hung", wait_until(lambda: not executors(session.root), 5), executors(session.root))
    check("a killed service leaves only its work folders", len(left()) == 2, left())

    # --- M03: the defaults of the service ---------------------------------------------------------------------------
    daemon, _ = serve("env", env={"NAUTAZ_ENGINE": "test"})
    made = daemon.call("space.create", {})
    check("M03 NAUTAZ_ENGINE decides", (made["engine"], made["engineSource"]) == ("test", "env"), made)
    check("M16 the next service removes the folders of the killed one", len(left()) == 2 and
          len([p for p in work.iterdir() if p.name.startswith("nautaz-executor-")]) == 1, list(work.iterdir()))
    check("M03 the request wins over it", on(daemon, "chromium")["engineSource"] == "request")
    daemon.shutdown()
    daemon, _ = serve("flag", "--engine", "chromium", env={"NAUTAZ_ENGINE": "test"})
    made = daemon.call("space.create", {})
    check("M03 --engine wins over NAUTAZ_ENGINE", (made["engine"], made["engineSource"]) == ("chromium", "serve"), made)
    daemon.shutdown()
    for name, args, env, code in (("bad1", ("--engine", "firefox"), {}, "ENGINE_NOT_INSTALLED"), ("bad2", (), {"NAUTAZ_ENGINE": "netscape"}, "ENGINE_UNKNOWN")):
        daemon, ready = serve(name, *args, env=env)
        check(f"M03 serve does not start with {args or env}", not ready and daemon.process.wait(10) != 0
              and (code in daemon.stderr_path.read_text()) and not daemon.socket_path.exists(), daemon.stderr_path.read_text())

    # --- M17: without Chromium --------------------------------------------------------------------------------------------
    base = os.environ.get("NAUTAZ_BASE_BIN")
    if not base:
        results.gap("M17 a base without Chromium", "set NAUTAZ_BASE_BIN")
        return
    daemon, ready = serve("base", binary=base)
    check("M17 the base starts with only the other engine", ready, daemon.stderr_path.read_text())
    error = errors(daemon, "space.create", {})
    check("M03 a lone engine that is not Chromium is never chosen alone", error["code"] == "ENGINE_NOT_SELECTED" and "test" in error["message"], error)
    check("M03 Chromium is not installed here", errors(daemon, "space.create", {"engine": "chromium"})["code"] == "ENGINE_NOT_INSTALLED")
    space = on(daemon, "test")["space"]
    daemon.goto(space, fixture.base + "/x")
    daemon.call("click", {"space": space, "locator": button("Greet")})
    check("M17 it browses without Chromium anywhere", "libcef" not in pathlib.Path(f"/proc/{daemon.process.pid}/maps").read_text()
          and daemon.try_call("expect", {"space": space, "assert": {"kind": "text", "locator": {"role": "heading"}, "text": "Hello,"}})[0])
    daemon.shutdown()
    check("M16 nothing is left", wait_until(lambda: not left(), 5) is True, left())
    fixture.close()


def _ignore(call):
    try:
        call()
    except Exception:  # noqa: BLE001 - the service is being killed on purpose
        pass


if __name__ == "__main__":
    run_gate("engine-router047", body)
