#!/usr/bin/env python3
"""Spec 042-B E2E: who acts on each space, pause/resume/revoke and named QA profiles (real CEF).

Starts `nautaz serve --headless` with an isolated HOME/XDG (never the user's config, agents
or browser profiles) and local fixtures only (127.0.0.1), and checks:
  - S1 `capabilities` lists `connections`/`profiles` and describes them (attribution only).
  - S2 two `nautaz mcp` processes with different `clientInfo` and the CLI act on spaces:
       three provenances in `activity` (`claude-code`, `codex-mcp-client`, `local`), the
       `from` filter keeps one of them, `connections list` names the sessions.
  - S3 a label grants nothing: a lease held by MCP A blocks MCP B (`LEASE_BUSY`).
  - S4 pause: MCP B gets `CONNECTION_PAUSED` with no side effect (URL unchanged), reads
       still work, `resume` restores it; the refusal is in the activity log.
  - S5 revoke: every request of that session is refused (`CONNECTION_REVOKED`), it cannot
       be resumed; a new `nautaz mcp` process (new session) works again.
  - S6 a CLI caller can name itself (`NAUTAZ_CLIENT_NAME`); `NAUTAZ_CLIENT_ID` invalid = 2.
  - S7 QA profiles: create/list (folder 0700), one space at a time (`PROFILE_BUSY`, also from
       a second Nautaz process), freed on close, delete needs `confirm` and fails while open,
       and sign-in cookies persist across a restart of the daemon.
  - S8 a popup of a profile space runs on the opener's profile (sees its sign-in, reports
       the profile and its opener) and closes with it; after a renderer crash the space
       keeps its profile claim and its sign-in once `navigate` recovers it.
  - S9 (spec 058, C6) pauses and revocations outlive a restart, also for a new session of the
       same agent, until the person resumes it; a damaged file starts Nautaz with every agent
       paused.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s3_supervision042b.py $PWD/target/debug/nautaz
"""
import argparse
import http.server
import json
import os
import pathlib
import shutil
import signal
import socket
import stat
import subprocess
import tempfile
import threading
import time

PAGE = """<!doctype html><html lang="en"><meta charset="utf-8"><title>{title}</title>
<body style="margin:0;font:14px sans-serif"><h1>{title}</h1><p id="cookies">{cookies}</p>
<input id="name" style="position:absolute;left:20px;top:80px;width:200px;height:30px">
"""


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


def serve_fixtures():
    class Handler(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            path = self.path.split("?")[0]
            cookie = self.headers.get("Cookie") or "none"
            names = ",".join(sorted(part.split("=")[0].strip() for part in cookie.split(";"))) \
                if cookie != "none" else "none"
            if path == "/opener":
                body = (b'<!doctype html><title>opener</title><button id="open" '
                        b'style="position:absolute;left:20px;top:20px;width:160px;height:40px" '
                        b'onclick="window.open(\'/whoami\')">open</button>')
                self.send_response(200)
                self.send_header("Content-Type", "text/html; charset=utf-8")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)
                return
            self.send_response(200 if path in ("/a", "/b", "/login", "/whoami") else 404)
            if path == "/login":
                # A persistent and a session cookie, as a real sign-in often sets both.
                self.send_header("Set-Cookie", "sid=qa-signed-in; Max-Age=86400; Path=/")
                self.send_header("Set-Cookie", "sess=1; Path=/")
            body = PAGE.format(title=path.strip("/") or "root", cookies="cookies:" + names).encode()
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
    def __init__(self, binary, work, env, name="a"):
        self.binary, self.env = binary, env
        self.sock = work / f"{name}.sock"
        self.process = subprocess.Popen(
            [binary, "serve", "--headless", "--socket", str(self.sock)],
            stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
            stderr=open(work / f"{name}.err", "wb"), env=env)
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

    def cli(self, method, params=None, extra_env=None):
        env = dict(self.env)
        env.update(extra_env or {})
        args = [self.binary, "cli", method] + ([json.dumps(params)] if params is not None else [])
        args += ["--socket", str(self.sock)]
        done = subprocess.run(args, capture_output=True, text=True, env=env, timeout=90)
        try:
            return done.returncode, json.loads(done.stdout.strip().splitlines()[-1])
        except (ValueError, IndexError):
            return done.returncode, {"stdout": done.stdout, "stderr": done.stderr}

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
    """One `nautaz mcp` process (one session) speaking JSON-RPC over stdio."""

    def __init__(self, binary, sock, env, name):
        self.process = subprocess.Popen(
            [binary, "mcp", "--socket", str(sock)], stdin=subprocess.PIPE,
            stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, bufsize=1, env=env)
        self.counter = 0
        init = self.rpc("initialize", {"protocolVersion": "2025-11-25", "capabilities": {},
                                       "clientInfo": {"name": name, "version": "9.9"}})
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


