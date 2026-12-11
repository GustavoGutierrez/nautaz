#!/usr/bin/env python3
"""Spec 053 E2E: handing the page to a person and named spaces (real CEF, headless).

Starts `nautaz serve --headless` (no window) with an isolated HOME/XDG and a local fixture
(127.0.0.1, no external network) whose button counts clicks on the server, and checks:
  N   names: create {name}, SPACE_NAME_TAKEN, reuse, `spaceName` and `space:"@name"` in any
      command, `status`/`space.list` show the name, a name grants nothing (lease intact),
      closing frees it.
  C   capabilities: `handoff` (window false) and `spaceNames`.
  D2  without a window a request is NO_DESKTOP unless allowHeadless.
  H01 request: sanitized reason, requester and time in `status.handoff`.
  H02 acting commands are HANDOFF_PENDING (reason, elapsedMs) with no effect on the page
      (the server's click counter does not move); reads still answer.
  H06 transitions: take/return by the CLI, cancel only while requested, HANDOFF_STATE.
  H04 `wait {kind:"handoff"}` parks: the daemon keeps answering, the CLI returns it and the
      wait answers returnedBy/durationMs/navigated/url; `cancel` ends it in ~0.1 s; timeout.
  D3  a request under a lease is withdrawn when the lease ends.
  H03/H09 MCP: act handoff request works, return is HANDOFF_RETURN_FORBIDDEN, acting is
      HANDOFF_PENDING; run with a handoff step and the CLI plan stop with PLAN_HANDOFF and
      the remaining steps.
  H10 Gherkin «a person …»/«una persona …»: --list-steps, --dry-run, suggest, and --ci fails
      at once with class infrastructure (exit 3).
  H05/H11 activity has handoff entries; evidence timeline and the report show the handoff
      with its reason and duration.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s3_handoff053.py $PWD/target/debug/nautaz
"""
import argparse
import http.server
import json
import os
import pathlib
import socket
import subprocess
import tempfile
import threading
import time

PAGE = b"""<!doctype html><html lang="en"><meta charset="utf-8"><title>checkout</title>
<body style="margin:0;font:14px sans-serif"><h1>Checkout</h1>
<button id="pay" style="position:absolute;left:20px;top:80px;width:160px;height:40px"
 onclick="fetch('/hit')">Pay</button>"""

HITS = {"count": 0}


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


