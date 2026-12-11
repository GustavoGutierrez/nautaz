#!/usr/bin/env python3
"""F17 + spec 021 MCP stdio E2E.

Starts a real `nautaz serve` (under Xephyr, on a display, or headless), then runs
`nautaz mcp` with DISPLAY removed. Exercises the 2025-11-25 flow (initialize,
tools/list, workspace, act, observe, run, inspect, JSON-RPC errors, cancellation)
and, in a second MCP process, the 2026-07-28 flow without initialize
(server/discover, per-request _meta, unsupported version, structuredContent,
compact snapshot, inline screenshot). The only stdout from MCP must be
newline-delimited JSON-RPC responses.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  python3 examples/e2e_s2_mcp.py $PWD/target/debug/nautaz --xephyr :9
  env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s2_mcp.py $PWD/target/debug/nautaz --headless
"""
import base64
import argparse
import http.server
import json
import os
import pathlib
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

CONSENT = """<!doctype html><meta charset="utf-8"><title>banner</title>
<div id="banner"><button id="reject">Reject all</button><button id="accept">Accept all</button></div>
<script>
document.getElementById('reject').onclick = () => { banner.hidden = true; document.title = 'rejected'; };
document.getElementById('accept').onclick = () => { banner.hidden = true; document.title = 'accepted'; };
</script>"""

# Spec 043 over MCP: an image without alt (img.alt fails) and a button with a known style.
REVIEW = """<!doctype html><meta charset="utf-8"><title>review</title>
<style>.cta{color:rgb(255, 255, 255);background:rgb(0, 64, 128);padding:8px}</style>
<main><img class="hero" src="data:image/gif;base64,R0lGODlhAQABAAAAACw=" width="40" height="40">
<button class="cta">Buy</button></main>"""

# Spec 051 over MCP: an uncaught exception three frames deep, for console stacks.
PERF = """<!doctype html><meta charset="utf-8"><title>perf</title>
<main><h1>Insights</h1><p>Lab reading over MCP.</p></main>
<script>
function outer051() { middle051(); }
function middle051() { inner051(); }
function inner051() { throw new Error('boom051'); }
setTimeout(outer051, 50);
</script>"""

PAGES = {"/form-nav": FORM, "/submitted": SUBMITTED, "/consent": CONSENT, "/review": REVIEW, "/perf": PERF}
reports = {}
report_lock = threading.Lock()


