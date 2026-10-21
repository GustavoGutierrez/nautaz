#!/usr/bin/env python3
"""F37 cancellation E2E.

Two CLI clients against one daemon: client A blocks in a wait/act/plan, client B
cancels through the listener control path, and client A aborts promptly. Also
checks plan partial effects, act partial effects and non-sticky generations.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  python3 examples/e2e_s2_cancel.py $PWD/target/debug/nautaz --xephyr :9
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

PAGE = """<!doctype html><meta charset="utf-8"><title>Cancel fixture</title>
<style>
body{margin:0;font:16px sans-serif}
#hit{position:absolute;left:20px;top:20px;width:160px;height:40px}
#effect{position:absolute;left:20px;top:90px}
#ready{position:absolute;left:20px;top:130px}
</style>
<button id="hit" onclick="document.getElementById('effect').textContent='clicked'">Hit</button>
<div id="effect">idle</div>
<div id="ready">ready</div>
"""


class Fixture(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        body = PAGE.encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_):
        pass


def wait_until(fn, timeout=20.0, interval=0.05):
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
    session = pathlib.Path(f"/tmp/nautaz-e2e-cancel-{os.getpid()}")
    session.mkdir(mode=0o700)
    (session / "home").mkdir()
    (session / "tmp").mkdir()
    socket_path = session / "nautaz.sock"
    profile = session / "profile"
    print(f"session: {session}")

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Fixture)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    base = f"http://127.0.0.1:{server.server_port}"
    xephyr = None
    serve = None
    results = []

    def check(name, condition, detail=""):
        results.append((name, bool(condition)))
        print(("PASS " if condition else "FAIL ") + name + (f"  [{detail}]" if detail and not condition else ""))

    def env():
        value = os.environ.copy()
        value["DISPLAY"] = display
        value["LD_LIBRARY_PATH"] = str(binary.parent) + (
            ":" + value["LD_LIBRARY_PATH"] if value.get("LD_LIBRARY_PATH") else ""
        )
        value["HOME"] = str(session / "home")
        value["TMPDIR"] = str(session / "tmp")
        value["XDG_CONFIG_HOME"] = str(session / "home" / ".config")
        value["XDG_CACHE_HOME"] = str(session / "home" / ".cache")
        value.pop("NAUTAZ_PROFILE", None)
        return value

    def cli(method, params=None, ok=True, timeout=25):
        command = [str(binary), "cli", method]
        if params is not None:
            command.append(json.dumps(params))
        command.extend(["--socket", str(socket_path)])
        completed = subprocess.run(
            command,
            capture_output=True,
            text=True,
            timeout=timeout,
            env=env(),
        )
        lines = completed.stdout.strip().splitlines()
        assert len(lines) == 1, (completed.stdout, completed.stderr)
        reply = json.loads(lines[0])
        if ok:
            assert completed.returncode == 0, (completed.returncode, reply, completed.stderr)
            assert reply["ok"] is True, reply
        else:
            assert completed.returncode != 0, (completed.returncode, reply)
            assert reply["ok"] is False, reply
        return reply

    def start_cli(method, params):
        command = [str(binary), "cli", method, json.dumps(params), "--socket", str(socket_path)]
        return subprocess.Popen(
            command,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            env=env(),
        )

    def finish(process, timeout=5):
        stdout, stderr = process.communicate(timeout=timeout)
        lines = stdout.strip().splitlines()
        assert len(lines) == 1, (stdout, stderr)
        return json.loads(lines[0]), stderr

    def cancel(params=None):
        started = time.monotonic()
        reply = cli("cancel", params or {}, timeout=5)
        return reply, time.monotonic() - started

    def status_url(space):
        return cli("status", {"space": space})["result"]["url"]

    try:
        display = args.display or os.environ.get("DISPLAY")
        if args.xephyr:
            xephyr = start_xephyr(args.xephyr, session)
            display = args.xephyr
        if not display:
            raise SystemExit("no display: use --xephyr or --display")

        with open(session / "serve.stdout", "wb") as stdout, open(
            session / "serve.stderr", "wb"
        ) as stderr:
            serve = subprocess.Popen(
                [str(binary), "serve", "--socket", str(socket_path), "--profile", str(profile)],
                stdin=subprocess.DEVNULL,
                stdout=stdout,
                stderr=stderr,
                env=env(),
            )
        (session / "serve.pid").write_text(f"{serve.pid}\n")
        assert wait_until(lambda: socket_path.exists(), 20), "serve socket timeout"

        capabilities = cli("capabilities")["result"]
        check(
            "cancel is advertised in capabilities.commands",
            "cancel" in capabilities["commands"]
            and capabilities["cancellation"]["stdinBestEffort"] is True,
            capabilities,
        )

        space = cli("space.create", {"viewport": {"width": 400, "height": 300}})["result"]["space"]
        cli("navigate", {"space": space, "url": base + "/cancel"})
        assert wait_until(
            lambda: cli("status", {"space": space})["result"]["phase"] == "loaded",
            15,
        ), "page load timeout"
        assert cli(
            "wait",
            {
                "space": space,
                "condition": {"kind": "selector", "selector": "#ready"},
                "timeoutMs": 3000,
            },
        )["result"]["matched"] is True
        page_url = base + "/cancel"

        # Long wait, cancelled from a second CLI.
        waiter = start_cli(
            "wait",
            {
                "space": space,
                "condition": {"kind": "selector", "selector": "#never"},
                "timeoutMs": 10000,
                "pollMs": 50,
            },
        )
        time.sleep(0.4)
        cancel_started = time.monotonic()
        cancel_reply, cancel_elapsed = cancel({"space": space, "reason": "test wait"})
        cancel_result = cancel_reply["result"]
        check(
            "cancel returns promptly with a generation",
            cancel_elapsed < 1.0
            and cancel_result["cancelled"] is True
            and cancel_result["generation"] >= 1
            and cancel_result["space"] == space,
            {"elapsed": round(cancel_elapsed, 3), "result": cancel_result},
        )
        wait_reply, _ = finish(waiter)
        wait_abort_elapsed = time.monotonic() - cancel_started
        print(
            f"timing: cancel={cancel_elapsed:.3f}s "
            f"wait_abort_from_cancel={wait_abort_elapsed:.3f}s"
        )
        check(
            "wait aborts with CANCELLED after cancel",
            wait_reply["ok"] is False
            and wait_reply["error"]["code"] == "CANCELLED"
            and "cancelledAt" in wait_reply["error"]
            and wait_abort_elapsed < 1.0,
            wait_reply,
        )

        recovered = cli(
            "wait",
            {
                "space": space,
                "condition": {"kind": "selector", "selector": "#ready"},
                "timeoutMs": 3000,
            },
        )["result"]
        check("a later wait runs normally after cancellation", recovered["matched"] is True, recovered)

        # Cancellation is not lease-gated.
        lease = cli("space.claim", {"space": space, "owner": "cancel-test"})["result"]["lease"]
        waiter = start_cli(
            "wait",
            {
                "space": space,
                "condition": {"kind": "selector", "selector": "#never"},
                "timeoutMs": 10000,
            },
        )
        time.sleep(0.35)
        leased_cancel, _ = cancel({"space": space})
        finish(waiter)
        check(
            "cancel works while a lease is held",
            leased_cancel["result"]["cancelled"] is True,
            leased_cancel,
        )
        cli("space.release", {"space": space, "lease": lease})

        # Plan cancellation: first wait step is cancelled; later navigate must not run.
        plan = start_cli(
            "plan",
            {
                "space": space,
                "deadlineMs": 15000,
                "steps": [
                    {
                        "op": "wait",
                        "condition": {"kind": "selector", "selector": "#never"},
                        "timeoutMs": 10000,
                    },
                    {"op": "navigate", "url": base + "/later"},
                ],
            },
        )
        time.sleep(0.45)
        plan_cancel_started = time.monotonic()
        plan_cancel, _ = cancel({"space": space, "reason": "test plan"})
        plan_reply, _ = finish(plan)
        plan_abort_elapsed = time.monotonic() - plan_cancel_started
        print(f"timing: plan_abort_from_cancel={plan_abort_elapsed:.3f}s")
        plan_result = plan_reply["result"]
        check(
            "plan cancellation reports partial context and stops later steps",
            plan_reply["ok"] is True
            and plan_result["cancelled"] is True
            and plan_result["planError"]["code"] == "PLAN_CANCELLED"
            and plan_result["completedSteps"] == 0
            and plan_result["stoppedAt"] == 0
            and plan_result["effectsMayHaveApplied"] is False
            and plan_abort_elapsed < 1.0
            and status_url(space) == page_url,
            plan_result,
        )
        check(
            "plan cancel response is prompt",
            plan_cancel["result"]["cancelled"] is True,
            plan_cancel,
        )

        # Act cancellation: the click may have landed; report that honestly, then
        # verify the effect is actually applied.
        actor = start_cli(
            "act",
            {
                "space": space,
                "action": {"kind": "click", "x": 50, "y": 50},
                "wait": {"kind": "selector", "selector": "#never"},
                "timeoutMs": 10000,
            },
        )
        time.sleep(0.45)
        act_cancel_started = time.monotonic()
        act_cancel, _ = cancel({"space": space, "reason": "test act"})
        act_reply, _ = finish(actor)
        act_abort_elapsed = time.monotonic() - act_cancel_started
        print(f"timing: act_abort_from_cancel={act_abort_elapsed:.3f}s")
        act_error = act_reply.get("error", {})
        check(
            "act cancellation reports that effects may have applied",
            act_reply["ok"] is False
            and act_error.get("code") == "CANCELLED"
            and act_error.get("effectsMayHaveApplied") is True
            and act_error.get("actionCompleted") is True
            and act_abort_elapsed < 1.0,
            act_reply,
        )
        effect = cli(
            "wait",
            {
                "space": space,
                "condition": {"kind": "text", "text": "clicked"},
                "timeoutMs": 3000,
            },
        )["result"]
        check("act cancellation did not hide the applied click", effect["matched"] is True, effect)
        check(
            "cancel after act remains non-sticky",
            cli(
                "wait",
                {
                    "space": space,
                    "condition": {"kind": "selector", "selector": "#ready"},
                    "timeoutMs": 3000,
                },
            )["result"]["matched"]
            is True,
            act_cancel,
        )

        shutdown = cli("shutdown")
        check("shutdown", shutdown["result"]["shuttingDown"] is True, shutdown)
        serve.wait(timeout=20)
        check("serve exits cleanly", serve.returncode == 0, serve.returncode)
        check("socket removed", not socket_path.exists())
        serve = None
    finally:
        terminate(serve, "nautaz serve")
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
    print("PASS F37 cancellation")
    shutil.rmtree(session, ignore_errors=True)
    sys.exit(0)


if __name__ == "__main__":
    main()