def serve_fixture():
    class Handler(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            path = self.path.split("?")[0]
            if path == "/hit":
                HITS["count"] += 1
                body = b"ok"
            else:
                body = PAGE
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def log_message(self, *_):
            pass

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server


class Daemon:
    def __init__(self, binary, work, env):
        self.binary, self.env, self.work = binary, env, work
        self.sock = work / "n.sock"
        self.process = subprocess.Popen(
            [binary, "serve", "--headless", "--socket", str(self.sock)],
            stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
            stderr=open(work / "daemon.err", "wb"), env=env)
        deadline = time.time() + 60
        while time.time() < deadline and not self.sock.exists():
            time.sleep(0.1)

    def raw(self, method, params=None, client=None, timeout=60):
        request = {"id": "e2e", "method": method}
        if params is not None:
            request["params"] = params
        if client is not None:
            request["client"] = client
        with socket.socket(socket.AF_UNIX) as s:
            s.settimeout(timeout)
            s.connect(str(self.sock))
            s.sendall((json.dumps(request) + "\n").encode())
            data = b""
            while not data.endswith(b"\n"):
                chunk = s.recv(65536)
                if not chunk:
                    break
                data += chunk
        return json.loads(data)

    def cli(self, method, params=None):
        args = [self.binary, "cli", method] + ([json.dumps(params)] if params is not None else [])
        args += ["--socket", str(self.sock)]
        done = subprocess.run(args, capture_output=True, text=True, env=self.env, timeout=120)
        try:
            return json.loads(done.stdout.strip().splitlines()[-1])
        except (ValueError, IndexError):
            return {"stdout": done.stdout, "stderr": done.stderr}

    def gherkin(self, *args, socket_arg=True):
        argv = [self.binary, "gherkin", *args]
        if socket_arg:
            argv += ["--socket", str(self.sock)]
        return subprocess.run(argv, capture_output=True, text=True, env=self.env, timeout=120)

    def stop(self):
        try:
            self.raw("shutdown", timeout=20)
        except OSError:
            pass
        try:
            self.process.wait(timeout=30)
        except subprocess.TimeoutExpired:
            self.process.kill()


class Mcp:
    def __init__(self, binary, sock, env):
        self.process = subprocess.Popen(
            [binary, "mcp", "--socket", str(sock)], stdin=subprocess.PIPE,
            stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, bufsize=1, env=env)
        self.counter = 0
        init = self.rpc("initialize", {"protocolVersion": "2025-11-25", "capabilities": {},
                                       "clientInfo": {"name": "claude-code", "version": "9.9"}})
        assert "result" in init, init

    def rpc(self, method, params):
        self.counter += 1
        self.process.stdin.write(json.dumps({"jsonrpc": "2.0", "id": self.counter,
                                             "method": method, "params": params}) + "\n")
        self.process.stdin.flush()
        return json.loads(self.process.stdout.readline())

    def tool(self, name, arguments):
        result = self.rpc("tools/call", {"name": name, "arguments": arguments})["result"]
        body = json.loads(result["content"][0]["text"])
        return result.get("isError", False), body

    def close(self):
        self.process.stdin.close()
        try:
            self.process.wait(timeout=10)
        except subprocess.TimeoutExpired:
            self.process.kill()


def ok(reply):
    return reply.get("ok") is True


def code(reply):
    return (reply.get("error") or {}).get("code")


def result(reply):
    return reply.get("result") or {}


def background(fn):
    box = {}

    def run():
        box["value"] = fn()
        box["at"] = time.time()

    thread = threading.Thread(target=run, daemon=True)
    thread.start()
    return thread, box


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    args = parser.parse_args()
    r = Results()
    work = pathlib.Path(tempfile.mkdtemp(prefix="nautaz-053-"))
    home = work / "home"
    home.mkdir()
    env = dict(os.environ)
    for key in ("NAUTAZ_CLIENT_ID", "NAUTAZ_CLIENT_NAME", "NAUTAZ_PROFILE", "NAUTAZ_CONFIG_DIR"):
        env.pop(key, None)
    env.update({"HOME": str(home), "XDG_CONFIG_HOME": str(home / ".config"),
                "XDG_DATA_HOME": str(home / ".local/share"),
                "XDG_RUNTIME_DIR": str(work), "NAUTAZ_ARTIFACTS": str(work / "artifacts")})
    fixture = serve_fixture()
    url = f"http://127.0.0.1:{fixture.server_address[1]}/checkout"
    daemon = Daemon(args.binary, work, env)
    mcp = None
    try:
        # C capabilities
        caps = result(daemon.cli("capabilities"))
        r.check("C capabilities list handoff with window:false and spaceNames",
                "handoff" in caps.get("commands", []) and caps.get("handoff", {}).get("window") is False
                and caps.get("spaceNames", {}).get("authority") is False,
                {k: caps.get(k) for k in ("handoff", "spaceNames")})

        # N names
        first = daemon.cli("space.create", {"name": "checkout-qa"})
        space = result(first).get("space")
        r.check("N01 create {name} returns the id, the name and reused:false",
                ok(first) and space and result(first).get("name") == "checkout-qa"
                and result(first).get("reused") is False, first)
        taken = daemon.cli("space.create", {"name": "checkout-qa"})
        r.check("N01 the same name again is SPACE_NAME_TAKEN", code(taken) == "SPACE_NAME_TAKEN", taken)
        bad = daemon.cli("space.create", {"name": "Checkout QA"})
        r.check("N01 an invalid name is INVALID_ARGUMENT", code(bad) == "INVALID_ARGUMENT", bad)
        reused = daemon.cli("space.create", {"name": "checkout-qa", "reuse": True})
        r.check("N02 reuse returns the same space with reused:true",
                result(reused).get("space") == space and result(reused).get("reused") is True, reused)
        status = daemon.cli("status", {"spaceName": "checkout-qa"})
        r.check("N03 status by spaceName shows id and name",
                result(status).get("id") == space and result(status).get("name") == "checkout-qa"
                and "handoff" in result(status), status)
        listed = result(daemon.cli("space.list"))
        r.check("N03 space.list shows the name",
                any(row.get("id") == space and row.get("name") == "checkout-qa" for row in listed), listed)
        lease = result(daemon.cli("space.claim", {"spaceName": "checkout-qa", "owner": "agent-a",
                                                   "ttlMs": 300000})).get("lease")
        r.check("N04 claim by spaceName gives a lease", bool(lease), lease)
        refused = daemon.cli("navigate", {"space": "@checkout-qa", "url": url})
        r.check("N04 a name grants nothing: no lease is LEASE_REQUIRED",
                code(refused) in ("LEASE_REQUIRED", "LEASE_MISMATCH"), refused)
        nav = daemon.cli("navigate", {"spaceName": "checkout-qa", "url": url, "lease": lease})
        daemon.cli("wait", {"space": space, "condition": {"kind": "load"}, "timeoutMs": 10000})
        r.check("N04 with the lease, navigate by name works", ok(nav), nav)
        unknown = daemon.cli("status", {"spaceName": "nope"})
        r.check("N03 an unknown name is UNKNOWN_SPACE", code(unknown) == "UNKNOWN_SPACE", unknown)
        click = daemon.cli("click", {"space": space, "x": 60, "y": 100, "lease": lease})
        time.sleep(0.6)
        r.check("fixture: a click before any handoff reaches the server",
                ok(click) and HITS["count"] == 1, (click, HITS))

        # D2 + H01
        nodesk = daemon.cli("handoff", {"space": space, "reason": "Solve the CAPTCHA", "lease": lease})
        r.check("D2 no window: request is NO_DESKTOP", code(nodesk) == "NO_DESKTOP", nodesk)
        unleased = daemon.cli("handoff", {"space": space, "reason": "x", "allowHeadless": True})
        r.check("H01 request needs the lease of a claimed space",
                code(unleased) in ("LEASE_REQUIRED", "LEASE_MISMATCH"), unleased)
        req = daemon.cli("handoff", {"space": space, "reason": "Solve the\nCAPTCHA‮",
                                     "allowHeadless": True, "lease": lease})
        view = result(req).get("handoff") or {}
        r.check("H01 request: state requested, sanitized reason, requester cli",
                ok(req) and view.get("state") == "requested" and view.get("reason") == "Solve the CAPTCHA"
                and view.get("requestedBy", {}).get("via") == "cli" and view.get("returnVia") == ["cli"],
                req)
        st = result(daemon.cli("status", {"space": space})).get("handoff") or {}
        r.check("H01 status.handoff shows it with elapsedMs",
                st.get("state") == "requested" and isinstance(st.get("elapsedMs"), int), st)
        again = daemon.cli("handoff", {"space": space, "reason": "again", "allowHeadless": True, "lease": lease})
        r.check("H06 a second request while pending is HANDOFF_STATE", code(again) == "HANDOFF_STATE", again)

        # H02
        time.sleep(0.3)
        hits = HITS["count"]
        pending = daemon.cli("click", {"space": space, "x": 60, "y": 100, "lease": lease})
        details = pending.get("error") or {}
        r.check("H02 click is HANDOFF_PENDING with the reason and elapsedMs",
                code(pending) == "HANDOFF_PENDING" and "Solve the CAPTCHA" in json.dumps(details)
                and "elapsedMs" in json.dumps(details), pending)
        for method, params in (("navigate", {"url": url}), ("press", {"key": "Enter"}),
                               ("scrollBy", {"dy": 10})):
            got = daemon.cli(method, {"space": space, "lease": lease, **params})
            r.check(f"H02 {method} is HANDOFF_PENDING", code(got) == "HANDOFF_PENDING", got)
        time.sleep(0.6)
        r.check("H02 nothing reached the page (server counter unchanged)", HITS["count"] == hits, HITS)
        text = daemon.cli("text", {"space": space})
        snap = daemon.cli("snapshot", {"space": space})
        shot = daemon.cli("screenshot", {"space": space})
        r.check("H02 reads still answer (text, snapshot, screenshot)",
                ok(text) and "Checkout" in json.dumps(result(text)) and ok(snap) and ok(shot),
                (code(text), code(snap), code(shot)))

        # H06 transitions
        # Taking needs a window to work in (taken → returned with a window: host tests).
        take = daemon.cli("handoff", {"space": space, "action": "take"})
        r.check("H06 a headless handoff cannot be taken (no window): HANDOFF_STATE",
                code(take) == "HANDOFF_STATE" and "window" in json.dumps(take), take)
        still = daemon.cli("click", {"space": space, "x": 60, "y": 100, "lease": lease})
        r.check("H02 still HANDOFF_PENDING", code(still) == "HANDOFF_PENDING", still)
        ret = daemon.cli("handoff", {"space": space, "action": "return"})
        rview = result(ret).get("handoff") or {}
        r.check("H06 the CLI returns it: returned, returnedBy cli, durationMs",
                rview.get("state") == "returned" and rview.get("returnedBy", {}).get("via") == "cli"
                and isinstance(rview.get("durationMs"), int), ret)
        twice = daemon.cli("handoff", {"space": space, "action": "return"})
        r.check("H06 return twice is HANDOFF_STATE", code(twice) == "HANDOFF_STATE", twice)
        after = daemon.cli("click", {"space": space, "x": 60, "y": 100, "lease": lease})
        time.sleep(0.6)
        r.check("H06 after the return the agent acts again", ok(after) and HITS["count"] == hits + 1,
                (after, HITS))
        daemon.cli("handoff", {"space": space, "reason": "2FA", "allowHeadless": True, "lease": lease})
        cancelled = daemon.cli("handoff", {"space": space, "action": "cancel", "lease": lease})
        r.check("H06 request → cancel: cancelled",
                result(cancelled).get("handoff", {}).get("state") == "cancelled", cancelled)
        r.check("H06 cancel again is HANDOFF_STATE",
                code(daemon.cli("handoff", {"space": space, "action": "cancel", "lease": lease})) == "HANDOFF_STATE")
        ended = daemon.cli("wait", {"space": space, "condition": {"kind": "handoff"}, "timeoutMs": 1000})
        r.check("H04 waiting on the cancelled handoff answers HANDOFF_CANCELLED at once",
                code(ended) == "HANDOFF_CANCELLED", ended)
        fresh = result(daemon.cli("space.create", {})).get("space")
        nothing = daemon.cli("wait", {"space": fresh, "condition": {"kind": "handoff"}, "timeoutMs": 1000})
        r.check("H04 waiting with no handoff is HANDOFF_STATE", code(nothing) == "HANDOFF_STATE", nothing)
        daemon.cli("space.close", {"space": fresh})

        # H04 parked wait + return
        daemon.cli("handoff", {"space": space, "reason": "Pay with the card", "allowHeadless": True, "lease": lease})
        thread, box = background(lambda: daemon.raw(
            "wait", {"space": space, "condition": {"kind": "handoff"}, "timeoutMs": 120000}, timeout=200))
        time.sleep(1.0)
        t0 = time.time()
        quick = daemon.raw("status", {"space": space}, timeout=10)
        r.check("H04 a parked wait leaves the daemon answering (status < 2 s)",
                ok(quick) and time.time() - t0 < 2 and thread.is_alive(), time.time() - t0)
        returned_at = time.time()
        daemon.cli("handoff", {"space": space, "action": "return"})
        thread.join(15)
        waited = box.get("value") or {}
        wres = result(waited)
        r.check("H04 the wait answers on the CLI return: returnedBy, durationMs, navigated, url",
                ok(waited) and wres.get("returnedBy", {}).get("via") == "cli"
                and wres.get("durationMs", 0) >= 900 and wres.get("navigated") is False
                and str(wres.get("url", "")).endswith("/checkout"), waited)
        r.check("H04 the wait answered promptly after the return",
                box.get("at", 1e18) - returned_at < 2, box.get("at", 0) - returned_at)

        # H04 cancel
        daemon.cli("handoff", {"space": space, "reason": "OTP", "allowHeadless": True, "lease": lease})
        thread, box = background(lambda: daemon.raw(
            "wait", {"space": space, "condition": {"kind": "handoff"}, "timeoutMs": 120000}, timeout=200))
        time.sleep(0.8)
        t0 = time.time()
        daemon.raw("cancel", {"space": space, "reason": "e2e"}, timeout=10)
        thread.join(10)
        r.check("H04 cancel ends the wait with CANCELLED in under 0.5 s",
                code(box.get("value") or {}) == "CANCELLED" and box.get("at", 1e18) - t0 < 0.5,
                (box.get("value"), box.get("at", 0) - t0))
        timeout = daemon.cli("wait", {"space": space, "condition": {"kind": "handoff"}, "timeoutMs": 400})
        r.check("H04 a short wait is WAIT_TIMEOUT with condition handoff",
                code(timeout) == "WAIT_TIMEOUT" and "handoff" in json.dumps(timeout.get("error")), timeout)
        too_long = daemon.cli("wait", {"space": space, "condition": {"kind": "handoff"}, "timeoutMs": 1800001})
        r.check("H04 timeoutMs over 30 min is INVALID_ARGUMENT", code(too_long) == "INVALID_ARGUMENT", too_long)
        daemon.cli("handoff", {"space": space, "action": "cancel", "lease": lease})

        # D3 lease end withdraws
        d3 = result(daemon.cli("space.create", {})).get("space")
        short = result(daemon.cli("space.claim", {"space": d3, "owner": "agent-b", "ttlMs": 1200})).get("lease")
        daemon.cli("handoff", {"space": d3, "reason": "Accept the terms", "allowHeadless": True, "lease": short})
        time.sleep(2.2)
        withdrawn = result(daemon.cli("status", {"space": d3})).get("handoff") or {}
        r.check("D3 the lease ended: withdrawn (lease ended)",
                withdrawn.get("state") == "withdrawn" and withdrawn.get("withdrawnReason") == "lease ended",
                withdrawn)

        # H03/H09 MCP
        mcp = Mcp(args.binary, daemon.sock, env)
        err, created = mcp.tool("workspace", {"action": "create", "name": "mcp-shop"})
        mspace = created.get("space")
        r.check("H09 MCP workspace create {name}", not err and created.get("name") == "mcp-shop", created)
        mcp.tool("act", {"action": "navigate", "spaceName": "mcp-shop", "url": url})
        mcp.tool("observe", {"action": "wait", "space": "@mcp-shop", "condition": {"kind": "load"}, "timeoutMs": 10000})
        err, body = mcp.tool("act", {"action": "handoff", "space": mspace,
                                     "handoff": {"reason": "Solve the CAPTCHA", "allowHeadless": True}})
        r.check("H09 MCP act handoff request works",
                not err and body.get("handoff", {}).get("state") == "requested"
                and body["handoff"].get("requestedBy", {}).get("via") == "mcp", body)
        err, body = mcp.tool("act", {"action": "handoff", "space": mspace, "handoff": {"action": "return"}})
        r.check("H03 MCP return is HANDOFF_RETURN_FORBIDDEN",
                err and body.get("error", {}).get("code") == "HANDOFF_RETURN_FORBIDDEN", body)
        err, body = mcp.tool("act", {"action": "handoff", "space": mspace, "handoff": {"action": "take"}})
        r.check("H03 MCP take is HANDOFF_RETURN_FORBIDDEN",
                err and body.get("error", {}).get("code") == "HANDOFF_RETURN_FORBIDDEN", body)
        spoof = daemon.raw("handoff", {"space": mspace, "action": "return"},
                           client={"id": "spoof", "kind": "mcp", "name": "user"})
        r.check("H03 an MCP tag labelled user still may not return", code(spoof) == "HANDOFF_RETURN_FORBIDDEN", spoof)
        err, body = mcp.tool("act", {"action": "click", "space": mspace, "x": 60, "y": 100})
        r.check("H09 MCP click is HANDOFF_PENDING with the reason",
                err and body.get("error", {}).get("code") == "HANDOFF_PENDING"
                and "CAPTCHA" in json.dumps(body), body)
        err, body = mcp.tool("observe", {"action": "status", "spaceName": "mcp-shop", "detail": "full"})
        r.check("H09 MCP status reads it", not err and body.get("handoff", {}).get("state") == "requested", body)
        err, body = mcp.tool("act", {"action": "handoff", "space": mspace, "handoff": {"action": "cancel"}})
        r.check("H09 MCP cancel works", not err and body.get("handoff", {}).get("state") == "cancelled", body)
        err, body = mcp.tool("run", {"space": mspace, "steps": [
            {"op": "navigate", "url": url},
            {"op": "handoff", "reason": "Pay", "allowHeadless": True},
            {"op": "click", "x": 60, "y": 100}]})
        mdetails = body.get("error", {}).get("details") or body.get("error", {})
        r.check("H09 MCP run stops at the handoff step with PLAN_HANDOFF and the remaining steps",
                err and body.get("error", {}).get("code") == "PLAN_HANDOFF"
                and len(mdetails.get("remainingSteps", [])) == 1
                and mdetails.get("stoppedAt") == 1, body)
        daemon.cli("handoff", {"space": mspace, "action": "return"})

        # H09 CLI plan
        hits = HITS["count"]
        plan = daemon.cli("plan", {"space": space, "lease": lease, "steps": [
            {"op": "wait", "condition": {"kind": "load"}},
            {"op": "handoff", "reason": "Solve the CAPTCHA", "allowHeadless": True},
            {"op": "click", "x": 60, "y": 100}, {"op": "snapshot"}]})
        perr = plan.get("error") or {}
        r.check("H09 plan: PLAN_HANDOFF, stoppedAt 1, handoff requested, two remaining steps",
                code(plan) == "PLAN_HANDOFF" and perr.get("stoppedAt") == 1
                and perr.get("handoff", {}).get("state") == "requested"
                and [s.get("op") for s in perr.get("remainingSteps", [])] == ["click", "snapshot"]
                and len(perr.get("steps", [])) == 1, plan)
        time.sleep(0.5)
        r.check("H09 the steps after the handoff did not run", HITS["count"] == hits, HITS)
        daemon.cli("handoff", {"space": space, "action": "return"})

        # H05/H11 activity, evidence and report
        ev = daemon.cli("evidence", {"space": space, "action": "start", "lease": lease})
        r.check("H11 evidence start", ok(ev), ev)
        daemon.cli("handoff", {"space": space, "reason": "Approve the payment", "allowHeadless": True, "lease": lease})
        time.sleep(1.1)
        daemon.cli("handoff", {"space": space, "action": "return"})
        activity = result(daemon.cli("activity", {"space": space, "kinds": ["handoff"]})).get("entries", [])
        states = [e.get("state") for e in activity]
        r.check("H05 activity has handoff entries (requested, returned) with who",
                "requested" in states and "returned" in states
                and any(e.get("via") == "cli" for e in activity), activity[-4:])
        exported = daemon.raw("evidence", {"space": space, "action": "export", "lease": lease}, timeout=120)
        out = result(exported)
        timeline_path = pathlib.Path(out.get("path", "/nonexistent")) / "timeline.json"
        if not timeline_path.is_file():
            timeline_path = next(pathlib.Path(env["NAUTAZ_ARTIFACTS"]).rglob("timeline.json"), timeline_path)
        timeline = json.loads(timeline_path.read_text()) if timeline_path.is_file() else {}
        events = [e for e in timeline.get("entries", []) if e.get("kind") == "handoff"]
        r.check("H11 the evidence timeline has the handoff events",
                {"requested", "returned"} <= {(e.get("data") or e).get("state") for e in events},
                (out.get("path"), events[:3]))
        html_path = pathlib.Path((out.get("report") or {}).get("path", "/nonexistent"))
        html = html_path.read_text() if html_path.is_file() else ""
        r.check("H11 the report shows the handoff with its reason and duration",
                "handoff · returned" in html and "Approve the payment" in html, html_path)

        # H10 Gherkin
        listed = daemon.gherkin("--list-steps", socket_arg=False)
        r.check("H10 --list-steps lists «a person {string}» and «una persona {string}»",
                "a person {string}" in listed.stdout and "una persona {string}" in listed.stdout,
                listed.stdout[-300:])
        feature = work / "handoff.feature"
        feature.write_text(
            "# language: es\nCaracterística: pago\n  Escenario: captcha\n"
            f"    Dado un espacio limpio de 800 por 600\n    Cuando navego a \"{url}\"\n"
            "    Cuando una persona \"resuelve el CAPTCHA\"\n    Entonces aparece \"Checkout\"\n")
        dry = daemon.gherkin(str(feature), "--dry-run", socket_arg=False)
        r.check("H10 --dry-run resolves the person step", dry.returncode == 0 and "handoff" in dry.stdout,
                dry.stdout[-400:] + dry.stderr[-300:])
        suggested = daemon.gherkin("suggest", "a persn \"solves it\"", socket_arg=False)
        r.check("H10 suggest proposes the person step", "handoff" in suggested.stdout, suggested.stdout[-300:])
        report = work / "ci.json"
        started = time.time()
        ci = daemon.gherkin(str(feature), "--ci", "--json-report", str(report))
        data = json.loads(report.read_text()) if report.is_file() else {}
        scenario = (data.get("scenarios") or data.get("features", [{}])[0].get("scenarios", [{}]) or [{}])[0] \
            if data else {}
        r.check("H10 --ci fails at once with HANDOFF_NO_PERSON, class infrastructure, exit 3",
                ci.returncode == 3 and time.time() - started < 30 and "HANDOFF_NO_PERSON" in report.read_text()
                and '"infrastructure"' in report.read_text(),
                (ci.returncode, ci.stdout[-300:], ci.stderr[-300:], scenario))
    finally:
        if mcp:
            mcp.close()
        daemon.stop()
        fixture.shutdown()
    print(f"\n{r.passed} passed, {r.failed} failed", flush=True)
    return 0 if r.failed == 0 else 1


if __name__ == "__main__":
    raise SystemExit(main())
