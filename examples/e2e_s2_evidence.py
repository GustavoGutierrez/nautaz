#!/usr/bin/env python3
"""F38 evidence replay E2E with real CEF.

Records an evidence timeline (commands, navigation, dialog and console events, frames)
while navigating, filling a password field, clicking and answering a dialog; exports the
bundle (timeline.json + frames + static index.html viewer) and checks ordering, ops,
redaction (the password never reaches any bundle file), frames and the viewer. Then it
feeds the derived re-execution plan to `plan` on a fresh space, and checks limits/drops
and lease gating. Runs on the existing display with --service (no window); never pass
--xephyr in automated runs.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  export DISPLAY=${DISPLAY:-:1}
  python3 examples/e2e_s2_evidence.py $PWD/target/debug/nautaz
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

PASSWORD = "Sup3r-Secret-pw!42"

PAGE = """<!doctype html><meta charset="utf-8"><title>login</title>
<style>body{margin:0;font:16px sans-serif}.f{position:absolute;left:20px;width:200px}</style>
<input class="f" id="user" style="top:20px;height:30px" placeholder="user">
<input class="f" id="pw" type="password" style="top:70px;height:30px" placeholder="password">
<button class="f" id="go" style="top:120px;height:40px">save</button>
<script>
document.getElementById('go').onclick = () => {
  console.error('evidence-console-error');
  alert('saved');
  document.body.style.background = '#0a0';
  document.title = 'done:' + document.getElementById('pw').value.length;
};
</script>"""


class Fixture(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        path = urllib.parse.urlparse(self.path).path
        body = {"/login": PAGE}.get(path)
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
    session = pathlib.Path(f"/tmp/nautaz-e2e-evidence-{os.getpid()}")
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

        def loaded(space):
            def done():
                s = status(space)
                assert s["phase"] != "failed", s
                return s["phase"] == "loaded" and s["url"].endswith("/login")
            assert wait_until(done), "load timeout"
            time.sleep(0.2)

        def title_is(space, title):
            return wait_until(lambda: status(space)["title"] == title, 10)

        def bundle_bytes(directory):
            return b"".join(p.read_bytes() for p in pathlib.Path(directory).rglob("*") if p.is_file())

        caps = call("capabilities")
        check(
            "capabilities advertise evidence (off by default, two replay kinds)",
            "evidence" in caps["commands"]
            and caps["evidence"]["default"] == "off"
            and caps["evidence"]["replayKinds"] == ["visual", "reexecution"]
            and caps["evidence"]["automaticReexecution"] is False,
            caps.get("evidence"),
        )

        space = call("space.create", {"viewport": {"width": 800, "height": 600}})["space"]
        none = call("evidence", {"space": space, "action": "status"}, ok=False)
        check("status without a session is NO_EVIDENCE", none["code"] == "NO_EVIDENCE", none)

        started = call("evidence", {"space": space, "action": "start", "captureFrames": True})
        check(
            "start reports an active session with default limits",
            started["active"] is True
            and started["config"] == {"captureFrames": True, "maxEntries": 2000, "maxFrames": 200, "maxFrameBytes": 64 * 1024 * 1024,
                                   "captureSnapshots": False, "maxSnapshots": 200, "maxSnapshotBytes": 8 * 1024 * 1024}
            and started["counts"]["entries"] == 0,
            started,
        )
        again = call("evidence", {"space": space, "action": "start"}, ok=False)
        check("second start is EVIDENCE_ACTIVE", again["code"] == "EVIDENCE_ACTIVE", again)

        call("navigate", {"space": space, "url": base + "/login"})
        call("wait", {"space": space, "condition": {"kind": "load"}, "timeoutMs": 10000})
        call("wait", {"space": space, "condition": {"kind": "selector", "selector": "#pw"}, "timeoutMs": 10000})
        loaded(space)
        call("click", {"space": space, "x": 120, "y": 85})
        filled = call("fill", {"space": space, "text": PASSWORD})
        call("click", {"space": space, "x": 120, "y": 140})
        dialog = wait_until(lambda: status(space)["dialog"], 10)
        call("dialog", {"space": space, "action": "accept"})
        check("page ran: dialog then title", dialog and title_is(space, f"done:{len(PASSWORD)}"), (dialog, filled))
        time.sleep(0.3)

        stopped = call("evidence", {"space": space, "action": "stop"})
        after = call("evidence", {"space": space, "action": "stop"}, ok=False)
        check(
            "stop freezes the session; a second stop is EVIDENCE_NOT_ACTIVE",
            stopped["active"] is False and stopped["stoppedAt"] and after["code"] == "EVIDENCE_NOT_ACTIVE",
            (stopped, after),
        )
        frozen = stopped["counts"]["entries"]
        call("status", {"space": space})
        check("commands after stop are not recorded",
              call("evidence", {"space": space, "action": "status"})["counts"]["entries"] == frozen)

        exported = call("evidence", {"space": space, "action": "export"})
        bundle = pathlib.Path(exported["dir"])
        timeline_path = pathlib.Path(exported["timeline"])
        viewer_path = pathlib.Path(exported["viewer"])
        check(
            "export writes a bundle under artifacts/evidence with both replay kinds",
            bundle.is_dir()
            and bundle.is_relative_to(session / "artifacts" / "evidence")
            and timeline_path.is_file()
            and viewer_path.is_file()
            and exported["replayKinds"]["visual"]["reExecutes"] is False
            and exported["replayKinds"]["reexecution"]["automatic"] is False,
            exported,
        )
        doc = json.loads(timeline_path.read_text())
        entries = doc["entries"]
        check(
            "timeline.json is versioned and visual",
            doc["schema"] == "nautaz.evidence/v1" and doc["schemaVersion"] == 1 and doc["replayKind"] == "visual",
            {k: doc.get(k) for k in ("schema", "schemaVersion", "replayKind")},
        )
        seqs = [e["seq"] for e in entries]
        times = [e["tMs"] for e in entries]
        check(
            "entries are ordered (seq strictly increasing, tMs monotonic)",
            seqs == sorted(set(seqs)) and times == sorted(times) and len(entries) == frozen,
            (seqs, times),
        )
        ops = [e["op"] for e in entries if e["kind"] == "command" and e["op"] != "status"]
        check(
            "expected commands in order",
            ops == ["navigate", "wait", "wait", "click", "fill", "click", "dialog"],
            ops,
        )
        kinds = {e["kind"] for e in entries}
        dialog_events = [e["data"]["event"] for e in entries if e["kind"] == "dialog"]
        console_errors = [e["data"]["message"] for e in entries if e["kind"] == "console"]
        navigations = [e for e in entries if e["kind"] == "navigation"]
        check(
            "navigation, dialog and console error events are on the timeline",
            {"navigation", "dialog", "console"} <= kinds
            and dialog_events[:2] == ["dialog.opened", "dialog.closed"]
            and any("evidence-console-error" in m for m in console_errors)
            and any(n["data"]["url"].endswith("/login") for n in navigations),
            (kinds, dialog_events, console_errors),
        )
        fill = next(e for e in entries if e.get("op") == "fill")
        check(
            "fill is recorded with redacted text, result code and duration",
            fill["args"]["text"] == "[redacted]" and fill["ok"] is True and fill["code"] == "OK"
            and fill["effects"] is True and isinstance(fill["durationMs"], int),
            fill,
        )
        raw = bundle_bytes(bundle)
        check("the password never reaches any bundle file", PASSWORD.encode() not in raw)

        framed = [e for e in entries if e.get("frame")]
        frame_files = [bundle / e["frame"] for e in framed]
        check(
            "mutating commands got PNG frames inside the bundle",
            len(framed) >= 4
            and all(e["effects"] for e in framed)
            and all(p.is_file() and p.read_bytes()[:8] == b"\x89PNG\r\n\x1a\n" for p in frame_files)
            and doc["counts"]["frames"] == len(framed)
            and len(exported["frames"]) == len(framed)
            and doc["counts"]["frameBytes"] == sum(p.stat().st_size for p in frame_files),
            (len(framed), doc["counts"]),
        )
        html = viewer_path.read_text()
        check(
            "static viewer shows the visual replay with thumbnails and no network",
            "replayKind: visual" in html
            and all(f'src="{e["frame"]}"' in html for e in framed)
            and "<script" not in html
            and "default-src 'none'" in html
            and "http://" not in html.split("<tbody>")[0],
            html[:400],
        )

        re = doc["reexecution"]
        plan_ops = [s["op"] for s in re["plan"]["steps"]]
        check(
            "derived plan: explicit reexecution kind, effects flags, secret placeholder",
            re["replayKind"] == "reexecution"
            and re["automatic"] is False
            and plan_ops == ["navigate", "wait", "wait", "click", "fill", "click"]
            and re["plan"]["steps"][4]["text"] == "${secret_1}"
            and re["secrets"] == [{"name": "secret_1", "valueFromSecret": "secret_1", "kind": "text", "op": "fill", "stepIndex": 4, "sourceSeq": fill["seq"]}]
            and [a["effects"] for a in re["annotations"]] == [True, False, False, True, True, True]
            and any(s["op"] == "dialog" and s["reason"] == "not a plan op" for s in re["skipped"]),
            re,
        )

        # Re-execution is explicit: the user feeds the plan to a fresh space.
        fresh = call("space.create", {"viewport": {"width": 800, "height": 600}})["space"]
        token = call("space.claim", {"space": fresh, "owner": "evidence-test"})["lease"]
        gated = call("evidence", {"space": fresh, "action": "start"}, ok=False)
        ungated = call("evidence", {"space": fresh, "action": "status"}, ok=False)
        call("space.release", {"space": fresh, "lease": token})
        check(
            "start is lease-gated; status is not",
            gated["code"] == "LEASE_REQUIRED" and ungated["code"] == "NO_EVIDENCE",
            (gated, ungated),
        )
        call("policy", {"space": fresh, "dialogs": "accept"})
        plan = dict(re["plan"])
        plan["space"] = fresh
        plan["variables"] = {"secret_1": PASSWORD}
        rerun = call("plan", plan)
        check(
            "derived plan re-runs on a fresh space",
            rerun["completed"] is True
            and rerun["failedSteps"] == 0
            and title_is(fresh, f"done:{len(PASSWORD)}"),
            rerun,
        )

        # Limits: tiny entry/frame budgets are reported, never silent.
        small = call("space.create", {"viewport": {"width": 800, "height": 600}})["space"]
        call("evidence", {"space": small, "action": "start", "captureFrames": True, "maxEntries": 7, "maxFrames": 1})
        call("navigate", {"space": small, "url": base + "/login"})
        call("wait", {"space": small, "condition": {"kind": "load"}, "timeoutMs": 10000})
        for _ in range(3):
            call("click", {"space": small, "x": 120, "y": 35})
            call("press", {"space": small, "key": "Tab"})
        limited = call("evidence", {"space": small, "action": "export"})
        counts = limited["counts"]
        small_doc = json.loads(pathlib.Path(limited["timeline"]).read_text())
        check(
            "entry and frame limits are reported as drops",
            limited["truncated"] is True
            and counts["entries"] == 7
            and counts["droppedEntries"] > 0
            and counts["frames"] == 1
            and counts["droppedFrames"] >= 1
            and counts["frameDropReasons"].get("maxFrames", 0) >= 1
            and len(small_doc["entries"]) == 7
            and small_doc["truncated"] is True,
            counts,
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
    print("PASS F38 evidence replay")
    shutil.rmtree(session, ignore_errors=True)
    sys.exit(0)


if __name__ == "__main__":
    main()
