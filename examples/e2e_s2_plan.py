#!/usr/bin/env python3
"""F19 typed plans E2E.

Covers a successful plan (navigate/wait/click/fill/press/wait/snapshot with variables),
stop-on-error true/false, PLAN_TIMEOUT, lease-gated plans, variable-missing errors and
65-step rejection.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  python3 examples/e2e_s2_plan.py $PWD/target/debug/nautaz --xephyr :9
"""
import argparse
import http.server
import json
import os
import pathlib
import queue
import shutil
import subprocess
import sys
import threading
import time
import urllib.parse

FORM = """<!doctype html><meta charset="utf-8"><title>FormNav</title>
<style>
body{margin:0;font:20px sans-serif}
input{position:absolute;left:20px;top:20px;width:300px;height:40px;font:inherit}
button{position:absolute;left:20px;top:90px;width:120px;height:40px;font:inherit}
</style>
<form id="f" action="/submitted" method="get">
<input id="n" name="v" aria-label="Value" autocomplete="off">
<button id="b" type="submit">Send</button>
</form>"""

SUBMITTED = """<!doctype html><meta charset="utf-8"><title>Submitted</title>
<p id="content">Submitted</p>
<script>fetch('/report?tag=loaded&value=' + encodeURIComponent(location.search));</script>"""

PAGES = {"/form-nav": FORM, "/submitted": SUBMITTED}
reports = {}
lock = threading.Lock()


class Fixture(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        url = urllib.parse.urlparse(self.path)
        if url.path == "/report":
            query = urllib.parse.parse_qs(url.query)
            with lock:
                reports[query.get("tag", [""])[0]] = query.get("value", [""])[0]
            self.send_response(204)
            self.end_headers()
            return
        body = PAGES.get(url.path, "<title>other</title>other").encode()
        self.send_response(200 if url.path in PAGES else 404)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_):
        pass


def wait_until(fn, timeout=15.0, interval=0.05):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        value = fn()
        if value:
            return value
        time.sleep(interval)
    return None