class Fixture(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        url = urllib.parse.urlparse(self.path)
        if url.path == "/report":
            query = urllib.parse.parse_qs(url.query)
            with report_lock:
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
    parser.add_argument("--headless", action="store_true", help="serve --headless, no display")
    args = parser.parse_args()

    binary = pathlib.Path(args.binary).resolve()
    session = pathlib.Path(f"/tmp/nautaz-e2e-mcp-{os.getpid()}")
    session.mkdir(mode=0o700)
    (session / "home").mkdir()
    (session / "tmp").mkdir()
    (session / "artifacts").mkdir()
    socket = session / "daemon.sock"
    print(f"session: {session}")

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Fixture)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    base = f"http://127.0.0.1:{server.server_port}"
    xephyr = None
    daemon = None
    mcp = None
    results = []

    def check(name, condition, detail=""):
        results.append((name, bool(condition)))
        print(("PASS " if condition else "FAIL ") + name + (f"  [{detail}]" if detail and not condition else ""))

    def env_for(display):
        value = os.environ.copy()
        value["LD_LIBRARY_PATH"] = str(binary.parent) + (
            ":" + value["LD_LIBRARY_PATH"] if value.get("LD_LIBRARY_PATH") else ""
        )
        value["HOME"] = str(session / "home")
        value["TMPDIR"] = str(session / "tmp")
        value["XDG_CONFIG_HOME"] = str(session / "home" / ".config")
        value["XDG_CACHE_HOME"] = str(session / "home" / ".cache")
        value["NAUTAZ_ARTIFACTS"] = str(session / "artifacts")
        if display:
            value["DISPLAY"] = display
        else:
            value.pop("DISPLAY", None)
        return value

    try:
        display = None if args.headless else (args.display or os.environ.get("DISPLAY"))
        if args.xephyr:
            xephyr = start_xephyr(args.xephyr, session)
            display = args.xephyr
        if not display and not args.headless:
            raise SystemExit("no display: use --xephyr, --display or --headless")

        serve_log = open(session / "serve.log", "wb")
        serve_args = [str(binary), "serve", "--socket", str(socket)]
        if args.headless:
            serve_args.insert(2, "--headless")
        daemon = subprocess.Popen(
            serve_args,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL,
            stderr=serve_log,
            env=env_for(display),
        )
        serve_log.close()
        (session / "serve.pid").write_text(f"{daemon.pid}\n")

        def daemon_ready():
            if not socket.exists():
                return False
            probe = subprocess.run(
                [str(binary), "cli", "capabilities", "--socket", str(socket)],
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                text=True,
                env=env_for(display),
            )
            return probe.returncode == 0

        if not wait_until(daemon_ready, 30):
            raise SystemExit("daemon did not become ready")

        mcp_env = env_for(None)
        mcp_log = open(session / "mcp.log", "wb")
        mcp = subprocess.Popen(
            [str(binary), "mcp", "--socket", str(socket)],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=mcp_log,
            text=True,
            bufsize=1,
            env=mcp_env,
        )
        mcp_log.close()
        (session / "mcp.pid").write_text(f"{mcp.pid}\n")
        counter = 0

        def send(message, raw=False):
            nonlocal counter
            if raw:
                mcp.stdin.write(message + "\n")
            else:
                counter += 1
                message = dict(message)
                message["jsonrpc"] = "2.0"
                message.setdefault("id", str(counter))
                mcp.stdin.write(json.dumps(message) + "\n")
            mcp.stdin.flush()
            return str(counter)

        def read():
            line = mcp.stdout.readline()
            if not line:
                raise AssertionError("MCP closed stdout")
            value = json.loads(line)
            assert value["jsonrpc"] == "2.0", value
            return value

        def rpc(method, params=None, expected_id=None):
            request = {"method": method}
            if params is not None:
                request["params"] = params
            request_id = send(request)
            response = read()
            expected = expected_id if expected_id is not None else request_id
            assert response.get("id") == expected, (expected, response)
            return response

        def notification(method, params=None):
            message = {"method": method}
            if params is not None:
                message["params"] = params
            send(message)

        def tool(name, arguments):
            response = rpc("tools/call", {"name": name, "arguments": arguments})
            assert "result" in response, response
            result = response["result"]
            text = json.loads(result["content"][0]["text"])
            return result, text

        init = rpc(
            "initialize",
            {
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": {"name": "nautaz-e2e", "version": "1"},
            },
        )
        check(
            "initialize",
            init["result"]["protocolVersion"] == "2025-11-25"
            and init["result"]["capabilities"]["tools"]["listChanged"] is False
            and init["result"]["serverInfo"]["name"] == "nautaz",
            init,
        )
        notification("notifications/initialized")
        ping = rpc("ping")
        check("initialized notification has no response", ping["result"] == {}, ping)

        listed = rpc("tools/list")
        names = [tool["name"] for tool in listed["result"]["tools"]]
        check("tools/list has exactly five tools", names == ["workspace", "observe", "act", "run", "inspect"], names)
        check(
            "tool schemas are finite",
            all(tool["inputSchema"]["additionalProperties"] is False for tool in listed["result"]["tools"]),
            listed,
        )
        legacy_hints = {tool["name"]: tool.get("annotations", {}) for tool in listed["result"]["tools"]}
        check(
            "021 legacy tools/list: annotations, no outputSchema, no resultType",
            legacy_hints["observe"].get("readOnlyHint") is True
            and legacy_hints["act"].get("readOnlyHint") is False
            and legacy_hints["act"].get("destructiveHint") is True
            and all("outputSchema" not in tool for tool in listed["result"]["tools"])
            and "resultType" not in listed["result"],
            legacy_hints,
        )
        list_bytes = len(json.dumps(listed["result"], separators=(",", ":")).encode())
        check("021/026/027/032/041/043/044/049/051/052/053 tools/list under 15 360 bytes", list_bytes <= 15360, list_bytes)
        by_tool = {tool["name"]: tool for tool in listed["result"]["tools"]}
        def enum_of(name, *path):
            node = by_tool[name]["inputSchema"]["properties"]
            for key in path:
                node = node[key]
            return node.get("enum", [])
        check(
            "042-B/043-A catalog: workspace profiles/group, act group, inspect connections; no pause/revoke/delete/setPreset",
            {"profiles", "group"} <= set(enum_of("workspace", "action"))
            and "group" in enum_of("act", "action")
            and "connections" in enum_of("inspect", "action")
            and enum_of("workspace", "group", "properties", "action") == ["create", "list", "status", "dissolve", "presets"]
            and enum_of("act", "group", "properties", "action") == ["navigate", "sync", "update"]
            and not any(word in json.dumps(listed["result"]) for word in ('"pause"', '"revoke"', '"resume"', '"setPreset"', '"resetPresets"', '"delete"')),
            {name: enum_of(name, "action") for name in by_tool if name != "run"},
        )
        run_step = by_tool["run"]["inputSchema"]["properties"]["steps"]["items"]["properties"]
        check("043 catalog: run audit steps, simulations, style expect; observe audit assert is a boolean",
              "audit" in run_step["op"]["enum"]
              and {"forcedColors", "contrast", "reducedTransparency", "visionDeficiency", "clear", "rules",
                   "properties", "expect", "pseudo", "state"} <= set(run_step)
              and "boolean" in by_tool["observe"]["inputSchema"]["properties"]["assert"]["type"]
              and "promote" not in json.dumps(listed["result"]),
              sorted(run_step))
        check("043-A workspace annotations: open world (group create loads pages)",
              legacy_hints["workspace"].get("openWorldHint") is True
              and legacy_hints["inspect"].get("openWorldHint") is False, legacy_hints)

        _, created = tool("workspace", {"action": "create", "viewport": {"width": 800, "height": 600}})
        space = created["space"]
        check("workspace create", bool(space), created)
        _, listed_spaces = tool("workspace", {"action": "list"})
        check(
            "workspace list",
            isinstance(listed_spaces, list)
            and any(item.get("id") == space for item in listed_spaces),
            listed_spaces,
        )
        _, workspace_status = tool("workspace", {"action": "status", "space": space})
        check("workspace status", workspace_status["id"] == space, workspace_status)

        _, navigated = tool("act", {"action": "navigate", "space": space, "url": base + "/form-nav"})
        check("act navigate", navigated["accepted"] is True, navigated)
        _, waited = tool("observe", {"action": "wait", "space": space, "condition": {"kind": "load"}, "timeoutMs": 10000})
        check("observe wait load", waited.get("matched") is True, waited)

        _, clicked = tool("act", {"action": "click", "space": space, "x": 100, "y": 40})
        check("act click", "target" in clicked, clicked)
        _, filled = tool("act", {"action": "fill", "space": space, "text": "mcp"})
        check("act fill", "target" in filled, filled)
        _, pressed = tool("act", {"action": "press", "space": space, "key": "Enter"})
        check("act press", pressed.get("accepted") is True, pressed)
        _, submitted = tool(
            "observe",
            {
                "action": "wait",
                "space": space,
                "condition": {"kind": "url", "url": "/submitted", "mode": "contains"},
                "timeoutMs": 10000,
            },
        )
        check("observe wait URL", submitted.get("matched") is True, submitted)
        _, snapshot = tool("observe", {"action": "snapshot", "space": space, "limit": 20})
        check("observe snapshot", snapshot.get("count", 0) >= 1, snapshot)
        node = (snapshot.get("nodes") or [{}])[0]
        check(
            "021 snapshot is compact by default (ref, rect array, no path)",
            snapshot.get("detail") == "compact"
            and "ref" in node
            and isinstance(node.get("rect"), list)
            and "path" not in node,
            snapshot,
        )
        _, full_snapshot = tool("observe", {"action": "snapshot", "space": space, "limit": 20, "detail": "full"})
        full_node = (full_snapshot.get("nodes") or [{}])[0]
        check(
            "021 detail:full returns the daemon snapshot unchanged",
            "path" in full_node and isinstance(full_node.get("rect"), dict) and "detail" not in full_snapshot,
            full_snapshot,
        )

        plan = {
            "space": space,
            "deadlineMs": 15000,
            "variables": {"who": "plan"},
            "steps": [
                {"op": "navigate", "url": base + "/form-nav"},
                {"op": "wait", "condition": {"kind": "load"}},
                {"op": "wait", "condition": {"kind": "selector", "selector": "#n"}},
                {"op": "click", "x": 100, "y": 40},
                {"op": "fill", "text": "${who}"},
                {"op": "press", "key": "Enter"},
                {"op": "wait", "condition": {"kind": "url", "url": "/submitted", "mode": "contains"}},
                {"op": "snapshot", "limit": 10, "as": "snap"},
            ],
        }
        _, plan_result = tool("run", plan)
        check(
            "run typed plan",
            plan_result.get("completed") is True
            and plan_result.get("variables", {}).get("who") == "plan"
            and "snap" in plan_result.get("variables", {}),
            plan_result,
        )

        _, observed_status = tool("observe", {"action": "status", "space": space})
        check("observe status", "/submitted" in observed_status["url"], observed_status)
        _, shot = tool("observe", {"action": "screenshot", "space": space})
        check(
            "observe screenshot",
            isinstance(shot.get("path"), str) and pathlib.Path(shot["path"]).exists(),
            shot,
        )
        _, status = tool("inspect", {"action": "status", "space": space})
        check("inspect status", "/submitted" in status["url"], status)
        _, navigation = tool("inspect", {"action": "navigation", "space": space})
        check("inspect navigation", len(navigation["navigationEvents"]) >= 1, navigation)
        _, capabilities = tool("inspect", {"action": "capabilities"})
        check("inspect capabilities", capabilities.get("engine") == "cef", capabilities)
        _, profile = tool("inspect", {"action": "profile"})
        check("inspect profile-safe info", "profileMode" in profile, profile)
        _, resources = tool("inspect", {"action": "resources", "space": space})
        _, console = tool("inspect", {"action": "console", "space": space})
        _, assets = tool("inspect", {"action": "assets", "space": space})
        check(
            "inspect exposes resource/console summaries and assets",
            resources.get("summary", {}).get("total", 0) >= 1
            and "records" in console
            and "inlineScripts" in assets,
            (resources, console, assets),
        )

        # Spec 029 R3: observe expect (pass, EXPECT_FAILED grouped in details) and an expect step in run.
        passed, expect_ok = tool("observe", {"action": "expect", "space": space,
                                             "assert": {"kind": "text", "text": "Submitted"}})
        check("029 observe expect passes (isError false)",
              passed.get("isError") is False and expect_ok.get("passed") is True, expect_ok)
        failed, expect_bad = tool("observe", {"action": "expect", "space": space, "timeoutMs": 300,
                                              "assert": {"kind": "title", "title": "Nope"}})
        bad = expect_bad.get("error", {})
        check("029 observe expect failure -> isError with EXPECT_FAILED and grouped details",
              failed.get("isError") is True and bad.get("code") == "EXPECT_FAILED"
              and bad.get("details", {}).get("reason") == "mismatch"
              and bad["details"].get("actual", {}).get("title") == "Submitted"
              and "expected" in bad["details"] and bad["details"].get("attempts", 0) >= 1, expect_bad)
        _, expect_plan = tool("run", {"space": space, "steps": [
            {"op": "expect", "assert": {"kind": "url", "url": "/submitted", "match": "contains"}},
            {"op": "expect", "assert": {"kind": "title", "title": "Submitted"}}]})
        check("029 run with expect steps completes",
              expect_plan.get("completed") is True and all(step.get("ok") for step in expect_plan.get("steps", [])),
              expect_plan)
        failed_plan, failed_plan_body = tool("run", {"space": space, "steps": [
            {"op": "expect", "timeoutMs": 0, "assert": {"kind": "title", "title": "Nope"}}]})
        failed_step = (failed_plan_body.get("steps") or failed_plan_body.get("error", {}).get("details", {}).get("steps") or [{}])[0]
        check("029 run with a failing expect step reports EXPECT_FAILED with details",
              "EXPECT_FAILED" in json.dumps(failed_plan_body) and '"mismatch"' in json.dumps(failed_plan_body),
              (failed_plan.get("isError"), failed_plan_body, failed_step))

        # Spec 026 (D6): emulation/policy/route through act; route list/har/trace/record through inspect.
        _, emulated = tool("act", {"action": "emulation", "space": space, "emulation": {
            "geolocation": {"latitude": 35.6762, "longitude": 139.6503}, "permissions": {"geolocation": "grant"},
            "timezone": "Asia/Tokyo", "network": "fast3g"}})
        check("026 act emulation (Tokyo, fast3g)",
              emulated["emulation"]["geolocation"]["latitude"] == 35.6762
              and emulated["emulation"]["network"]["profile"] == "fast3g", emulated)
        _, policy = tool("act", {"action": "policy", "space": space, "policy": {"routes": "allow"}})
        check("026 act policy routes allow", policy["policies"]["routes"] == "allow", policy)
        _, added = tool("act", {"action": "route", "space": space, "route": {
            "action": "add", "rule": {"url": "*/never-requested", "abort": "failed"}}})
        _, routes = tool("inspect", {"action": "route", "space": space, "route": {"action": "list"}})
        check("026 act route add + inspect route list", added["added"] == "rt1" and len(routes["rules"]) == 1, routes)
        wrong = rpc("tools/call", {"name": "act", "arguments": {"action": "route", "space": space, "route": {"action": "list"}}})
        check("026 route list through act -> invalid params (-32602)", wrong.get("error", {}).get("code") == -32602, wrong)
        _, har = tool("inspect", {"action": "har", "space": space})
        check("026 inspect har writes a HAR without bodies", har["format"] == "har/1.2" and har["bodies"] is False
              and har["entries"] >= 1, har)
        _, rec = tool("inspect", {"action": "record", "space": space, "record": {"action": "status"}})
        check("026 inspect record status", "recording" in rec or "active" in rec or "available" in rec, rec)
        _, trace_status = tool("inspect", {"action": "trace", "space": space, "trace": {"action": "status"}})
        check("026 inspect trace status", trace_status.get("active") is False, trace_status)
        tool("act", {"action": "route", "space": space, "route": {"action": "clear"}})
        tool("act", {"action": "emulation", "space": space, "emulation": {"reset": True}})

        # Spec 043 over MCP: review simulations (act emulation), audit assert and its checks
        # (observe + run), canopy style expect (inspect), report sections replay/case.
        tool("inspect", {"action": "evidence", "space": space, "evidenceAction": "start"})
        tool("act", {"action": "navigate", "space": space, "url": base + "/review"})
        wait_until(lambda: tool("workspace", {"action": "status", "space": space})[1].get("title") == "review", 10)
        _, simulated = tool("act", {"action": "emulation", "space": space, "emulation": {
            "forcedColors": "active", "contrast": "more", "reducedTransparency": "reduce",
            "visionDeficiency": "deuteranopia"}})
        state = simulated.get("emulation", {})
        check("043 act emulation simulations",
              state.get("forcedColors") == "active" and state.get("visionDeficiency") == "deuteranopia"
              and state.get("contrast") == "more" and state.get("reducedTransparency") == "reduce", simulated)
        _, cleared = tool("act", {"action": "emulation", "space": space, "emulation": {"clear": ["forcedColors", "contrast"]}})
        state = cleared.get("emulation", {})
        check("043 act emulation clear keeps the other simulations",
              "forcedColors" not in state and "contrast" not in state
              and state.get("visionDeficiency") == "deuteranopia", cleared)
        bad_sim = rpc("tools/call", {"name": "act", "arguments": {"action": "emulation", "space": space,
                                                                   "emulation": {"visionDeficiency": "sepia"}}})
        check("043 unknown simulation value -> invalid params (-32602)", bad_sim.get("error", {}).get("code") == -32602, bad_sim)
        _, sim_plan = tool("run", {"space": space, "steps": [
            {"op": "emulation", "forcedColors": "active"}, {"op": "emulation", "clear": ["forcedColors", "visionDeficiency",
                                                                                      "reducedTransparency"]}]})
        check("043 run emulation steps with a simulation and clear", sim_plan.get("completed") is True, sim_plan)
        _, audited = tool("observe", {"action": "audit", "space": space, "rules": ["img.alt"]})
        failing = [f for f in audited.get("findings", []) if f.get("status") == "fail"]
        finding_check = (failing[0] if failing else {}).get("check") or {}
        check("043 observe audit finds the image without alt with its re-runnable check",
              len(failing) == 1 and finding_check.get("op") == "audit" and finding_check.get("assert") is True, audited)
        asserted, asserted_body = tool("observe", {"action": "audit", "space": space, "rules": ["img.alt"],
                                                  "selector": "img.hero", "assert": True})
        check("043 observe audit assert -> isError EXPECT_FAILED auditFailed",
              asserted.get("isError") is True and asserted_body.get("error", {}).get("code") == "EXPECT_FAILED"
              and asserted_body["error"].get("details", {}).get("reason") == "auditFailed", asserted_body)
        _, passing = tool("observe", {"action": "audit", "space": space, "rules": ["name.interactive"], "assert": True})
        check("043 observe audit assert passes when no rule fails", passing.get("summary", {}).get("fail") == 0, passing)
        wrong_assert = rpc("tools/call", {"name": "observe", "arguments": {"action": "audit", "space": space,
                                                                          "assert": {"kind": "text"}}})
        check("043 audit assert must be a boolean (-32602)", wrong_assert.get("error", {}).get("code") == -32602, wrong_assert)
        _, styled = tool("inspect", {"action": "canopy", "space": space, "canopy": {
            "action": "style", "selector": ".cta", "properties": ["color"], "expect": {"color": "rgb(255, 255, 255)"}}})
        check("043 inspect canopy style expect passes", styled.get("total") == 1, styled)
        mismatch, mismatch_body = tool("inspect", {"action": "canopy", "space": space, "canopy": {
            "action": "style", "selector": ".cta", "expect": {"color": "rgb(1, 2, 3)"}}})
        check("043 inspect canopy style expect mismatch -> EXPECT_FAILED styleMismatch",
              mismatch.get("isError") is True and mismatch_body.get("error", {}).get("code") == "EXPECT_FAILED"
              and mismatch_body["error"].get("details", {}).get("reason") == "styleMismatch", mismatch_body)
        style_through_act = rpc("tools/call", {"name": "act", "arguments": {"action": "canopy", "space": space, "canopy": {
            "action": "style", "selector": ".cta", "expect": {"color": "red"}}}})
        check("043 canopy style expect through act -> invalid params (-32602)",
              style_through_act.get("error", {}).get("code") == -32602, style_through_act)
        checks_plan, checks_body = tool("run", {"space": space, "stopOnError": False, "steps": [
            {"op": "canopy", "action": "style", "selector": ".cta", "properties": ["color"],
             "expect": {"color": "rgb(255, 255, 255)"}},
            {"op": "audit", "rules": ["name.interactive"], "assert": True},
            finding_check or {"op": "audit", "rules": ["img.alt"], "assert": True}]})
        plan_text = json.dumps(checks_body)
        plan_steps = checks_body.get("steps") or checks_body.get("error", {}).get("details", {}).get("steps") or []
        check("043 run: style expect and audit assert steps pass, the finding's check fails while the defect is there",
              len(plan_steps) == 3 and plan_steps[0].get("ok") is True and plan_steps[1].get("ok") is True
              and plan_steps[2].get("ok") is False and "auditFailed" in plan_text, (checks_plan.get("isError"), checks_body))
        tool("act", {"action": "emulation", "space": space, "emulation": {"reset": True}})
        tool("inspect", {"action": "evidence", "space": space, "evidenceAction": "stop"})
        _, preview = tool("inspect", {"action": "evidence", "space": space, "evidenceAction": "exportPreview",
                                      "report": {"format": "html", "sections": {"replay": False, "case": False}}})
        _, exported = tool("inspect", {"action": "evidence", "space": space, "evidenceAction": "export",
                                       "report": {"format": "html", "expect": preview.get("manifestHash", ""),
                                                  "sections": {"replay": False, "case": False}}})
        hidden_path = pathlib.Path(exported.get("report", {}).get("path", "/nonexistent"))
        # The export of a session rewrites the same report.html: read it before the next one.
        hidden_text = hidden_path.read_text() if hidden_path.exists() else ""
        _, full_export = tool("inspect", {"action": "evidence", "space": space, "evidenceAction": "export",
                                          "report": {"format": "html"}})
        full_html = pathlib.Path(full_export.get("report", {}).get("path", "/nonexistent"))
        check("044-B report sections: replay and case hidden on request, present by default",
              hidden_text and full_html.exists()
              and 'id="replay"' not in hidden_text and 'id="case"' not in hidden_text
              and 'id="replay"' in full_html.read_text() and 'id="case"' in full_html.read_text(),
              (exported, full_export))
        bad_section = rpc("tools/call", {"name": "inspect", "arguments": {"action": "evidence", "space": space,
                                                                         "evidenceAction": "export",
                                                                         "report": {"sections": {"summary": False}}}})
        check("044-B a section that cannot be hidden -> invalid params (-32602)",
              bad_section.get("error", {}).get("code") == -32602, bad_section)

        # Spec 032 R2: claim/release through workspace; the token is returned once.
        _, claimed = tool("workspace", {"action": "claim", "space": space, "owner": "mcp-e2e", "ttlMs": 60000})
        lease = claimed.get("lease")
        check("032 R2 workspace claim returns a lease token", isinstance(lease, str) and len(lease) >= 8, claimed)
        other = subprocess.run([str(binary), "cli", "space.claim", json.dumps({"space": space, "owner": "other"}),
                                "--socket", str(socket)], capture_output=True, text=True, env=env_for(None))
        check("032 R2 a second client cannot claim the leased space (LEASE_BUSY)", "LEASE_BUSY" in other.stdout + other.stderr,
              other.stdout + other.stderr)
        blocked, blocked_body = tool("act", {"action": "navigate", "space": space, "url": base + "/consent"})
        check("032 R2 act without the lease is refused", blocked.get("isError") is True
              and blocked_body["error"]["code"] in ("LEASE_REQUIRED", "LEASE_MISMATCH"), blocked_body)
        _, status_leased = tool("workspace", {"action": "status", "space": space})
        check("032 R2 status never shows the token", lease not in json.dumps(status_leased), status_leased.get("lease"))
        _, released = tool("workspace", {"action": "release", "space": space, "lease": lease})
        check("032 R2 workspace release frees the space", "LEASE" not in json.dumps(released) or released.get("released") is True, released)

        # Spec 032 R4: consent through act, reject only.
        tool("act", {"action": "navigate", "space": space, "url": base + "/consent"})
        wait_until(lambda: tool("workspace", {"action": "status", "space": space})[1].get("title") == "banner", 10)
        accept = rpc("tools/call", {"name": "act", "arguments": {"action": "consent", "space": space,
                                                                 "consent": {"action": "accept", "selector": "#accept"}}})
        check("032 R4 consent accept over MCP is refused and names the CLI",
              accept.get("error", {}).get("code") == -32602 and "nautaz cli consent" in accept["error"]["message"], accept)
        _, rejected = tool("act", {"action": "consent", "space": space, "consent": {"action": "reject", "selector": "#reject"}})
        _, after = tool("workspace", {"action": "status", "space": space})
        check("032 R4 consent reject over MCP clicks reject", rejected.get("clicked") is True and after.get("title") == "rejected",
              (rejected, after.get("title")))
        # Back to the page the later checks (029, modern era) expect.
        tool("act", {"action": "navigate", "space": space, "url": base + "/submitted"})
        wait_until(lambda: tool("workspace", {"action": "status", "space": space})[1].get("title") == "Submitted", 10)


        # Specs 042-B and 043-A over MCP, least privilege: QA profiles (list, open), the
        # daemon's connections (list), review groups (lifecycle in workspace, changes in act).
        def cli(method, params):
            return subprocess.run([str(binary), "cli", method, json.dumps(params), "--socket", str(socket)],
                                  capture_output=True, text=True, env=env_for(None))

        made = cli("profiles", {"action": "create", "name": "qa-e2e"})
        check("042-B the CLI creates a QA profile", made.returncode == 0, made.stdout + made.stderr)
        _, profiles = tool("workspace", {"action": "profiles"})
        check("042-B workspace profiles lists the QA profiles",
              "qa-e2e" in [row.get("name") for row in profiles.get("profiles", [])], profiles)
        _, on_profile = tool("workspace", {"action": "create", "profile": "qa-e2e"})
        profile_space = on_profile.get("space")
        check("042-B workspace create {profile} opens a space on it", bool(profile_space), on_profile)
        _, profiles = tool("workspace", {"action": "profiles"})
        row = next((r for r in profiles.get("profiles", []) if r.get("name") == "qa-e2e"), {})
        check("042-B the profile is busy with that space", row.get("busy") is True and row.get("space") == profile_space, row)
        busy, busy_body = tool("workspace", {"action": "create", "profile": "qa-e2e"})
        check("042-B a second space on the same profile -> PROFILE_BUSY",
              busy.get("isError") is True and busy_body.get("error", {}).get("code") == "PROFILE_BUSY", busy_body)
        bad_name = rpc("tools/call", {"name": "workspace", "arguments": {"action": "create", "profile": "Bad Name"}})
        check("042-B an invalid profile name -> -32602 before the daemon",
              bad_name.get("error", {}).get("code") == -32602, bad_name)
        _, closed_profile = tool("workspace", {"action": "close", "space": profile_space})
        check("042-B closing the space frees the profile", closed_profile.get("closing") is True
              and wait_until(lambda: next((r for r in tool("workspace", {"action": "profiles"})[1].get("profiles", [])
                                           if r.get("name") == "qa-e2e"), {}).get("busy") is False, 10), closed_profile)
        refused = [rpc("tools/call", {"name": name, "arguments": arguments}) for name, arguments in [
            ("workspace", {"action": "profiles", "name": "qa-e2e", "confirm": True}),
            ("workspace", {"action": "profiles", "profiles": {"action": "delete", "name": "qa-e2e", "confirm": True}}),
            ("inspect", {"action": "profiles"}),
            ("inspect", {"action": "connections", "connection": "mcp-x"}),
            ("inspect", {"action": "connections", "connections": {"action": "pause", "connection": "mcp-x"}}),
            ("act", {"action": "connections", "space": space}),
            ("workspace", {"action": "connections"}),
        ]]
        check("042-B profile delete and connection pause/resume/revoke are not reachable over MCP",
              all(r.get("error", {}).get("code") == -32602 for r in refused), refused)
        still = cli("profiles", {})
        check("042-B the profile is still there", made.returncode == 0 and '"qa-e2e"' in still.stdout, still.stdout)
        _, conns = tool("inspect", {"action": "connections"})
        mine = [c for c in conns.get("connections", []) if c.get("client") == "nautaz-e2e"]
        check("042-B inspect connections lists this MCP session, read only",
              len(mine) == 1 and mine[0].get("via") == "mcp" and mine[0].get("state") == "active"
              and str(mine[0].get("id", "")).startswith("mcp-"), conns)

        _, made_group = tool("workspace", {"action": "group", "group": {
            "action": "create", "presets": ["mobile", "desktop"], "url": base + "/form-nav"}})
        group = made_group.get("group", {})
        gid = group.get("id")
        members = [m.get("space") for m in group.get("members", [])]
        check("043-A workspace group create opens two members and loads the url in both",
              bool(gid) and len(members) == 2 and group.get("leader") == members[0]
              and all(m.get("ok") for m in made_group.get("navigation", [])) and len(made_group.get("navigation", [])) == 2,
              made_group)
        _, gstatus = tool("workspace", {"action": "group", "group": {"action": "status", "group": gid}})
        widths = [(m.get("viewport") or {}).get("width") for m in gstatus.get("members", [])]
        check("043-A workspace group status: member viewports (mobile 390, desktop 1440)", widths == [390, 1440], gstatus)
        _, glist = tool("workspace", {"action": "group", "group": {"action": "list"}})
        _, gpresets = tool("workspace", {"action": "group", "group": {"action": "presets"}})
        check("043-A workspace group list and presets (read)",
              any(g.get("id") == gid for g in glist.get("groups", [])) and len(gpresets.get("presets", [])) == 3,
              (glist, gpresets))
        _, member_claim = tool("workspace", {"action": "claim", "space": members[1], "owner": "other-agent"})
        member_lease = member_claim.get("lease")
        _, nav_blocked = tool("act", {"action": "group", "group": {"action": "navigate", "group": gid, "url": base + "/submitted"}})
        outcome = {m.get("space"): m for m in nav_blocked.get("members", [])}
        check("043-A act group navigate respects member leases (leased member refused, the other moves)",
              nav_blocked.get("succeeded") == 1 and nav_blocked.get("failed") == 1
              and outcome.get(members[1], {}).get("error", {}).get("code") in ("LEASE_REQUIRED", "LEASE_MISMATCH"),
              nav_blocked)
        _, nav_leased = tool("act", {"action": "group", "group": {"action": "navigate", "group": gid,
                                                                 "url": base + "/submitted", "leases": {members[1]: member_lease}}})
        check("043-A act group navigate with the member's lease moves both", nav_leased.get("succeeded") == 2, nav_leased)
        tool("workspace", {"action": "release", "space": members[1], "lease": member_lease})
        _, synced = tool("act", {"action": "group", "group": {"action": "sync", "group": gid, "scroll": True, "navigation": True}})
        _, updated = tool("act", {"action": "group", "group": {"action": "update", "group": gid, "leader": members[1]}})
        check("043-A act group sync and update",
              synced.get("group", {}).get("sync", {}).get("scroll") is True
              and updated.get("group", {}).get("leader") == members[1], (synced, updated))
        wrong_tool = [rpc("tools/call", {"name": name, "arguments": {"action": "group", "group": g}}) for name, g in [
            ("workspace", {"action": "navigate", "group": gid, "url": base + "/form-nav"}),
            ("act", {"action": "dissolve", "group": gid}),
            ("act", {"action": "setPreset", "id": "mobile", "preset": {"width": 400, "height": 800, "dpr": 2, "touch": True}}),
            ("workspace", {"action": "resetPresets"}),
            ("act", {"action": "navigate", "group": gid, "url": "file:///etc/passwd"}),
        ]]
        check("043-A group: wrong tool, saved presets and non-web URLs -> -32602",
              all(r.get("error", {}).get("code") == -32602 for r in wrong_tool), wrong_tool)
        _, dissolved = tool("workspace", {"action": "group", "group": {"action": "dissolve", "group": gid, "close": True}})
        _, after_spaces = tool("workspace", {"action": "list"})
        open_ids = {item.get("id") for item in after_spaces}
        check("043-A workspace group dissolve close:true closes the members",
              dissolved.get("dissolved") == gid and not (set(members) & open_ids) and space in open_ids, (dissolved, open_ids))

        # Spec 051 over MCP (D4): insights and the heap summary by inspect, insights as a
        # run step, console stacks, and the heap policy only from the user's CLI.
        check("051 catalog: inspect insights/heap, run insights steps",
              {"insights", "heap"} <= set(enum_of("inspect", "action"))
              and "insights" in by_tool["run"]["inputSchema"]["properties"]["steps"]["items"]["properties"]["op"]["enum"],
              enum_of("inspect", "action"))
        tool("act", {"action": "navigate", "space": space, "url": base + "/perf"})
        wait_until(lambda: tool("workspace", {"action": "status", "space": space})[1].get("title") == "perf", 10)
        time.sleep(0.5)
        _, insights = tool("inspect", {"action": "insights", "space": space, "save": "mcp-before"})
        attribution = insights.get("attribution", {})
        check("051 inspect insights: lab findings with LCP/CLS/INP attribution, saved",
              insights.get("lab") is True and isinstance(insights.get("findings"), list)
              and {"lcp", "cls", "inp"} <= set(attribution) and insights.get("saved") == "mcp-before", insights)
        _, again = tool("inspect", {"action": "insights", "space": space, "against": "mcp-before"})
        check("051 inspect insights against: a verdict for the same page",
              again.get("against", {}).get("verdict") in {"clean", "unchanged", "improved", "fixed", "regressed"}, again)
        bad_rule = rpc("tools/call", {"name": "inspect", "arguments": {"action": "insights", "space": space,
                                                                       "rules": ["lighthouseScore"]}})
        check("051 insights unknown rule -> invalid params (-32602)", bad_rule.get("error", {}).get("code") == -32602, bad_rule)
        _, perf_plan = tool("run", {"space": space, "steps": [{"op": "insights", "rules": ["lcpBreakdown"], "as": "perf"}]})
        check("051 run insights step (read, rules)", perf_plan.get("completed") is True, perf_plan)
        _, metrics_051 = tool("inspect", {"action": "metrics", "space": space, "scope": "page"})
        lcp_metric = next((m for m in metrics_051.get("metrics", []) if m.get("name") == "lcp"), {})
        check("051 inspect metrics passes the attribution through", "attribution" in json.dumps(metrics_051), lcp_metric)
        def stacked():
            _, console = tool("inspect", {"action": "console", "space": space, "level": "error"})
            return next((m for m in console.get("records", []) if "boom051" in m.get("message", "") and m.get("stack")), None)
        thrown = wait_until(stacked, 10)
        names = [f.get("function") for f in ((thrown or {}).get("stack") or {}).get("frames", [])]
        check("051 inspect console: the uncaught exception carries its three frames",
              names[:3] == ["inner051", "middle051", "outer051"], thrown)
        local_maps = rpc("tools/call", {"name": "inspect", "arguments": {"action": "console", "space": space,
                                                                         "sourceMaps": {"dir": "/tmp"}}})
        check("051 console sourceMaps.dir (local files) is CLI-only (-32602)",
              local_maps.get("error", {}).get("code") == -32602, local_maps)
        _, heap_list = tool("inspect", {"action": "heap", "space": space, "heap": {"action": "list"}})
        check("051 inspect heap list", heap_list.get("action") == "list" and heap_list.get("snapshots") == [], heap_list)
        denied, denied_body = tool("inspect", {"action": "heap", "space": space, "heap": {"action": "snapshot"}})
        check("051 heap snapshot without the user's policy -> isError POLICY_DENY",
              denied.get("isError") is True and denied_body.get("error", {}).get("code") == "POLICY_DENY", denied_body)
        heap_policy = rpc("tools/call", {"name": "act", "arguments": {"action": "policy", "space": space,
                                                                      "policy": {"heap": "allow"}}})
        check("051 policy heap is never settable over MCP (-32602)",
              heap_policy.get("error", {}).get("code") == -32602, heap_policy)
        allowed = cli("policy", {"space": space, "heap": "allow"})
        check("051 the user allows heap snapshots with the CLI", allowed.returncode == 0, allowed.stdout + allowed.stderr)
        _, shot_a = tool("inspect", {"action": "heap", "space": space, "heap": {"action": "snapshot", "name": "mcp-a"}})
        _, shot_b = tool("inspect", {"action": "heap", "space": space, "heap": {"action": "snapshot", "name": "mcp-b"}})
        allowed_keys = {"space", "action", "id", "name", "path", "bytes", "takenAtMs", "summary"}
        check("051 inspect heap snapshot: summary and path only",
              set(shot_a) <= allowed_keys and str(shot_a.get("path", "")).endswith(".heapsnapshot")
              and shot_a.get("summary", {}).get("nodeCount", 0) > 0, shot_a)
        _, heap_cmp = tool("inspect", {"action": "heap", "space": space,
                                        "heap": {"action": "compare", "before": "mcp-a", "after": "mcp-b"}})
        check("051 inspect heap compare by name", isinstance(heap_cmp.get("comparison"), dict)
              and shot_b.get("name") == "mcp-b", heap_cmp)
        cli("policy", {"space": space, "heap": "deny"})
        tool("act", {"action": "navigate", "space": space, "url": base + "/submitted"})
        wait_until(lambda: tool("workspace", {"action": "status", "space": space})[1].get("title") == "Submitted", 10)

        error, error_body = tool("act", {"action": "click", "space": space, "x": 600, "y": 500})
        check(
            "daemon error becomes isError",
            error["isError"] is True and error_body["error"]["code"] == "NO_TARGET",
            error,
        )

        unknown_method = rpc("no/such/method")
        check("unknown method -> -32601", unknown_method["error"]["code"] == -32601, unknown_method)
        unknown_tool = rpc("tools/call", {"name": "eval", "arguments": {}})
        check("unknown tool -> -32602", unknown_tool["error"]["code"] == -32602, unknown_tool)
        invalid_params = rpc("tools/call", {})
        check("invalid params -> -32602", invalid_params["error"]["code"] == -32602, invalid_params)

        send("{bad", raw=True)
        parse_error = read()
        check("malformed JSON -> -32700", parse_error["error"]["code"] == -32700 and parse_error["id"] is None, parse_error)
        notification("notifications/cancelled", {"requestId": "never"})
        after_cancel = rpc("ping")
        check("cancellation notification does not hang or respond", after_cancel["result"] == {}, after_cancel)

        # Spec 021: a 2026-07-28 client in a fresh process, no initialize at all.
        modern_log = open(session / "mcp-modern.log", "wb")
        modern = subprocess.Popen(
            [str(binary), "mcp", "--socket", str(socket)],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=modern_log,
            text=True,
            bufsize=1,
            env=mcp_env,
        )
        modern_log.close()
        modern_ids = iter(range(1000, 2000))
        meta = {
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientCapabilities": {},
            "io.modelcontextprotocol/clientInfo": {"name": "nautaz-e2e", "version": "1"},
        }

        def mrpc(method, params=None, version_meta=None):
            request_id = next(modern_ids)
            params = dict(params or {})
            params["_meta"] = meta if version_meta is None else version_meta
            modern.stdin.write(json.dumps({"jsonrpc": "2.0", "id": request_id, "method": method, "params": params}) + "\n")
            modern.stdin.flush()
            line = modern.stdout.readline()
            if not line:
                raise AssertionError("modern MCP closed stdout")
            response = json.loads(line)
            assert response.get("id") == request_id, (request_id, response)
            return response

        def mtool(name, arguments):
            response = mrpc("tools/call", {"name": name, "arguments": arguments})
            assert "result" in response, response
            return response["result"]

        discover = mrpc("server/discover")
        dresult = discover.get("result", {})
        check(
            "021 server/discover without initialize",
            dresult.get("resultType") == "complete"
            and "2026-07-28" in dresult.get("supportedVersions", [])
            and "2025-11-25" in dresult.get("supportedVersions", [])
            and dresult.get("capabilities") == {"tools": {}}
            and dresult.get("_meta", {}).get("io.modelcontextprotocol/serverInfo", {}).get("name") == "nautaz"
            and dresult.get("ttlMs", 0) > 0
            and dresult.get("cacheScope") == "public",
            discover,
        )
        mlisted = mrpc("tools/list").get("result", {})
        mtools = mlisted.get("tools", [])
        check(
            "021 modern tools/list: resultType, ttlMs, cacheScope, outputSchema, annotations",
            mlisted.get("resultType") == "complete"
            and mlisted.get("ttlMs", 0) > 0
            and mlisted.get("cacheScope") == "public"
            and [tool["name"] for tool in mtools] == ["workspace", "observe", "act", "run", "inspect"]
            and all("outputSchema" in tool and "annotations" in tool for tool in mtools),
            mlisted,
        )
        unsupported = mrpc("tools/list", version_meta=dict(meta, **{"io.modelcontextprotocol/protocolVersion": "1900-01-01"}))
        check(
            "021 unsupported version -> -32022 with supported list",
            unsupported.get("error", {}).get("code") == -32022
            and unsupported["error"].get("data") == {"supported": ["2026-07-28", "2025-11-25"], "requested": "1900-01-01"},
            unsupported,
        )
        no_caps = mrpc("tools/list", version_meta={"io.modelcontextprotocol/protocolVersion": "2026-07-28"})
        check("021 modern request without clientCapabilities -> -32602", no_caps.get("error", {}).get("code") == -32602, no_caps)
        removed_ping = mrpc("ping")
        check("021 ping is not a 2026-07-28 method -> -32601", removed_ping.get("error", {}).get("code") == -32601, removed_ping)

        mstatus = mtool("workspace", {"action": "status", "space": space})
        check(
            "021 call without initialize: structuredContent + text JSON, compact status",
            mstatus.get("resultType") == "complete"
            and mstatus.get("isError") is False
            and mstatus.get("structuredContent", {}).get("id") == space
            and json.loads(mstatus["content"][0]["text"]) == mstatus["structuredContent"]
            and "cursor" not in mstatus["structuredContent"],
            mstatus,
        )
        mlist = mtool("workspace", {"action": "list"})
        check(
            "021 structuredContent may be an array (workspace list)",
            isinstance(mlist.get("structuredContent"), list)
            and any(item.get("id") == space for item in mlist["structuredContent"]),
            mlist,
        )
        msnap = mtool("observe", {"action": "snapshot", "space": space, "limit": 5})
        check(
            "021 modern snapshot compact in structuredContent",
            msnap.get("structuredContent", {}).get("detail") == "compact"
            and all("path" not in node for node in msnap["structuredContent"].get("nodes", [])),
            msnap,
        )
        minline = mtool("observe", {"action": "screenshot", "space": space, "inline": True})
        images = [item for item in minline.get("content", []) if item.get("type") == "image"]
        png = base64.b64decode(images[0]["data"]) if images else b""
        check(
            "021 screenshot inline:true returns MCP image content (PNG)",
            len(images) == 1
            and images[0].get("mimeType") == "image/png"
            and png.startswith(b"\x89PNG\r\n\x1a\n")
            and png == pathlib.Path(minline["structuredContent"]["path"]).read_bytes(),
            {k: v for k, v in minline.items() if k != "content"},
        )
        mplain = mtool("observe", {"action": "screenshot", "space": space})
        check(
            "021 screenshot without inline stays a path (no image bytes)",
            [item["type"] for item in mplain.get("content", [])] == ["text"],
            mplain,
        )
        minvalid = mtool("act", {"action": "eval", "space": space})
        minvalid_text = json.loads(minvalid["content"][0]["text"]) if minvalid.get("content") else {}
        check(
            "021 modern argument error -> isError tool result (not -32602)",
            minvalid.get("isError") is True and minvalid_text.get("error", {}).get("code") == "INVALID_ARGUMENT",
            minvalid,
        )
        maccept = mtool("act", {"action": "consent", "space": space, "consent": {"action": "accept", "selector": "#accept"}})
        maccept_body = json.loads(maccept["content"][0]["text"])
        check("032 R4 2026-07-28 consent accept -> isError CONSENT_REJECT_ONLY",
              maccept.get("isError") is True and maccept_body["error"]["code"] == "CONSENT_REJECT_ONLY", maccept)
        mdaemon_error = mtool("act", {"action": "click", "space": space, "x": 600, "y": 500})
        check(
            "021 modern daemon error -> isError without structuredContent",
            mdaemon_error.get("isError") is True and "structuredContent" not in mdaemon_error,
            mdaemon_error,
        )
        mexpect = mtool("observe", {"action": "expect", "space": space,
                                    "assert": {"kind": "url", "url": "/submitted", "match": "contains"}})
        check("029 modern observe expect passes in structuredContent",
              mexpect.get("isError") is False and mexpect.get("structuredContent", {}).get("passed") is True, mexpect)
        mexpect_bad = mtool("observe", {"action": "expect", "space": space, "timeoutMs": 300,
                                        "assert": {"kind": "title", "title": "Nope"}})
        mbad = json.loads(mexpect_bad["content"][0]["text"]).get("error", {}) if mexpect_bad.get("content") else {}
        check("029 modern observe expect failure -> isError, EXPECT_FAILED, details, no structuredContent",
              mexpect_bad.get("isError") is True and "structuredContent" not in mexpect_bad
              and mbad.get("code") == "EXPECT_FAILED" and mbad.get("details", {}).get("reason") == "mismatch", mexpect_bad)
        mplan = mtool("run", {"space": space, "steps": [
            {"op": "expect", "assert": {"kind": "title", "title": "Submitted"}}]})
        check("029 modern run with an expect step",
              mplan.get("isError") is False and mplan.get("structuredContent", {}).get("completed") is True, mplan)
        tool("act", {"action": "navigate", "space": space, "url": base + "/review"})
        wait_until(lambda: tool("workspace", {"action": "status", "space": space})[1].get("title") == "review", 10)
        msim = mtool("act", {"action": "emulation", "space": space, "emulation": {"visionDeficiency": "protanopia"}})
        check("043 modern act emulation simulation in structuredContent",
              msim.get("isError") is False
              and msim.get("structuredContent", {}).get("emulation", {}).get("visionDeficiency") == "protanopia", msim)
        mclear = mtool("act", {"action": "emulation", "space": space, "emulation": {"clear": ["visionDeficiency"]}})
        check("043 modern act emulation clear",
              "visionDeficiency" not in mclear.get("structuredContent", {}).get("emulation", {}), mclear)
        maudit = mtool("observe", {"action": "audit", "space": space, "rules": ["img.alt"], "assert": True})
        check("043 modern observe audit assert -> isError EXPECT_FAILED, no structuredContent",
              maudit.get("isError") is True and "structuredContent" not in maudit
              and "auditFailed" in maudit["content"][0]["text"], maudit)
        msection = mtool("inspect", {"action": "evidence", "space": space, "evidenceAction": "exportPreview",
                                     "report": {"sections": {"summary": False}}})
        check("044-B modern era: a section that cannot be hidden is an INVALID_ARGUMENT tool error",
              msection.get("isError") is True and "INVALID_ARGUMENT" in msection["content"][0]["text"], msection)
        tool("act", {"action": "navigate", "space": space, "url": base + "/submitted"})
        mworkspace = next((t for t in mtools if t["name"] == "workspace"), {})
        mprofiles = mtool("workspace", {"action": "profiles"})
        check("042-B/043-A modern era: same new actions, profiles list in structuredContent",
              {"profiles", "group"} <= set(mworkspace.get("inputSchema", {}).get("properties", {}).get("action", {}).get("enum", []))
              and mworkspace.get("annotations", {}).get("openWorldHint") is True
              and mprofiles.get("isError") is False
              and "qa-e2e" in [r.get("name") for r in mprofiles.get("structuredContent", {}).get("profiles", [])],
              mprofiles)
        mpause = mtool("inspect", {"action": "connections", "connections": {"action": "pause", "connection": "mcp-x"}})
        check("042-B modern era: a pause attempt is an INVALID_ARGUMENT tool error",
              mpause.get("isError") is True and "INVALID_ARGUMENT" in mpause["content"][0]["text"], mpause)
        legacy_init = mrpc("initialize", {"protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": {"name": "x", "version": "1"}})
        check(
            "021 initialize still answers the legacy revision in the same process",
            legacy_init.get("result", {}).get("protocolVersion") == "2025-11-25",
            legacy_init,
        )
        modern.stdin.close()
        modern.wait(timeout=20)
        check("021 modern MCP exits cleanly after EOF", modern.returncode == 0, modern.returncode)

        _, closed = tool("workspace", {"action": "close", "space": space})
        check("workspace close", closed.get("closing") is True, closed)

        shutdown = subprocess.run(
            [str(binary), "cli", "shutdown", "--socket", str(socket)],
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            env=env_for(display),
        )
        check("daemon shutdown", shutdown.returncode == 0, shutdown.stderr)
        mcp.stdin.close()
        mcp.wait(timeout=20)
        check("MCP exits cleanly after EOF", mcp.returncode == 0, mcp.returncode)
        mcp = None
        daemon.wait(timeout=20)
        check("daemon exits cleanly", daemon.returncode == 0, daemon.returncode)
        daemon = None
        check("MCP ran without DISPLAY", "DISPLAY" not in mcp_env)
    finally:
        terminate(mcp, "mcp")
        terminate(daemon, "daemon")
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
    print("PASS F17 MCP stdio")
    shutil.rmtree(session, ignore_errors=True)
    sys.exit(0)


if __name__ == "__main__":
    main()