def renderer_pids(root):
    """Renderer processes of the daemon `root`: browser -> zygote -> sandboxed init ->
    renderer (they keep the zygote's argv, so they are found by position)."""
    children = {}
    for entry in pathlib.Path("/proc").iterdir():
        if not entry.name.isdigit():
            continue
        try:
            ppid = int((entry / "stat").read_text().rsplit(")", 1)[1].split()[1])
        except (OSError, ValueError, IndexError):
            continue
        children.setdefault(ppid, []).append(int(entry.name))
    found = []
    for zygote in children.get(root, []):
        try:
            argv = pathlib.Path(f"/proc/{zygote}/cmdline").read_bytes()
        except OSError:
            continue
        if b"--type=zygote" not in argv or b"--no-zygote-sandbox" in argv:
            continue
        for init in children.get(zygote, []):
            found.extend(children.get(init, []))
    return found


def error_code(body):
    return (body.get("error") or {}).get("code")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    args = parser.parse_args()
    r = Results()
    work = pathlib.Path(tempfile.mkdtemp(prefix="nautaz-042b-"))
    home = work / "home"
    home.mkdir()
    env = dict(os.environ)
    for key in ("NAUTAZ_CLIENT_ID", "NAUTAZ_CLIENT_NAME", "NAUTAZ_QA_PROFILES_DIR",
                "NAUTAZ_PROFILE", "NAUTAZ_CONFIG_DIR"):
        env.pop(key, None)
    env.update({"HOME": str(home), "XDG_CONFIG_HOME": str(home / ".config"),
                "XDG_DATA_HOME": str(home / ".local/share"),
                "XDG_RUNTIME_DIR": str(work), "NAUTAZ_ARTIFACTS": str(work / "artifacts")})
    fixtures = serve_fixtures()
    base = f"http://127.0.0.1:{fixtures.server_address[1]}"
    daemon = Daemon(args.binary, work, env)
    mcps = []
    try:
        # S1 capabilities
        _, caps = daemon.cli("capabilities")
        caps = caps.get("result", {})
        r.check("S1 capabilities lists connections and profiles",
                {"connections", "profiles"} <= set(caps.get("commands", [])), caps.get("commands"))
        r.check("S1 connections are attribution only",
                "attribution" in json.dumps(caps.get("connections", {})), caps.get("connections"))
        r.check("S1 profiles: one space at a time, persistent",
                caps.get("profiles", {}).get("oneSpaceAtATime") == "PROFILE_BUSY"
                and caps.get("profiles", {}).get("available") is True, caps.get("profiles"))

        # S2 three provenances
        a = Mcp(args.binary, daemon.sock, env, "claude-code")
        b = Mcp(args.binary, daemon.sock, env, "codex-mcp-client")
        mcps += [a, b]
        _, created = a.tool("workspace", {"action": "create", "viewport": {"width": 800, "height": 600}})
        space = created.get("space")
        r.check("S2 MCP A created a space", bool(space), created)
        err, _ = a.tool("act", {"action": "navigate", "space": space, "url": base + "/a"})
        r.check("S2 MCP A navigates", not err)
        a.tool("observe", {"action": "wait", "space": space, "condition": {"kind": "load"}, "timeoutMs": 10000})
        err, body = b.tool("act", {"action": "navigate", "space": space, "url": base + "/b"})
        r.check("S2 MCP B navigates (no lease: anyone may act)", not err, body)
        code, cli_nav = daemon.cli("navigate", {"space": space, "url": base + "/a"})
        r.check("S2 CLI navigates", cli_nav.get("ok") is True, cli_nav)
        time.sleep(0.5)
        _, activity = daemon.cli("activity", {"space": space, "kinds": ["command"]})
        entries = activity.get("result", {}).get("entries", [])
        labels = {e.get("client") for e in entries}
        r.check("S2 three provenances recorded",
                {"claude-code", "codex-mcp-client", "local"} <= labels, labels)
        r.check("S2 entries carry via and connection",
                any(e.get("via") == "mcp" and str(e.get("connection", "")).startswith("mcp-")
                    for e in entries)
                and any(e.get("via") == "cli" and e.get("connection") == "cli" for e in entries),
                entries[:4])
        _, filtered = daemon.cli("activity", {"space": space, "from": ["codex-mcp-client"]})
        fentries = filtered.get("result", {}).get("entries", [])
        r.check("S2 from filter keeps only that client",
                fentries and all(e.get("client") == "codex-mcp-client" for e in fentries),
                fentries)
        _, bad = daemon.cli("activity", {"space": space, "from": []})
        r.check("S2 empty from is INVALID_ARGUMENT",
                (bad.get("error") or {}).get("code") == "INVALID_ARGUMENT", bad)
        _, listed = daemon.cli("connections", {})
        conns = listed.get("result", {}).get("connections", [])
        by_name = {c.get("client"): c for c in conns}
        r.check("S2 connections list names both MCP sessions and the CLI",
                {"claude-code", "codex-mcp-client"} <= set(by_name)
                and any(c.get("id") == "cli" for c in conns), conns)
        r.check("S2 connections list carries no secrets or params",
                "qa-signed-in" not in json.dumps(conns) and "url" not in json.dumps(conns), conns)
        b_id = by_name.get("codex-mcp-client", {}).get("id")
        r.check("S2 connection records its spaces",
                space in by_name.get("claude-code", {}).get("spaces", []), by_name.get("claude-code"))

        # S3 a label grants nothing
        err, claimed = a.tool("workspace", {"action": "claim", "space": space, "owner": "agent-a"})
        r.check("S3 MCP A claims the lease", not err, claimed)
        err, body = b.tool("act", {"action": "navigate", "space": space, "url": base + "/b"})
        r.check("S3 MCP B is blocked by A's lease (label is no authority)",
                err and error_code(body) in ("LEASE_BUSY", "LEASE_REQUIRED"), body)
        spoof = {"id": "spoof", "kind": "mcp", "name": "claude-code"}
        reply = daemon.raw("navigate", {"space": space, "url": base + "/b"}, client=spoof)
        r.check("S3 a client claiming A's name is still blocked",
                not reply.get("ok") and reply["error"]["code"] in ("LEASE_BUSY", "LEASE_REQUIRED"),
                reply)
        reply = daemon.raw("navigate", {"space": space, "url": base + "/b"},
                           client={"id": "x", "kind": "mcp", "name": "y", "admin": True})
        r.check("S3 unknown client members are rejected",
                not reply.get("ok") and "admin" in reply["error"]["message"], reply)
        err, released = a.tool("workspace", {"action": "release", "space": space,
                                             "lease": claimed.get("lease")})
        r.check("S3 MCP A releases its lease", not err, released)

        # S4 pause
        code, paused = daemon.cli("connections", {"action": "pause", "connection": b_id})
        r.check("S4 pause from the CLI", paused.get("ok") is True
                and paused["result"].get("connection", {}).get("state") == "paused", paused)
        _, before = a.tool("observe", {"action": "status", "space": space})
        err, body = b.tool("act", {"action": "navigate", "space": space, "url": base + "/b"})
        r.check("S4 paused connection gets CONNECTION_PAUSED", err and error_code(body) == "CONNECTION_PAUSED", body)
        time.sleep(0.4)
        _, after = a.tool("observe", {"action": "status", "space": space})
        r.check("S4 no side effect (URL unchanged)",
                json.dumps(before).count("/b") == json.dumps(after).count("/b")
                and "/a" in json.dumps(after.get("url", after)), (before.get("url"), after.get("url")))
        err, body = b.tool("observe", {"action": "status", "space": space})
        r.check("S4 reads still work while paused", not err, body)
        _, act_log = daemon.cli("activity", {"space": space, "from": [b_id]})
        r.check("S4 the refusal is in the activity log",
                any(e.get("code") == "CONNECTION_PAUSED" for e in act_log.get("result", {}).get("entries", [])),
                act_log)
        _, resumed = daemon.cli("connections", {"action": "resume", "connection": b_id})
        r.check("S4 resume", resumed.get("ok") is True, resumed)
        err, body = b.tool("act", {"action": "navigate", "space": space, "url": base + "/b"})
        r.check("S4 resumed connection acts again", not err, body)

        # S5 revoke
        _, revoked = daemon.cli("connections", {"action": "revoke", "connection": b_id})
        r.check("S5 revoke", revoked.get("ok") is True, revoked)
        err, body = b.tool("observe", {"action": "status", "space": space})
        r.check("S5 revoked session: even reads refused", err and error_code(body) == "CONNECTION_REVOKED", body)
        _, again = daemon.cli("connections", {"action": "resume", "connection": b_id})
        r.check("S5 a revoked connection cannot be resumed",
                (again.get("error") or {}).get("code") == "CONNECTION_REVOKED", again)
        _, unknown = daemon.cli("connections", {"action": "pause", "connection": "nope"})
        r.check("S5 unknown connection = CONNECTION_NOT_FOUND",
                (unknown.get("error") or {}).get("code") == "CONNECTION_NOT_FOUND", unknown)
        b.close()
        b2 = Mcp(args.binary, daemon.sock, env, "codex-mcp-client")
        mcps.append(b2)
        err, body = b2.tool("observe", {"action": "status", "space": space})
        r.check("S5 reconnecting (new session) works", not err, body)

        # S6 CLI naming
        code, named = daemon.cli("status", {"space": space},
                                 {"NAUTAZ_CLIENT_NAME": "ci-runner", "NAUTAZ_CLIENT_ID": "ci-7"})
        _, listed = daemon.cli("connections", {})
        r.check("S6 NAUTAZ_CLIENT_NAME/ID name a CLI caller",
                any(c.get("id") == "ci-7" and c.get("client") == "ci-runner"
                    for c in listed.get("result", {}).get("connections", [])), listed)
        code, bad = daemon.cli("status", {"space": space}, {"NAUTAZ_CLIENT_ID": "bad id"})
        r.check("S6 invalid NAUTAZ_CLIENT_ID fails before the daemon", code != 0, (code, bad))
        reserved = daemon.raw("status", {"space": space},
                              client={"id": "r1", "kind": "cli", "name": "user"})
        _, listed = daemon.cli("connections", {})
        r.check("S6 reserved name 'user' never impersonates the window",
                any(c.get("id") == "r1" and c.get("client") == "local"
                    for c in listed.get("result", {}).get("connections", [])), (reserved, listed))
        daemon.cli("space.close", {"space": space})

        # S7 QA profiles
        _, created = daemon.cli("profiles", {"action": "create", "name": "qa-shop"})
        r.check("S7 create a QA profile", created.get("ok") is True, created)
        store = home / ".local/share/nautaz/qa-profiles"
        folder = store / "qa-shop"
        r.check("S7 profile folder is private (0700)",
                folder.is_dir() and stat.S_IMODE(folder.stat().st_mode) == 0o700, folder)
        _, dup = daemon.cli("profiles", {"action": "create", "name": "qa-shop"})
        r.check("S7 duplicate = PROFILE_EXISTS", (dup.get("error") or {}).get("code") == "PROFILE_EXISTS", dup)
        _, badname = daemon.cli("profiles", {"action": "create", "name": "../x"})
        r.check("S7 invalid name = INVALID_ARGUMENT",
                (badname.get("error") or {}).get("code") == "INVALID_ARGUMENT", badname)
        _, one = daemon.cli("space.create", {"profile": "qa-shop"})
        s1 = one.get("result", {}).get("space")
        r.check("S7 space opened on the profile", bool(s1) and one["result"].get("profile") == "qa-shop", one)
        _, st = daemon.cli("status", {"space": s1})
        r.check("S7 status shows the profile", st.get("result", {}).get("profile") == "qa-shop", st)
        _, two = daemon.cli("space.create", {"profile": "qa-shop"})
        r.check("S7 a second space = PROFILE_BUSY", (two.get("error") or {}).get("code") == "PROFILE_BUSY", two)
        _, listed = daemon.cli("space.list")
        r.check("S7 PROFILE_BUSY opened no space",
                len(listed.get("result") or []) == 1, listed)
        other = Daemon(args.binary, work, env, "b")
        _, cross = other.cli("space.create", {"profile": "qa-shop"})
        r.check("S7 another Nautaz process = PROFILE_BUSY",
                (cross.get("error") or {}).get("code") == "PROFILE_BUSY", cross)
        other.stop()
        _, inuse = daemon.cli("profiles", {"action": "delete", "name": "qa-shop", "confirm": True})
        r.check("S7 delete while open = PROFILE_BUSY", (inuse.get("error") or {}).get("code") == "PROFILE_BUSY", inuse)
        _, plist = daemon.cli("profiles", {})
        entry = next((p for p in plist.get("result", {}).get("profiles", []) if p.get("name") == "qa-shop"), {})
        r.check("S7 list shows which space holds it", entry.get("space") == s1, plist)
        daemon.cli("navigate", {"space": s1, "url": base + "/login"})
        daemon.cli("wait", {"space": s1, "condition": {"kind": "load"}, "timeoutMs": 10000})
        daemon.cli("navigate", {"space": s1, "url": base + "/whoami"})
        daemon.cli("wait", {"space": s1, "condition": {"kind": "load"}, "timeoutMs": 10000})
        _, text = daemon.cli("text", {"space": s1})
        r.check("S7 signed in on the profile", "sid" in json.dumps(text), text)
        _, closed = daemon.cli("space.close", {"space": s1})
        _, again = daemon.cli("space.create", {"profile": "qa-shop"})
        s2 = again.get("result", {}).get("space")
        r.check("S7 closing the space frees the profile", bool(s2), again)
        _, nodelete = daemon.cli("profiles", {"action": "delete", "name": "other"})
        r.check("S7 delete without confirm = PROFILE_CONFIRM_REQUIRED",
                (nodelete.get("error") or {}).get("code") == "PROFILE_CONFIRM_REQUIRED", nodelete)
        daemon.cli("space.close", {"space": s2})
        for m in mcps:
            m.close()
        mcps = []
        daemon.stop()
        r.check("S7 no profile values leak into the store listing",
                "qa-signed-in" not in json.dumps(plist), plist)

        # Restart: the sign-in persists.
        daemon = Daemon(args.binary, work, env, "c")
        _, reopened = daemon.cli("space.create", {"profile": "qa-shop"})
        s3 = reopened.get("result", {}).get("space")
        daemon.cli("navigate", {"space": s3, "url": base + "/whoami"})
        daemon.cli("wait", {"space": s3, "condition": {"kind": "load"}, "timeoutMs": 10000})
        _, text = daemon.cli("text", {"space": s3})
        blob = json.dumps(text)
        r.check("S7 the persistent cookie survives a restart", "sid" in blob, text)
        r.check("S7 the session cookie survives too (kept 30 days after the space closes)", "sess" in blob, text)
        _, plain = daemon.cli("space.create", {})
        s4 = plain.get("result", {}).get("space")
        daemon.cli("navigate", {"space": s4, "url": base + "/whoami"})
        daemon.cli("wait", {"space": s4, "condition": {"kind": "load"}, "timeoutMs": 10000})
        _, text = daemon.cli("text", {"space": s4})
        r.check("S7 an ephemeral space does not see the profile's cookies",
                "cookies:none" in json.dumps(text), text)
        daemon.cli("space.close", {"space": s3})
        time.sleep(0.5)

        # S8 popups and renderer crashes keep the profile semantics
        daemon.cli("profiles", {"action": "create", "name": "qa-pop"})
        _, opened = daemon.cli("space.create", {"profile": "qa-pop"})
        sp = opened.get("result", {}).get("space")
        for path in ("/login", "/opener"):
            daemon.cli("navigate", {"space": sp, "url": base + path})
            daemon.cli("wait", {"space": sp, "condition": {"kind": "load"}, "timeoutMs": 10000})
        daemon.cli("click", {"space": sp, "locator": {"selector": "#open"}})
        child = None
        deadline = time.time() + 10
        while time.time() < deadline and not child:
            _, st = daemon.cli("status", {"space": sp})
            events = st.get("result", {}).get("popupEvents", [])
            child = next((e.get("childSpace") for e in events if e.get("childSpace")), None)
            time.sleep(0.3)
        r.check("S8 the profile space opened a popup child", bool(child), st)
        if child:
            daemon.cli("wait", {"space": child, "condition": {"kind": "load"}, "timeoutMs": 10000})
            _, text = daemon.cli("text", {"space": child})
            r.check("S8 the popup sees the profile's sign-in (shared context)",
                    "sid" in json.dumps(text) and "sess" in json.dumps(text), text)
            _, cst = daemon.cli("status", {"space": child})
            cst = cst.get("result", {})
            r.check("S8 the popup reports the opener's profile and its opener",
                    cst.get("profile") == "qa-pop" and cst.get("openerSpace") == sp, cst)
            _, plist = daemon.cli("profiles", {})
            entry = next((p for p in plist.get("result", {}).get("profiles", [])
                          if p.get("name") == "qa-pop"), {})
            r.check("S8 the popup is no second claim: the opener still holds the profile",
                    entry.get("space") == sp, plist)
        _, busy = daemon.cli("space.create", {"profile": "qa-pop"})
        r.check("S8 another space still gets PROFILE_BUSY",
                (busy.get("error") or {}).get("code") == "PROFILE_BUSY", busy)
        # Renderer crash: the claim and the sign-in survive the recovery.
        crashed = None
        for pid in renderer_pids(daemon.process.pid):
            try:
                os.kill(pid, signal.SIGKILL)
            except ProcessLookupError:
                continue
            time.sleep(1.0)
            _, st = daemon.cli("status", {"space": sp})
            if st.get("result", {}).get("phase") == "crashed":
                crashed = st
                break
        r.check("S8 the profile space crashed (its renderer killed)", crashed is not None,
                st.get("result", {}).get("phase"))
        _, busy = daemon.cli("space.create", {"profile": "qa-pop"})
        r.check("S8 a crashed space keeps its profile claim",
                (busy.get("error") or {}).get("code") == "PROFILE_BUSY", busy)
        daemon.cli("navigate", {"space": sp, "url": base + "/whoami"})
        daemon.cli("wait", {"space": sp, "condition": {"kind": "load"}, "timeoutMs": 15000})
        _, st = daemon.cli("status", {"space": sp})
        _, text = daemon.cli("text", {"space": sp})
        r.check("S8 navigate recovers the space on its profile (sign-in intact)",
                st.get("result", {}).get("phase") == "loaded"
                and st.get("result", {}).get("profile") == "qa-pop"
                and "sid" in json.dumps(text), (st.get("result", {}).get("phase"), text))
        daemon.cli("space.close", {"space": sp})
        time.sleep(0.5)
        _, listed = daemon.cli("space.list")
        ids = {s.get("space") or s.get("id") for s in listed.get("result") or []}
        r.check("S8 closing the opener closes its profile popup", child not in ids, listed)
        _, again = daemon.cli("space.create", {"profile": "qa-pop"})
        r.check("S8 the profile is free again after the opener closed",
                again.get("ok") is True, again)
        daemon.cli("space.close", {"space": again.get("result", {}).get("space")})
        time.sleep(0.5)
        _, deleted = daemon.cli("profiles", {"action": "delete", "name": "qa-pop", "confirm": True})
        r.check("S8 delete the popup profile", deleted.get("ok") is True, deleted)
        _, deleted = daemon.cli("profiles", {"action": "delete", "name": "qa-shop", "confirm": True})
        r.check("S7 delete with confirm", deleted.get("ok") is True and not folder.exists(), deleted)

        # S9 stops outlive a restart
        def refusal(agent):
            # `s-none` does not exist: an admitted request gets another error.
            return error_code(agent.tool("act", {"action": "press", "space": "s-none", "key": "Tab"})[1])

        def ids():
            _, listed = daemon.cli("connections", {})
            return {c["client"]: c["id"] for c in listed["result"]["connections"]}

        def restart(name):
            daemon.stop()
            return Daemon(args.binary, work, env, name)

        stops = home / ".config/nautaz/agent-stops.json"
        agents = {name: Mcp(args.binary, daemon.sock, env, name) for name in ("agent-p", "agent-r", "agent-ok")}
        mcps.extend(agents.values())
        first = {name: refusal(agent) for name, agent in agents.items()}
        known = ids()
        _, paused = daemon.cli("connections", {"action": "pause", "connection": known["agent-p"]})
        _, revoked = daemon.cli("connections", {"action": "revoke", "connection": known["agent-r"]})
        r.check("S9 pause and revoke are saved (0600)",
                paused["result"]["connection"]["saved"] and revoked["result"]["connection"]["saved"]
                and stat.S_IMODE(stops.stat().st_mode) == 0o600, (paused, revoked, first))
        daemon = restart("d")
        again = {name: Mcp(args.binary, daemon.sock, env, name) for name in agents}
        mcps.extend(again.values())
        codes = {name: refusal(agent) for name, agent in again.items()}
        r.check("S9 after a restart new sessions of the stopped agents are still refused",
                codes["agent-p"] == "CONNECTION_PAUSED" and codes["agent-r"] == "CONNECTION_REVOKED", codes)
        r.check("S9 the other agent is not", codes["agent-ok"] == first["agent-ok"], (codes, first))
        for name in ("agent-p", "agent-r"):
            daemon.cli("connections", {"action": "resume", "connection": ids()[name]})
        codes = {name: refusal(agent) for name, agent in again.items()}
        r.check("S9 the person resumes both", codes == first, (codes, first))
        daemon = restart("e")
        fresh = Mcp(args.binary, daemon.sock, env, "agent-r")
        mcps.append(fresh)
        r.check("S9 resumed is also kept after a restart", refusal(fresh) == first["agent-r"], ids())
        daemon.stop()
        stops.write_text('{"format":"nautaz.agent-stops/v1","stops":[{"id"')
        daemon = Daemon(args.binary, work, env, "f")
        fresh = Mcp(args.binary, daemon.sock, env, "agent-ok")
        mcps.append(fresh)
        r.check("S9 a damaged file: Nautaz starts and every agent is paused",
                refusal(fresh) == "CONNECTION_PAUSED", ids())
        r.check("S9 the damaged file is kept", stops.with_name("agent-stops.json.damaged").exists(), stops)
        daemon.cli("connections", {"action": "resume", "connection": ids()["agent-ok"]})
        r.check("S9 and the person resumes it", refusal(fresh) == first["agent-ok"], ids())
    finally:
        for m in mcps:
            m.close()
        daemon.stop()
        fixtures.shutdown()
        if r.failed == 0:
            shutil.rmtree(work, ignore_errors=True)
        else:
            print(f"work dir kept: {work}")
    print(f"\n{r.passed} passed, {r.failed} failed")
    return 1 if r.failed else 0


if __name__ == "__main__":
    raise SystemExit(main())