def start_xephyr(display, session):
    number = display.lstrip(":").split(".")[0]
    socket_path = pathlib.Path("/tmp/.X11-unix") / ("X" + number)
    lock_file = pathlib.Path(f"/tmp/.X{number}-lock")
    if shutil.which("xdpyinfo"):
        probe = subprocess.run(
            ["xdpyinfo", "-display", display],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        if probe.returncode == 0:
            raise SystemExit(f"{display} is already in use")
    if lock_file.exists() or socket_path.exists():
        raise SystemExit(f"stale X lock/socket for {display}")
    log = open(session / "xephyr.log", "wb")
    process = subprocess.Popen(
        ["Xephyr", display, "-screen", "1400x900", "-ac", "-noreset"],
        stdout=log,
        stderr=log,
    )
    (session / "xephyr.pid").write_text(f"{process.pid}\n")
    log.close()
    if not wait_until(lambda: socket_path.exists(), 10):
        process.terminate()
        raise SystemExit("Xephyr did not create its socket")
    return process


def terminate(process, name, timeout=5):
    if process is None or process.poll() is not None:
        return
    process.terminate()
    try:
        process.wait(timeout=timeout)
    except subprocess.TimeoutExpired:
        print(f"{name} did not stop; killing PID {process.pid}", file=sys.stderr)
        process.kill()
        process.wait()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    parser.add_argument("--xephyr", metavar="DISPLAY")
    parser.add_argument("--display")
    args = parser.parse_args()

    binary = pathlib.Path(args.binary).resolve()
    session = pathlib.Path(f"/tmp/nautaz-e2e-plan-{os.getpid()}")
    session.mkdir(mode=0o700)
    (session / "home").mkdir()
    (session / "tmp").mkdir()
    (session / "artifacts").mkdir()
    print(f"session: {session}")

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Fixture)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    base = f"http://127.0.0.1:{server.server_port}"
    xephyr = None
    app = None
    results = []

    def check(name, condition, detail=""):
        results.append((name, bool(condition)))
        print(("PASS " if condition else "FAIL ") + name + (f"  [{detail}]" if detail and not condition else ""))

    try:
        display = args.display or os.environ.get("DISPLAY")
        if args.xephyr:
            xephyr = start_xephyr(args.xephyr, session)
            display = args.xephyr
        if not display:
            raise SystemExit("no display: use --xephyr or --display")

        value = os.environ.copy()
        value["DISPLAY"] = display
        value["LD_LIBRARY_PATH"] = str(binary.parent) + (
            ":" + value["LD_LIBRARY_PATH"] if value.get("LD_LIBRARY_PATH") else ""
        )
        value["HOME"] = str(session / "home")
        value["TMPDIR"] = str(session / "tmp")
        value["XDG_CONFIG_HOME"] = str(session / "home" / ".config")
        value["XDG_CACHE_HOME"] = str(session / "home" / ".cache")
        value["NAUTAZ_ARTIFACTS"] = str(session / "artifacts")

        log = open(session / "app.log", "wb")
        app = subprocess.Popen(
            [str(binary), "--service"],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=log,
            text=True,
            bufsize=1,
            env=value,
        )
        log.close()
        (session / "app.pid").write_text(f"{app.pid}\n")
        responses = queue.Queue()

        def read_stdout():
            for line in app.stdout:
                try:
                    responses.put(json.loads(line))
                except ValueError:
                    print("Non-JSON stdout:", line, file=sys.stderr)

        threading.Thread(target=read_stdout, daemon=True).start()
        counter = 0

        def call(method, params=None, ok=True):
            nonlocal counter
            counter += 1
            request = {"id": str(counter), "method": method}
            if params is not None:
                request["params"] = params
            app.stdin.write(json.dumps(request) + "\n")
            app.stdin.flush()
            reply = responses.get(timeout=30)
            assert reply["id"] == str(counter), reply
            if ok:
                assert reply["ok"], reply
                return reply["result"]
            assert not reply["ok"], reply
            return reply["error"]

        def loaded(space):
            def check_loaded():
                status = call("status", {"space": space})
                assert status["phase"] != "failed", status
                return status["phase"] == "loaded"
            assert wait_until(check_loaded), "load timeout"
            time.sleep(0.2)

        space = call("space.create", {"viewport": {"width": 800, "height": 600}})["space"]
        call("navigate", {"space": space, "url": base + "/submitted"})
        loaded(space)

        # Successful plan: interpolation + action reuse + wait + snapshot as variable.
        plan = call("plan", {
            "space": space,
            "deadlineMs": 15000,
            "variables": {"who": "nav", "base": base, "enter": "Enter"},
            "steps": [
                {"op": "navigate", "url": "${base}/form-nav"},
                {"op": "wait", "condition": {"kind": "load"}},
                {"op": "wait", "condition": {"kind": "selector", "selector": "#n"}},
                {"op": "click", "x": 100, "y": 40},
                {"op": "fill", "text": "${who}"},
                {"op": "press", "key": "${enter}"},
                {"op": "wait", "condition": {"kind": "url", "url": "${base}/submitted", "mode": "contains"}},
                {"op": "wait", "condition": {"kind": "text", "text": "Submitted"}},
                {"op": "snapshot", "limit": 20, "as": "snap"},
            ],
        })
        check("plan defaults stopOnError and completes",
              plan["completed"] is True and plan["stoppedAt"] is None
              and plan["stopOnError"] is True and plan["failedSteps"] == 0, plan)
        check("plan returns every step",
              len(plan["steps"]) == 9 and all(step["ok"] for step in plan["steps"])
              and [step["index"] for step in plan["steps"]] == list(range(9)), plan["steps"])
        check("plan interpolates variables and presses Enter",
              wait_until(lambda: reports.get("loaded") == "?v=nav"), reports)
        check("plan snapshot stored as a variable",
              plan["variables"].get("who") == "nav"
              and plan["variables"].get("base") == base
              and plan["variables"].get("enter") == "Enter"
              and isinstance(plan["variables"].get("snap"), str)
              and "nodes" in json.loads(plan["variables"]["snap"]), plan["variables"])

        # Stop-on-error true (default): first failure stops, later steps never run.
        stopped = call("plan", {
            "space": space,
            "steps": [
                {"op": "click", "x": 600, "y": 500},
                {"op": "navigate", "url": base + "/form-nav"},
            ],
        })
        check("stopOnError stops at first failed step",
              stopped["completed"] is False and stopped["stoppedAt"] == 0
              and len(stopped["steps"]) == 1 and stopped["steps"][0]["ok"] is False
              and stopped["planError"]["code"] == "NO_TARGET", stopped)

        # stopOnError false: continue after the failure and run later steps.
        continued = call("plan", {
            "space": space,
            "stopOnError": False,
            "steps": [
                {"op": "click", "x": 600, "y": 500},
                {"op": "navigate", "url": base + "/form-nav"},
                {"op": "wait", "condition": {"kind": "load"}},
                {"op": "wait", "condition": {"kind": "selector", "selector": "#n"}},
            ],
        })
        check("stopOnError=false continues after failure",
              continued["completed"] is False and continued["stoppedAt"] is None
              and len(continued["steps"]) == 4 and continued["steps"][0]["ok"] is False
              and all(step["ok"] for step in continued["steps"][1:]), continued)

        # Missing variable is a step failure with a typed code.
        missing = call("plan", {
            "space": space,
            "steps": [{"op": "wait", "condition": {"kind": "selector", "selector": "${missing}"}}],
        })
        check("missing variable -> PLAN_VARIABLE_MISSING",
              missing["completed"] is False
              and missing["planError"]["code"] == "PLAN_VARIABLE_MISSING", missing)

        # Total deadline (wait is capped to the remaining budget).
        timed = call("plan", {
            "space": space,
            "deadlineMs": 100,
            "steps": [{"op": "wait", "condition": {"kind": "selector", "selector": "#never"}}],
        })
        check("plan deadline -> PLAN_TIMEOUT",
              timed["completed"] is False and timed["planError"]["code"] == "PLAN_TIMEOUT", timed)

        # Lease-gated plan: claimed space requires the plan lease.
        claim = call("space.claim", {"space": space, "owner": "plan-owner"})
        token = claim["lease"]
        required = call("plan", {
            "space": space,
            "steps": [{"op": "press", "key": "Escape"}],
        }, ok=False)
        check("plan without lease -> LEASE_REQUIRED", required["code"] == "LEASE_REQUIRED", required)
        allowed = call("plan", {
            "space": space,
            "lease": token,
            "steps": [{"op": "press", "key": "Escape"}],
        })
        check("plan with lease runs", allowed["completed"] is True, allowed)
        call("space.release", {"space": space, "lease": token})

        too_many = call("plan", {
            "space": space,
            "steps": [{"op": "press", "key": "Escape"}] * 65,
        }, ok=False)
        check("65 steps -> INVALID_ARGUMENT", sixty_five_code(too_many) == "INVALID_ARGUMENT", too_many)

        call("shutdown")
        app.wait(timeout=20)
        check("clean shutdown", app.returncode == 0, app.returncode)
        app = None
    finally:
        terminate(app, "nautaz")
        server.shutdown()
        server.server_close()
        if xephyr is not None:
            terminate(xephyr, "Xephyr")
        for pid_file in session.glob("*.pid"):
            pid_file.unlink()

    failed = [name for name, ok in results if not ok]
    print(f"\n{len(results) - len(failed)}/{len(results)} checks passed")
    if failed:
        print("evidence kept at", session)
        sys.exit(1)
    print("PASS F19 typed plans")
    shutil.rmtree(session, ignore_errors=True)
    sys.exit(0)


def sixty_five_code(error):
    return error.get("code")


if __name__ == "__main__":
    main()
