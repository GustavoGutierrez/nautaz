#!/usr/bin/env python3
"""Spec 014 E2E: `activity`, the per-space log of commands answered and page events (real CEF).

Starts `nautaz serve --headless` (default, no display) or, with `--window`, the desktop
window with its own `--socket` on the existing display (optionally on `--monitor NAME`,
never stealing focus), and checks:
  - A1 `capabilities.commands` lists `activity`; `capabilities.activity` describes it.
  - A2 commands of a space are recorded with method, outcome, error code, duration and
       source (`socket`; `stdin` through a `--service` process or the window's stdin; `ui`
       for the window's own focus action).
  - A3 nothing secret is kept: no parameters, typed password, URL token, dialog text,
       download name, file chooser path or consent text.
  - A4 page events: navigation (start/commit/finish with the engine time), dialog, popup,
       download (once finished), file chooser and consent.
  - A5 `kinds` filter, `since`/`nextCursor`/`more` paging, `limit`, typed errors.
  - A6 reading `activity` is never recorded; a closed space has no log.
  - A7 MCP `inspect` `activity` returns the same entries.
  - A8 with `--window`: the inspector's Actividad tab shows the same number of entries
       (`ui.view`), and `--shot PATH` captures the window with that tab open.

Local fixtures only (127.0.0.1), no internet. Never uses Xephyr.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s3_activity.py $PWD/target/debug/nautaz
  DISPLAY=:0 python3 examples/e2e_s3_activity.py $PWD/target/debug/nautaz --window --monitor DP-1
"""
import argparse
import http.server
import json
import os
import pathlib
import queue
import shutil
import socket
import subprocess
import tempfile
import threading
import time

PASSWORD = "Tr0ub4dor-activity-SECRET"
TOKEN = "tok-activity-SECRET"
DIALOG = "dialog-text-SECRET"
DOWNLOAD = "private-download-SECRET.bin"

PAGE = f"""<!doctype html><html lang="en"><meta charset="utf-8"><title>Activity fixture</title>
<style>body{{margin:0;font:14px sans-serif}} .b{{position:absolute;left:20px;width:220px;height:36px}}</style>
<input class="b" id="pw" type="password" style="top:20px">
<button class="b" id="alert" style="top:70px" onclick="alert('{DIALOG}')">alert</button>
<button class="b" id="pop" style="top:120px" onclick="window.open('/popup','_blank')">popup</button>
<a class="b" id="dl" style="top:170px;display:block" href="/file.bin" download="{DOWNLOAD}">download</a>
<input class="b" id="file" type="file" style="top:220px">
<button class="b" id="reject" style="top:270px" onclick="this.textContent='rejected'">Reject all cookies</button>
"""
POPUP = "<!doctype html><title>Popup</title><p>popup</p>"


class Results:
    def __init__(self):
        self.passed = self.failed = 0

    def check(self, name, condition, detail=""):
        if condition:
            self.passed += 1
        else:
            self.failed += 1
        suffix = f"  [{str(detail)[:600]}]" if detail and not condition else ""
        print(("PASS " if condition else "FAIL ") + name + suffix, flush=True)
        return bool(condition)


def serve():
    class Handler(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            path = self.path.split("?")[0]
            if path == "/file.bin":
                body, kind = b"x" * 2048, "application/octet-stream"
            elif path == "/popup":
                body, kind = POPUP.encode(), "text/html; charset=utf-8"
            elif path == "/page":
                body, kind = PAGE.encode(), "text/html; charset=utf-8"
            else:
                self.send_response(404)
                self.end_headers()
                return
            self.send_response(200)
            self.send_header("Content-Type", kind)
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def log_message(self, *_):
            pass

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server


class App:
    """`serve --headless` or the desktop window, reached over its socket (and stdin)."""

    def __init__(self, binary, work, env, window, monitor):
        self.sock = work / "a.sock"
        if window:
            args = [binary, "--socket", str(self.sock)] + (["--monitor", monitor] if monitor else [])
        else:
            args = [binary, "serve", "--headless", "--socket", str(self.sock)]
        self.process = subprocess.Popen(args, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                        stderr=open(work / "nautaz.err", "wb"), text=True,
                                        bufsize=1, env=env)
        self.replies = queue.Queue()
        self.counter = 0
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self):
        for line in self.process.stdout:
            try:
                self.replies.put(json.loads(line))
            except ValueError:
                pass

    def stdin(self, method, params=None, timeout=60):
        self.counter += 1
        request = {"id": str(self.counter), "method": method, "params": params or {}}
        self.process.stdin.write(json.dumps(request) + "\n")
        self.process.stdin.flush()
        while True:
            reply = self.replies.get(timeout=timeout)
            if reply.get("id") == str(self.counter):
                return reply

    def raw(self, method, params=None, timeout=60):
        request = {"id": "a", "method": method}
        if params is not None:
            request["params"] = params
        with socket.socket(socket.AF_UNIX) as s:
            s.settimeout(timeout)
            s.connect(str(self.sock))
            s.sendall((json.dumps(request) + "\n").encode())
            data = b""
            while not data.endswith(b"\n"):
                chunk = s.recv(1 << 20)
                if not chunk:
                    break
                data += chunk
        return json.loads(data)

    def call(self, method, params=None, timeout=60):
        reply = self.raw(method, params, timeout)
        assert reply["ok"], (method, params, reply)
        return reply["result"]

    def wait_ready(self, timeout=40):
        end = time.monotonic() + timeout
        while time.monotonic() < end:
            if self.process.poll() is not None:
                return False
            try:
                if self.raw("capabilities", timeout=5).get("ok"):
                    return True
            except OSError:
                pass
            time.sleep(0.2)
        return False

    def stop(self):
        if self.process.poll() is None:
            try:
                self.raw("shutdown", timeout=15)
            except Exception:  # noqa: BLE001
                pass
            try:
                self.process.wait(timeout=15)
            except subprocess.TimeoutExpired:
                self.process.kill()


