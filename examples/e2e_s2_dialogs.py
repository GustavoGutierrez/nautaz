#!/usr/bin/env python3
"""F36 JavaScript dialogs and popups E2E with real CEF.

Covers alert, confirm accept/dismiss, prompt with text/default/dismiss, NO_DIALOG,
probe fail-fast (DIALOG_OPEN), auto accept/dismiss policies, manual timeout,
beforeunload, window.open and target=_blank under child/sameSpace/block, blank
popups and the 8-space limit. Runs on the existing display with --service (no
window); never pass --xephyr in automated runs.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  export DISPLAY=${DISPLAY:-:1}
  python3 examples/e2e_s2_dialogs.py $PWD/target/debug/nautaz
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

BUTTONS = ["alert", "confirm", "prompt", "open", "blank", "openblank", "arm"]

PAGE = """<!doctype html><meta charset="utf-8"><title>dialogs</title>
<style>
body{margin:0;font:16px sans-serif}
.b{position:absolute;left:20px;width:200px;height:40px}
</style>
<button class="b" id="alert" style="top:20px">alert</button>
<button class="b" id="confirm" style="top:70px">confirm</button>
<button class="b" id="prompt" style="top:120px">prompt</button>
<button class="b" id="open" style="top:170px">window.open</button>
<a class="b" id="blank" style="top:220px;display:block;background:#ddd" href="/target?via=link" target="_blank">blank link</a>
<button class="b" id="openblank" style="top:270px">open empty</button>
<button class="b" id="arm" style="top:320px">arm beforeunload</button>
<script>
const $ = (id) => document.getElementById(id);
$('alert').onclick = () => { alert('hello alert'); document.title = 'alert:done'; };
$('confirm').onclick = () => { document.title = 'confirm:' + confirm('sure?'); };
$('prompt').onclick = () => { document.title = 'prompt:' + prompt('name?', 'anon'); };
$('open').onclick = () => { const w = window.open('/target?via=open', '_blank'); document.title = 'opened:' + (w === null); };
$('openblank').onclick = () => { window.open(''); };
$('arm').onclick = () => {
  window.onbeforeunload = (event) => { event.preventDefault(); event.returnValue = 'leave?'; return 'leave?'; };
  document.title = 'armed';
};
</script>"""

TARGET = """<!doctype html><meta charset="utf-8"><title>target</title><p>popup target</p>"""


class Fixture(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        path = urllib.parse.urlparse(self.path).path
        body = {"/dialogs": PAGE, "/target": TARGET}.get(path)
        if body is None:
            self.send_response(404)
            self.end_headers()
            return
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.end_headers()
        self.wfile.write(body.encode())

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
    parser.add_argument("--display")
    args = parser.parse_args()

    binary = pathlib.Path(args.binary).resolve()
    session = pathlib.Path(f"/tmp/nautaz-e2e-dialogs-{os.getpid()}")
    session.mkdir(mode=0o700)
    for sub in ("home", "tmp", "artifacts"):
        (session / sub).mkdir()
    print(f"session: {session}")

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Fixture)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    base = f"http://127.0.0.1:{server.server_port}"
    app = None
    results = []

    def check(name, condition, detail=""):
        results.append((name, bool(condition)))
        print(("PASS " if condition else "FAIL ") + name + (f"  [{detail}]" if detail and not condition else ""))

    try:
        display = args.display or os.environ.get("DISPLAY")
        if not display:
            raise SystemExit("no display: export DISPLAY or pass --display")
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

        def status(space):
            return call("status", {"space": space})

        def loaded(space, suffix="/dialogs"):
            def done():
                s = status(space)
                assert s["phase"] != "failed", s
                return s["phase"] == "loaded" and s["url"].split("?")[0].endswith(suffix)
            assert wait_until(done), f"load timeout {suffix}"
            time.sleep(0.2)

        def load(space):
            call("navigate", {"space": space, "url": base + "/dialogs"})
            loaded(space)

        def press(space, name):
            index = BUTTONS.index(name)
            return call("click", {"space": space, "x": 120, "y": 40 + index * 50})

        def title_is(space, title):
            return wait_until(lambda: status(space)["title"] == title, 10)

        def pending(space):
            return wait_until(lambda: status(space)["dialog"], 10)

        def last_popup(space, count):
            return wait_until(
                lambda: (lambda s: s["popupEvents"][-1] if len(s["popupEvents"]) >= count else None)(status(space)),
                10,
            )

        caps = call("capabilities")
        check(
            "capabilities advertise dialog/policy and F36 defaults",
            "dialog" in caps["commands"]
            and "policy" in caps["commands"]
            and caps["dialogs"]["default"] == "manual"
            and caps["popups"]["default"] == "child"
            and caps["popups"]["openerScripting"] is False,
            caps,
        )

        space = call("space.create", {"viewport": {"width": 800, "height": 600}})["space"]
        load(space)
        initial = status(space)
        check(
            "default policies manual/child with no dialog",
            # F35 added download keys to `policies` later; compare the F36 subset only.
            {k: initial["policies"].get(k) for k in ("dialogs", "dialogTimeoutMs", "popups")}
            == {"dialogs": "manual", "dialogTimeoutMs": 30000, "popups": "child"}
            and initial["dialog"] is None
            and initial["dialogEvents"] == []
            and initial["popupEvents"] == []
            and initial["openerSpace"] is None,
            initial,
        )
        no_dialog = call("dialog", {"space": space, "action": "accept"}, ok=False)
        check("dialog without pending returns NO_DIALOG", no_dialog["code"] == "NO_DIALOG", no_dialog)

        # alert under manual policy
        started = time.monotonic()
        press(space, "alert")
        click_elapsed = time.monotonic() - started
        dialog = pending(space)
        check(
            "alert is held and exposed in status",
            dialog
            and dialog["type"] == "alert"
            and dialog["message"] == "hello alert"
            and dialog["url"].startswith(base)
            and dialog["openedAt"] > 0
            and dialog["timeoutAt"] - dialog["openedAt"] == 30000
            and click_elapsed < 5,
            (dialog, click_elapsed),
        )
        started = time.monotonic()
        blocked_probe = call("snapshot", {"space": space}, ok=False)
        check(
            "probes fail fast with DIALOG_OPEN while a dialog blocks",
            blocked_probe["code"] == "DIALOG_OPEN" and time.monotonic() - started < 2,
            blocked_probe,
        )
        answered = call("dialog", {"space": space, "action": "accept"})
        events = status(space)["dialogEvents"]
        check(
            "accept alert resumes the page and records opened/closed",
            answered["dialog"]["outcome"] == "accepted"
            and title_is(space, "alert:done")
            and [e["event"] for e in events[-2:]] == ["dialog.opened", "dialog.closed"]
            and events[-1]["outcome"] == "accepted"
            and events[-1]["type"] == "alert"
            and status(space)["dialog"] is None,
            (answered, events),
        )

        # confirm accept / dismiss
        press(space, "confirm")
        confirm = pending(space)
        call("dialog", {"space": space, "action": "accept"})
        check("confirm accept returns true", confirm and confirm["type"] == "confirm" and title_is(space, "confirm:true"), confirm)
        press(space, "confirm")
        pending(space)
        call("dialog", {"space": space, "action": "dismiss"})
        check("confirm dismiss returns false", title_is(space, "confirm:false"), status(space)["title"])

        # prompt
        press(space, "prompt")
        prompt = pending(space)
        call("dialog", {"space": space, "action": "accept", "promptText": "hola Nautaz"})
        check(
            "prompt accept with promptText",
            prompt and prompt["type"] == "prompt" and prompt["defaultPrompt"] == "anon"
            and title_is(space, "prompt:hola Nautaz"),
            (prompt, status(space)["title"]),
        )
        press(space, "prompt")
        pending(space)
        call("dialog", {"space": space, "action": "accept"})
        check("prompt accept without text uses defaultPrompt", title_is(space, "prompt:anon"), status(space)["title"])
        press(space, "prompt")
        pending(space)
        call("dialog", {"space": space, "action": "dismiss"})
        check("prompt dismiss returns null", title_is(space, "prompt:null"), status(space)["title"])
        bad = call("dialog", {"space": space, "action": "dismiss", "promptText": "x"}, ok=False)
        check("promptText with dismiss is INVALID_ARGUMENT", bad["code"] == "INVALID_ARGUMENT", bad)

        # auto policies
        policy = call("policy", {"space": space, "dialogs": "accept"})
        press(space, "confirm")
        auto_accept = title_is(space, "confirm:true")
        after = status(space)
        check(
            "dialogs=accept answers immediately",
            policy["policies"]["dialogs"] == "accept"
            and auto_accept
            and after["dialog"] is None
            and after["dialogEvents"][-1]["outcome"] == "accepted"
            and after["dialogEvents"][-1]["policy"] == "accept",
            after["dialogEvents"][-2:],
        )
        call("policy", {"space": space, "dialogs": "dismiss"})
        press(space, "confirm")
        check("dialogs=dismiss answers immediately", title_is(space, "confirm:false") and status(space)["dialog"] is None)

        # manual timeout
        call("policy", {"space": space, "dialogs": "manual", "dialogTimeoutMs": 500})
        press(space, "alert")
        pending(space)
        expired = wait_until(lambda: status(space)["dialog"] is None, 5)
        check(
            "manual dialog auto-dismisses after dialogTimeoutMs",
            expired
            and status(space)["dialogEvents"][-1]["outcome"] == "timeout"
            and title_is(space, "alert:done"),
            status(space)["dialogEvents"][-2:],
        )
        call("policy", {"space": space, "dialogTimeoutMs": 30000})
        invalid = call("policy", {"space": space, "popups": "tab"}, ok=False)
        check("invalid policy is INVALID_ARGUMENT", invalid["code"] == "INVALID_ARGUMENT", invalid)

        # beforeunload
        press(space, "arm")
        title_is(space, "armed")
        call("navigate", {"space": space, "url": base + "/target?via=leave"})
        unload = pending(space)
        check("beforeunload is held as a dialog", unload and unload["type"] == "beforeunload", (unload, status(space)))
        if unload:
            call("dialog", {"space": space, "action": "accept"})
            loaded(space, "/target")
            check("accepting beforeunload lets the navigation proceed", status(space)["url"].endswith("/target?via=leave"))
        load(space)

        # popups: child (default)
        spaces_before = len(call("space.list"))
        press(space, "open")
        child_event = last_popup(space, 1)
        child = child_event and child_event.get("childSpace")
        child_ok = False
        if child:
            loaded(child, "/target")
            child_status = status(child)
            child_ok = child_status["openerSpace"] == space and child_status["url"].endswith("/target?via=open")
        check(
            "window.open under child creates a child space with opener metadata",
            child_event
            and child_event["result"] == "child"
            and child_event["policy"] == "child"
            and child_event["url"].endswith("/target?via=open")
            and child_event["userGesture"] is True
            and child_ok
            and len(call("space.list")) == spaces_before + 1
            and title_is(space, "opened:true"),
            child_event,
        )
        press(space, "blank")
        link_event = last_popup(space, 2)
        link_child = link_event and link_event.get("childSpace")
        if link_child:
            loaded(link_child, "/target")
        check(
            "target=_blank link under child creates a child space",
            link_event and link_event["result"] == "child" and link_child
            and status(link_child)["url"].endswith("/target?via=link"),
            link_event,
        )
        press(space, "openblank")
        blank_event = last_popup(space, 3)
        check(
            "empty window.open is reported as BLANK_POPUP",
            blank_event and blank_event["result"] == "blocked" and blank_event["reason"] == "BLANK_POPUP",
            blank_event,
        )

        # popups: block
        call("policy", {"space": space, "popups": "block"})
        count = len(call("space.list"))
        press(space, "open")
        block_event = last_popup(space, 4)
        check(
            "popups=block only emits the event",
            block_event and block_event["result"] == "blocked"
            and block_event["reason"] == "POLICY_BLOCK"
            and block_event["childSpace"] is None
            and len(call("space.list")) == count,
            block_event,
        )

        # popups: sameSpace
        call("policy", {"space": space, "popups": "sameSpace"})
        press(space, "blank")
        same_event = last_popup(space, 5)
        loaded(space, "/target")
        check(
            "popups=sameSpace navigates the opener",
            same_event and same_event["result"] == "sameSpace"
            and status(space)["url"].endswith("/target?via=link")
            and len(call("space.list")) == count,
            same_event,
        )

        # space limit
        load(space)
        call("policy", {"space": space, "popups": "child"})
        while len(call("space.list")) < 8:
            call("space.create", {"viewport": {"width": 400, "height": 300}})
        press(space, "open")
        limit_event = last_popup(space, 6)
        check(
            "child popup at the 8-space limit is blocked with SPACE_LIMIT",
            limit_event and limit_event["result"] == "blocked"
            and limit_event["reason"] == "SPACE_LIMIT"
            and len(call("space.list")) == 8,
            limit_event,
        )

        # lease gating
        token = call("space.claim", {"space": space, "owner": "dialogs-test"})["lease"]
        gated = call("policy", {"space": space, "dialogs": "accept"}, ok=False)
        gated_dialog = call("dialog", {"space": space, "action": "accept"}, ok=False)
        allowed = call("dialog", {"space": space, "action": "accept", "lease": token}, ok=False)
        call("space.release", {"space": space, "lease": token})
        check(
            "dialog and policy are lease-gated",
            gated["code"] == "LEASE_REQUIRED"
            and gated_dialog["code"] == "LEASE_REQUIRED"
            and allowed["code"] == "NO_DIALOG",
            (gated, gated_dialog, allowed),
        )

        call("shutdown")
        app.wait(timeout=20)
        check("clean shutdown", app.returncode == 0, app.returncode)
        app = None
    finally:
        terminate(app, "nautaz")
        server.shutdown()
        server.server_close()
        for pid_file in session.glob("*.pid"):
            pid_file.unlink()

    failed = [name for name, ok in results if not ok]
    print(f"\n{len(results) - len(failed)}/{len(results)} checks passed")
    if failed:
        print("evidence kept at", session)
        sys.exit(1)
    print("PASS F36 dialogs/popups")
    shutil.rmtree(session, ignore_errors=True)
    sys.exit(0)


if __name__ == "__main__":
    main()
