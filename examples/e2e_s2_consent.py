#!/usr/bin/env python3
"""F55 explicit consent/cookie-banner E2E.

Proves the default is off, then exercises explicit reject/accept, target
selector/text/ref, marketing confirmation, ambiguity/absence errors, lease
gating and bounded consent events.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  python3 examples/e2e_s2_consent.py $PWD/target/debug/nautaz --xephyr :9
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

PAGE = """<!doctype html><meta charset="utf-8"><title>Consent</title>
<style>
body{margin:0;padding:20px;font:18px sans-serif}
#cookie-banner{position:fixed;left:20px;bottom:20px;right:20px;padding:18px;background:#eee}
#stay{position:absolute;left:20px;top:20px}
</style>
<button id="stay" type="button">Stay</button>
<div id="content">Article content behind the banner.</div>
<div id="cookie-banner">
  <p>We use cookies.</p>
  <button id="reject" class="cookie-action" type="button">Reject all</button>
  <button id="accept" class="cookie-action" type="button">Accept all</button>
</div>
<script>
document.getElementById('reject').addEventListener('click', () => {
  document.getElementById('cookie-banner').hidden = true;
  document.title = 'rejected';
});
document.getElementById('accept').addEventListener('click', () => {
  document.getElementById('cookie-banner').hidden = true;
  document.title = 'accepted';
});
</script>"""


class Fixture(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        path = urllib.parse.urlparse(self.path).path
        if path == "/consent":
            body = PAGE.encode()
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.end_headers()
            self.wfile.write(body)
        else:
            self.send_response(404)
            self.end_headers()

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
    session = pathlib.Path(f"/tmp/nautaz-e2e-consent-{os.getpid()}")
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

        env = os.environ.copy()
        env["DISPLAY"] = display
        env["LD_LIBRARY_PATH"] = str(binary.parent) + (
            ":" + env["LD_LIBRARY_PATH"] if env.get("LD_LIBRARY_PATH") else ""
        )
        env["HOME"] = str(session / "home")
        env["TMPDIR"] = str(session / "tmp")
        env["XDG_CONFIG_HOME"] = str(session / "home" / ".config")
        env["XDG_CACHE_HOME"] = str(session / "home" / ".cache")
        env["NAUTAZ_ARTIFACTS"] = str(session / "artifacts")

        log = open(session / "app.log", "wb")
        app = subprocess.Popen(
            [str(binary), "--service"],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=log,
            text=True,
            bufsize=1,
            env=env,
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
            reply = responses.get(timeout=60)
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

        def nodes(space):
            return call("snapshot", {"space": space, "limit": 200})["nodes"]

        def has_text(space, text):
            return any(node.get("name") == text for node in nodes(space))

        def reload_page(space):
            call("navigate", {"space": space, "url": base + "/consent"})
            loaded(space)

        space = call("space.create", {"viewport": {"width": 800, "height": 600}})["space"]
        reload_page(space)
        status = call("status", {"space": space})
        check(
            "default consent policy is off",
            has_text(space, "Reject all")
            and has_text(space, "Accept all")
            and status["consentEvents"] == []
            and status["consentEventsDropped"] == 0,
            status,
        )

        rejected = call(
            "consent",
            {"space": space, "action": "reject", "selector": "#reject"},
        )
        after_reject = call("status", {"space": space})
        event = after_reject["consentEvents"][-1]
        check(
            "reject clicks only reject and records event",
            rejected["clicked"] is True
            and "Reject all" in rejected["target"]["name"]
            and not has_text(space, "Reject all")
            and has_text(space, "Accept all") is False
            and event["action"] == "reject"
            and event["target"] == "Reject all"
            and event["url"].endswith("/consent")
            and event["navigationId"] >= 1
            and event["result"] == "clicked"
            and after_reject["title"] == "rejected",
            (rejected, after_reject),
        )

        reload_page(space)
        before_accept = len(call("status", {"space": space})["consentEvents"])
        blocked = call(
            "consent",
            {"space": space, "action": "accept", "selector": "#accept"},
            ok=False,
        )
        after_blocked = call("status", {"space": space})
        check(
            "accept without marketing is rejected without click",
            blocked["code"] == "CONSENT_MARKETING_NOT_CONFIRMED"
            and has_text(space, "Accept all")
            and len(after_blocked["consentEvents"]) == before_accept,
            (blocked, after_blocked),
        )

        accepted = call(
            "consent",
            {
                "space": space,
                "action": "accept",
                "selector": "#accept",
                "acceptMarketing": True,
            },
        )
        after_accept = call("status", {"space": space})
        check(
            "accept with marketing clicks and records event",
            accepted["clicked"] is True
            and not has_text(space, "Accept all")
            and after_accept["consentEvents"][-1]["action"] == "accept"
            and after_accept["title"] == "accepted",
            after_accept,
        )

        reload_page(space)
        text_rejected = call(
            "consent", {"space": space, "action": "reject", "text": "Reject all"}
        )
        check(
            "text target resolves exact visible text",
            text_rejected["clicked"] is True and not has_text(space, "Reject all"),
            text_rejected,
        )

        reload_page(space)
        snapshot = call("snapshot", {"space": space, "limit": 200})
        reject_node = next(
            node for node in snapshot["nodes"] if node.get("name") == "Reject all"
        )
        ref_rejected = call(
            "consent",
            {
                "space": space,
                "action": "reject",
                "ref": reject_node["ref"],
                "revision": snapshot["revision"],
            },
        )
        check(
            "ref target uses the F22 actionable ref",
            ref_rejected["clicked"] is True and not has_text(space, "Reject all"),
            ref_rejected,
        )

        reload_page(space)
        ambiguous = call(
            "consent",
            {"space": space, "action": "reject", "selector": ".cookie-action"},
            ok=False,
        )
        check(
            "ambiguous selector is rejected",
            ambiguous["code"] == "INVALID_CONSENT_TARGET"
            and has_text(space, "Reject all")
            and has_text(space, "Accept all"),
            ambiguous,
        )
        non_actionable_selector = call(
            "consent",
            {"space": space, "action": "reject", "selector": "#content"},
            ok=False,
        )
        non_actionable_text = call(
            "consent",
            {"space": space, "action": "reject", "text": "Article content behind the banner."},
            ok=False,
        )
        check(
            "non-actionable targets are rejected",
            non_actionable_selector["code"] == "INVALID_CONSENT_TARGET"
            and non_actionable_text["code"] == "INVALID_CONSENT_TARGET",
            (non_actionable_selector, non_actionable_text),
        )
        missing = call(
            "consent",
            {"space": space, "action": "reject", "selector": "#missing"},
            ok=False,
        )
        missing_text = call(
            "consent",
            {"space": space, "action": "reject", "text": "No such button"},
            ok=False,
        )
        check(
            "absent targets return CONSENT_TARGET_NOT_FOUND",
            missing["code"] == "CONSENT_TARGET_NOT_FOUND"
            and missing_text["code"] == "CONSENT_TARGET_NOT_FOUND",
            (missing, missing_text),
        )

        claim = call("space.claim", {"space": space, "owner": "consent-test"})
        token = claim["lease"]
        lease_blocked = call(
            "consent",
            {"space": space, "action": "reject", "selector": "#stay"},
            ok=False,
        )
        lease_allowed = call(
            "consent",
            {
                "space": space,
                "action": "reject",
                "selector": "#stay",
                "lease": token,
            },
        )
        call("space.release", {"space": space, "lease": token})
        check(
            "consent is lease-gated",
            lease_blocked["code"] == "LEASE_REQUIRED" and lease_allowed["clicked"] is True,
            (lease_blocked, lease_allowed),
        )

        for _ in range(33):
            call(
                "consent",
                {"space": space, "action": "reject", "selector": "#stay"},
            )
        bounded = call("status", {"space": space})
        check(
            "consent event timeline is bounded",
            len(bounded["consentEvents"]) == 32
            and bounded["consentEventsDropped"] >= 1
            and all(
                {"timestampMs", "action", "target", "url", "navigationId", "result"}
                <= set(event)
                for event in bounded["consentEvents"]
            ),
            bounded,
        )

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
    print("PASS F55 explicit consent")
    shutil.rmtree(session, ignore_errors=True)
    sys.exit(0)


if __name__ == "__main__":
    main()