def wait_for(predicate, timeout=10.0):
    end = time.monotonic() + timeout
    value = None
    while time.monotonic() < end:
        value = predicate()
        if value:
            return value
        time.sleep(0.2)
    return value


def entries(app, space, **query):
    return app.call("activity", {"space": space, **query})["entries"]


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    parser.add_argument("--window", action="store_true")
    parser.add_argument("--monitor")
    parser.add_argument("--shot")
    options = parser.parse_args()
    binary = os.path.abspath(options.binary)
    r = Results()
    work = pathlib.Path(tempfile.mkdtemp(prefix="nz-act-"))
    os.chmod(work, 0o700)
    env = dict(os.environ, NAUTAZ_ARTIFACTS=str(work / "artifacts"),
               NAUTAZ_CONFIG_DIR=str(work / "config"), NAUTAZ_DOWNLOADS=str(work / "downloads"),
               NAUTAZ_UPLOADS=str(work / "uploads"))
    libdir = os.path.dirname(binary)
    if os.path.exists(os.path.join(libdir, "libcef.so")):
        env["LD_LIBRARY_PATH"] = libdir + os.pathsep + env.get("LD_LIBRARY_PATH", "")
    if options.window and not env.get("DISPLAY"):
        print("GAP --window needs DISPLAY")
        return 2
    if not options.window:
        for name in ("DISPLAY", "WAYLAND_DISPLAY"):
            env.pop(name, None)
    server = serve()
    base = f"http://127.0.0.1:{server.server_address[1]}"
    app = App(binary, work, env, options.window, options.monitor)
    try:
        if not app.wait_ready():
            raise SystemExit(f"nautaz did not start; see {work / 'nautaz.err'}")
        caps = app.call("capabilities")
        cap = caps.get("activity", {})
        r.check("A1 capabilities.commands lists activity", "activity" in caps.get("commands", []))
        r.check("A1 capabilities.activity kinds/sources/limits",
                cap.get("kinds") == ["command", "navigation", "dialog", "popup", "download", "fileChooser", "consent", "login", "handoff"]
                and cap.get("sources") == ["socket", "stdin", "ui", "group"] and cap.get("maxLimit") == 500
                and cap.get("parameters") is False
                and cap.get("provenance") == ["client", "via", "connection"]
                and "group" in cap.get("via", []), cap)

        started = int(time.time() * 1000)
        space = app.call("space.create", {"viewport": {"width": 900, "height": 600}})["space"]
        app.call("policy", {"space": space, "dialogs": "accept", "popups": "child", "downloads": "allow"})
        app.call("navigate", {"space": space, "url": f"{base}/page?token={TOKEN}"})
        app.call("wait", {"space": space, "condition": {"kind": "load"}, "timeoutMs": 15000})
        app.call("click", {"space": space, "x": 120, "y": 38})
        app.call("type", {"space": space, "text": PASSWORD})
        miss = app.raw("click", {"space": space, "ref": "r999999"})
        r.check("A2 a failing command answers an error", not miss["ok"], miss)
        app.call("click", {"space": space, "x": 120, "y": 88})          # alert (policy accept)
        app.call("click", {"space": space, "x": 120, "y": 138})         # popup (child space)
        app.call("click", {"space": space, "x": 120, "y": 188})         # download (allowed)
        app.call("click", {"space": space, "x": 120, "y": 238})         # file chooser (not armed)
        app.call("consent", {"space": space, "action": "reject", "selector": "#reject"})
        wait_for(lambda: any(d.get("state") != "inProgress" for d in app.call("status", {"space": space}).get("downloads", [])))
        wait_for(lambda: app.call("status", {"space": space}).get("fileChooserEvents"), 5)

        result = app.call("activity", {"space": space, "limit": 500})
        log = result["entries"]
        commands = [e for e in log if e["kind"] == "command"]
        methods = [e["method"] for e in commands]
        r.check("A2 commands recorded in order", methods[:8] == ["space.create", "policy", "navigate", "wait", "click", "type", "click", "click"], methods)
        r.check("A2 every command has ok/code/durationMs/source/atMs",
                all({"ok", "code", "durationMs", "source", "atMs", "seq"} <= set(e) for e in commands)
                and all(e["source"] == "socket" for e in commands), commands[:3])
        failed = [e for e in commands if not e["ok"]]
        r.check("A2 failed command keeps its code only", len(failed) == 1 and failed[0]["code"]
                and failed[0]["method"] == "click" and "message" not in failed[0], failed)
        r.check("A2 times within the run", all(started - 1000 <= e["atMs"] <= time.time() * 1000 + 1000 for e in log),
                [e["atMs"] for e in log][:5])
        dumped = json.dumps(result)
        leaked = [s for s in (PASSWORD, TOKEN, DIALOG, DOWNLOAD, "Reject all", "#reject", "fakepath") if s in dumped]
        r.check("A3 no parameters, typed text, token, dialog text, file names or consent text", not leaked, leaked)
        r.check("A3 no params field on any entry", all("params" not in e and "text" not in e for e in log))

        kinds = {e["kind"] for e in log}
        navs = [e for e in log if e["kind"] == "navigation"]
        r.check("A4 navigation start/commit/finish with engine time",
                [n["type"] for n in navs][:3] == ["start", "commit", "finish"]
                and all(n["atMs"] >= started - 1000 for n in navs)
                and "redacted" in navs[0]["url"] and TOKEN not in navs[0]["url"], navs[:3])
        dialog = next((e for e in log if e["kind"] == "dialog"), {})
        r.check("A4 dialog event (type, policy, outcome; no text)", dialog.get("type") == "alert"
                and dialog.get("policy") == "accept" and "message" not in dialog, dialog)
        popup = next((e for e in log if e["kind"] == "popup"), {})
        r.check("A4 popup event with child space", popup.get("result") == "child" and popup.get("childSpace"), popup)
        download = next((e for e in log if e["kind"] == "download"), {})
        r.check("A4 download once finished (state, bytes, no file name)",
                download.get("state") in ("complete", "completed") and download.get("receivedBytes") == 2048
                and "filename" not in download and "path" not in download, download)
        chooser = next((e for e in log if e["kind"] == "fileChooser"), {})
        r.check("A4 file chooser (cancelled, not armed; file count only)",
                chooser.get("result") == "cancelled" and chooser.get("files") == 0, chooser)
        consent = next((e for e in log if e["kind"] == "consent"), {})
        r.check("A4 consent (action, target kind, result)", consent.get("action") == "reject"
                and consent.get("target") == "selector", consent)
        r.check("A4 all seven kinds present", kinds == {"command", "navigation", "dialog", "popup", "download", "fileChooser", "consent"}, kinds)
        again = app.call("activity", {"space": space, "limit": 500})
        r.check("A4 events are not duplicated by a second read", len(again["entries"]) == len(log)
                and [e["seq"] for e in again["entries"]] == [e["seq"] for e in log])

        only = entries(app, space, kinds=["dialog", "popup"], limit=500)
        r.check("A5 kinds filter", only and {e["kind"] for e in only} == {"dialog", "popup"}, only)
        first = app.call("activity", {"space": space, "since": 0, "limit": 3})
        rest = app.call("activity", {"space": space, "since": first["nextCursor"], "limit": 500})
        r.check("A5 since/nextCursor pages forward without overlap",
                len(first["entries"]) == 3 and first["more"] is True
                and [e["seq"] for e in first["entries"] + rest["entries"]] == [e["seq"] for e in log], (first["nextCursor"], len(rest["entries"])))
        latest = app.call("activity", {"space": space, "limit": 2})
        r.check("A5 without since: the latest `limit`", [e["seq"] for e in latest["entries"]] == [e["seq"] for e in log[-2:]]
                and latest["more"] is True)
        app.call("status", {"space": space})
        newer = app.call("activity", {"space": space, "since": log[-1]["seq"]})
        r.check("A5 a later command appears after the cursor", [e["method"] for e in newer["entries"] if e["kind"] == "command"] == ["status"], newer)
        for params, code in (({"space": space, "limit": 0}, "INVALID_ARGUMENT"),
                             ({"space": space, "kinds": ["params"]}, "INVALID_ARGUMENT")):
            bad = app.raw("activity", params)
            r.check(f"A5 {list(params)[-1]} rejected with {code}", not bad["ok"] and bad["error"]["code"] == code, bad)
        unknown = app.raw("activity", {"space": "no-such-space"})
        r.check("A5 unknown space is an error", not unknown["ok"], unknown)

        reads = [e for e in entries(app, space, kinds=["command"], limit=500) if e["method"] == "activity"]
        r.check("A6 reading activity is never recorded", not reads)

        mcp = subprocess.Popen([binary, "mcp", "--socket", str(app.sock)], stdin=subprocess.PIPE,
                               stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, env=env)

        def rpc(i, method, params):
            mcp.stdin.write(json.dumps({"jsonrpc": "2.0", "id": i, "method": method, "params": params}) + "\n")
            mcp.stdin.flush()
            return json.loads(mcp.stdout.readline())

        rpc(1, "initialize", {"protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": {"name": "e2e", "version": "1"}})
        tools = rpc(2, "tools/list", {})
        inspect = next(t for t in tools["result"]["tools"] if t["name"] == "inspect")
        r.check("A7 MCP inspect lists the activity action", "activity" in inspect["inputSchema"]["properties"]["action"]["enum"])
        reply = rpc(3, "tools/call", {"name": "inspect", "arguments": {"action": "activity", "space": space, "kinds": ["command"], "limit": 5}})
        content = reply.get("result", {}).get("structuredContent") or json.loads(reply["result"]["content"][0]["text"])
        mcp_entries = content.get("entries") or content.get("result", {}).get("entries", [])
        r.check("A7 MCP inspect activity returns command entries", not reply["result"].get("isError")
                and len(mcp_entries) == 5 and all(e["kind"] == "command" for e in mcp_entries), reply)
        mcp.stdin.close()
        mcp.wait(timeout=10)

        if options.window:
            # stdin source (the window keeps reading stdin) and the window's own action.
            reply = app.stdin("status", {"space": space})
            r.check("A2 window stdin command answered", reply.get("ok"), reply)
            app.stdin("ui.layout", {"action": "maximize", "space": space})
            app.stdin("ui.layout", {"action": "restore"})
            sources = {(e["method"], e["source"]) for e in entries(app, space, kinds=["command"], limit=500)}
            r.check("A2 sources stdin and ui recorded", ("status", "stdin") in sources and ("layout", "ui") in sources, sources)
            app.stdin("ui.view", {"select": space, "inspector": {"open": True, "tab": "activity"}})
            total = app.call("activity", {"space": space, "limit": 500})["total"]
            shown = wait_for(lambda: (lambda v: v if v["inspector"]["activity"] == total else None)(
                app.stdin("ui.view")["result"]), 5)
            view = app.stdin("ui.view")["result"]["inspector"]
            r.check("A8 Actividad tab shows the same entries as `activity`", shown and view["activity"] == total,
                    (view.get("activity"), total))
            if options.shot:
                time.sleep(1.0)
                wid = subprocess.run(["xdotool", "search", "--pid", str(app.process.pid), "--name", "Nautaz"],
                                     capture_output=True, text=True).stdout.split()
                if wid:
                    subprocess.run(["import", "-window", wid[-1], options.shot], check=False)
                    print("shot:", options.shot)
        else:
            # stdin source through a `--service` process (JSONL on stdin).
            service = subprocess.Popen([binary, "--service", "--headless"], stdin=subprocess.PIPE,
                                       stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, env=env)

            def send(i, method, params):
                service.stdin.write(json.dumps({"id": str(i), "method": method, "params": params}) + "\n")
                service.stdin.flush()
                return json.loads(service.stdout.readline())

            own = send(1, "space.create", {})["result"]["space"]
            send(2, "status", {"space": own})
            act = send(3, "activity", {"space": own, "kinds": ["command"]})
            got = [(e["method"], e["source"]) for e in act["result"]["entries"]]
            r.check("A2 stdin source in --service", got == [("space.create", "stdin"), ("status", "stdin")], act)
            send(4, "shutdown", {})
            service.stdin.close()
            try:
                service.wait(timeout=20)
            except subprocess.TimeoutExpired:
                service.kill()

        child = popup.get("childSpace")
        if child:
            app.call("space.close", {"space": child})
            closed = app.raw("activity", {"space": child})
            r.check("A6 a closed space has no log", not closed["ok"], closed)
    finally:
        app.stop()
        server.shutdown()
    print(f"\n{r.passed} PASS / {r.failed} FAIL")
    if r.failed == 0:
        shutil.rmtree(work, ignore_errors=True)
    else:
        print("logs kept at", work)
    return 0 if r.failed == 0 else 1


if __name__ == "__main__":
    raise SystemExit(main())
