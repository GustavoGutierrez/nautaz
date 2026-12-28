#!/usr/bin/env python3
"""Spec 042-B window E2E: who-acts chips, the Activity provenance filter, «Agentes» and
«Perfiles de QA» in Settings, and the manual control (real CEF, desktop build).

Opens the window briefly on the existing display (never Xephyr) with its own `--socket` and
an isolated HOME/XDG/config, local fixtures only, and checks through `ui.view` and the
`ui.supervision` hook (same paths as the buttons):
  - W1 two tagged clients and the CLI act on two spaces: the header chip names the last
       actor («Claude Code», «Cliente local»/"Local client", «Codex») with its mark.
  - W2 the inspector's Actividad tab lists the provenances and filters by one.
  - W3 «Agentes»: rows with Pausar/Revocar; pause refuses the client with no effect and
       the chip says so; resume; revoke asks first, then refuses everything.
  - W3b a plan running when its client is paused ends (never interrupted) and the row
       says what it applied («aplicado en parte», steps N of M).
  - W4 «Perfiles de QA»: create, open a space on it (chip), busy for a second space,
       manual control input recorded as «user», close frees it, delete.
Screenshots (`--shots DIR`) in dark/light and es/en; look at them.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  DISPLAY=:1 python3 examples/e2e_s3_supervision_ui.py $PWD/target/debug/nautaz --shots DIR
"""
import argparse
import http.server
import json
import os
import pathlib
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from e2e_s3_canopy import App, Results, own_window, wait_for  # noqa: E402

PAGE = """<!doctype html><html lang="en"><meta charset="utf-8"><title>{title}</title>
<body style="margin:0;font:16px sans-serif;background:#f6f7f9"><h1 style="margin:24px">{title}</h1>
<input id="q" placeholder="type here" style="position:absolute;left:24px;top:90px;width:260px;height:34px;font-size:16px">
"""


def fixtures():
    class Handler(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            title = self.path.strip("/").split("?")[0] or "home"
            body = PAGE.format(title=title).encode()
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


def tagged(sock, method, params, client):
    request = {"id": "t", "method": method, "params": params, "client": client}
    with socket.socket(socket.AF_UNIX) as s:
        s.settimeout(60)
        s.connect(str(sock))
        s.sendall((json.dumps(request) + "\n").encode())
        data = b""
        while not data.endswith(b"\n"):
            chunk = s.recv(65536)
            if not chunk:
                break
            data += chunk
    return json.loads(data)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    parser.add_argument("--monitor")
    parser.add_argument("--shots")
    options = parser.parse_args()
    if not os.environ.get("DISPLAY"):
        raise SystemExit("needs DISPLAY (the window opens briefly on the existing display)")
    shots = pathlib.Path(options.shots) if options.shots else None
    if shots:
        shots.mkdir(parents=True, exist_ok=True)
    binary = str(pathlib.Path(options.binary).resolve())
    work = pathlib.Path(tempfile.mkdtemp(prefix="nautaz-e2e-042b-ui-"))
    home = work / "home"
    home.mkdir()
    env = dict(os.environ, LD_LIBRARY_PATH=str(pathlib.Path(binary).parent), HOME=str(home),
               XDG_CONFIG_HOME=str(home / ".config"), XDG_DATA_HOME=str(home / ".local/share"),
               NAUTAZ_ARTIFACTS=str(work / "artifacts"), NAUTAZ_CONFIG_DIR=str(work / "config"))
    for key in ("NAUTAZ_PROFILE", "NAUTAZ_CLIENT_ID", "NAUTAZ_CLIENT_NAME", "NAUTAZ_QA_PROFILES_DIR"):
        env.pop(key, None)
    server = fixtures()
    base = f"http://127.0.0.1:{server.server_address[1]}"
    r = Results()
    app = App(binary, work, env, window=True, monitor=options.monitor)
    wid = None
    A = {"id": "mcp-a1", "kind": "mcp", "name": "claude-code", "version": "2.1"}
    B = {"id": "mcp-b1", "kind": "mcp", "name": "codex-mcp-client", "version": "0.174"}

    def capture(name):
        if shots and wid:
            time.sleep(1.2)
            subprocess.run(["import", "-window", wid, str(shots / name)], check=False)
            print("shot:", shots / name, flush=True)

    def view(params=None):
        return app.stdin("ui.view", params or {})["result"]

    def sup(params=None):
        return app.stdin("ui.supervision", params or {})

    def cli(method, params):
        done = subprocess.run([binary, "cli", method, json.dumps(params), "--socket", str(app.sock)],
                              capture_output=True, text=True, env=env, timeout=60)
        return json.loads(done.stdout.strip().splitlines()[-1])

    def settings(theme, locale):
        app.stdin("ui.settings", {"theme": theme, "locale": locale})

    try:
        if not r.check("W0 window ready on its own socket", app.wait_ready()):
            return 1
        wid = own_window(app.process.pid) if shots else None
        settings("dark", "es")
        s1 = tagged(app.sock, "space.create", {"viewport": {"width": 900, "height": 560}}, A)["result"]["space"]
        tagged(app.sock, "navigate", {"space": s1, "url": base + "/tienda"}, A)
        s2 = tagged(app.sock, "space.create", {"viewport": {"width": 900, "height": 560}}, B)["result"]["space"]
        cli("navigate", {"space": s2, "url": base + "/panel"})
        time.sleep(1.0)
        actors = wait_for(lambda: (lambda v: v if v["actors"].get(s1) and v["actors"].get(s2) else None)(view()), 10)
        actors = (actors or view())["actors"]
        r.check("W1 chip names the MCP client that changed the space", (actors.get(s1) or {}).get("label") == "Claude Code", actors)
        r.check("W1 chip shows the Claude mark and keeps the raw clientInfo in the tooltip",
                (actors.get(s1) or {}).get("kind") == "claude"
                and "clientInfo: claude-code" in (actors.get(s1) or {}).get("tooltip", ""), actors)
        r.check("W1 a client without identity gets the terminal mark", (actors.get(s2) or {}).get("kind") == "terminal", actors)
        r.check("W1 a client without identity shows «Cliente local»", (actors.get(s2) or {}).get("label") == "Cliente local", actors)
        r.check("W1 the chip says the name grants nothing",
                "no da permisos" in (actors.get(s1) or {}).get("tooltip", ""), actors)
        tagged(app.sock, "navigate", {"space": s2, "url": base + "/panel?b"}, B)
        time.sleep(0.6)
        actors = view()["actors"]
        r.check("W1 the chip follows the last actor", (actors.get(s2) or {}).get("label") == "Codex" and (actors.get(s2) or {}).get("kind") == "codex", actors)

        # W2 Activity provenance filter.
        v = view({"select": s2, "inspector": {"open": True, "tab": "activity"}})
        sources = wait_for(lambda: (lambda x: x if len(x["inspector"]["activitySources"]) >= 2 else None)(view()), 8)
        sources = (sources or view())["inspector"]["activitySources"]
        r.check("W2 Actividad lists the provenances of the space",
                {"codex-mcp-client", "local"} <= set(sources), sources)
        all_rows = view()["inspector"]["shownRows"]
        view({"inspector": {"activityFrom": "codex-mcp-client"}})
        filtered = wait_for(lambda: (lambda i: i if i["shownRows"] < all_rows else None)(view()["inspector"]), 5) or view()["inspector"]
        r.check("W2 filtering by a provenance keeps only its rows",
                0 < filtered["shownRows"] < all_rows and filtered["activityFrom"] == "codex-mcp-client",
                (all_rows, filtered["shownRows"]))
        capture("042b-chips-activity-dark-es.png")
        view({"inspector": {"activityFrom": None}})

        # W3 «Agentes»: pause, resume, revoke.
        view({"prefs": {"open": True, "section": "agents"}})
        report = sup()["result"]
        rows = {c["id"]: c for c in report["connections"]}
        r.check("W3 «Agentes» lists both MCP sessions and the CLI",
                {"mcp-a1", "mcp-b1", "cli"} <= set(rows), list(rows))
        r.check("W3 rows name the product with its mark and the raw clientInfo with its version",
                rows.get("mcp-a1", {}).get("label") == "Claude Code" and rows.get("mcp-a1", {}).get("kind") == "claude"
                and rows.get("mcp-b1", {}).get("identity") == "clientInfo: codex-mcp-client 0.174"
                and rows.get("cli", {}).get("kind") == "terminal", rows)
        r.check("W3 active rows offer Pausar and Revocar", rows.get("mcp-b1", {}).get("actions") == ["pause", "revoke"], rows.get("mcp-b1"))
        capture("042b-agents-dark-es.png")
        paused = sup({"connection": {"id": "mcp-b1", "action": "pause"}})
        r.check("W3 pause from the section", paused.get("ok"), paused)
        refused = tagged(app.sock, "navigate", {"space": s2, "url": base + "/otra"}, B)
        r.check("W3 paused client gets CONNECTION_PAUSED", (refused.get("error") or {}).get("code") == "CONNECTION_PAUSED", refused)
        status = cli("status", {"space": s2})["result"]
        r.check("W3 with no side effect", "/otra" not in status.get("url", ""), status.get("url"))
        actors = view()["actors"]
        r.check("W3 the chip shows the paused client",
                (actors.get(s2) or {}).get("stopped") is True and "en pausa" in actors[s2]["label"], actors.get(s2))
        capture("042b-agents-paused-dark-es.png")
        sup({"connection": {"id": "mcp-b1", "action": "resume"}})
        ok = tagged(app.sock, "navigate", {"space": s2, "url": base + "/panel?resumed"}, B)
        r.check("W3 resume lets it act again", ok.get("ok"), ok)
        sup({"connection": {"id": "mcp-b1", "confirm": "revoke"}})
        report = sup()["result"]
        r.check("W3 revoke asks first (inline confirmation)", report["confirmRevoke"] == "mcp-b1", report["confirmRevoke"])
        capture("042b-agents-revoke-confirm-dark-es.png")
        sup({"connection": {"id": "mcp-b1", "action": "revoke"}})
        refused = tagged(app.sock, "status", {"space": s2}, B)
        r.check("W3 revoked: even reads are refused", (refused.get("error") or {}).get("code") == "CONNECTION_REVOKED", refused)
        rows = {c["id"]: c for c in sup()["result"]["connections"]}
        r.check("W3 a revoked row has no buttons", rows["mcp-b1"]["actions"] == [], rows["mcp-b1"])

        # W3b a plan in flight when the person pauses its client.
        C = {"id": "mcp-c1", "kind": "mcp", "name": "claude-code", "version": "2.1"}
        outcome = {}

        def run_plan():
            outcome["plan"] = tagged(app.sock, "plan", {"space": s1, "stopOnError": True, "steps": [
                {"op": "navigate", "url": base + "/tienda?plan"},
                {"op": "wait", "condition": {"kind": "selector", "selector": "#never"}, "timeoutMs": 3000},
                {"op": "navigate", "url": base + "/tienda?after"}]}, C)

        runner = threading.Thread(target=run_plan)
        runner.start()
        time.sleep(0.8)  # the plan is now in its 3 s wait step
        sup({"connection": {"id": "mcp-c1", "action": "pause"}})
        during = {c["id"]: c for c in sup()["result"]["connections"]}.get("mcp-c1", {})
        r.check("W3b a paused row says its plan still runs and is not interrupted",
                "pausar no la interrumpe" in (during.get("notice") or ""), during)
        runner.join(timeout=30)
        plan = (outcome.get("plan") or {}).get("result", {})
        r.check("W3b the plan admitted before the pause ended on its own (stopped at the wait)",
                plan.get("stoppedAt") == 1, outcome.get("plan"))
        row = {c["id"]: c for c in sup()["result"]["connections"]}.get("mcp-c1", {})
        r.check("W3b the row says the plan was applied in part",
                (row.get("notice") or "").startswith("plan en curso al pausar · aplicado en parte · pasos: 1 de 3"),
                row)
        capture("042b-agents-after-pause-dark-es.png")
        if shots and wid:
            view({"prefs": {"reveal": "agents"}})
            capture("042-agents-rows-dark-es.png")

        # Same section in light / English.
        settings("light", "en")
        time.sleep(0.5)
        capture("042b-agents-light-en.png")
        if shots and wid:
            view({"prefs": {"reveal": "agents"}})
            capture("042-agents-rows-light-en.png")
        sup({"connection": {"id": "mcp-c1", "action": "resume"}})
        row = {c["id"]: c for c in sup()["result"]["connections"]}.get("mcp-c1", {})
        r.check("W3b resuming clears the notice", row.get("notice") is None, row)
        view({"prefs": {"open": False}})
        actors = view()["actors"]
        r.check("W1 English: product name for the MCP client", (actors.get(s1) or {}).get("label") == "Claude Code", actors)
        capture("042b-chips-activity-light-en.png")

        # W4 QA profiles.
        settings("dark", "es")
        sup({"profiles": {"action": "create", "name": "qa-shop"}})
        made = wait_for(lambda: (lambda x: x if any(p["name"] == "qa-shop" for p in x["profiles"]) else None)(sup()["result"]), 10)
        r.check("W4 create a profile from the section", made, sup()["result"])
        view({"prefs": {"open": True, "section": "profiles"}})
        time.sleep(0.6)
        capture("042b-profiles-dark-es.png")
        sup({"open": "qa-shop"})
        opened = wait_for(lambda: sup()["result"]["opened"], 15)
        r.check("W4 «Abrir espacio» opens a space on the profile", opened, sup()["result"])
        view({"prefs": {"open": False}})
        profiles = wait_for(lambda: (lambda v: v if v["profiles"].get(opened) else None)(view()), 8)
        r.check("W4 the panel shows the profile chip", (profiles or view())["profiles"].get(opened) == "qa-shop",
                (profiles or view())["profiles"])
        sup({"open": "qa-shop"})
        busy = wait_for(lambda: sup()["result"]["profilesError"], 10)
        r.check("W4 a second space on the same profile is refused (busy)", busy and "qa-shop" in busy, busy)
        cli("navigate", {"space": opened, "url": base + "/login"})
        time.sleep(1.0)
        sup({"control": {"space": opened, "on": True}})
        sup({"input": {"space": opened, "click": [120, 106]}})
        sup({"input": {"space": opened, "text": "hola"}})
        sup({"input": {"space": opened, "key": "Enter"}})
        time.sleep(1.0)
        entries = cli("activity", {"space": opened, "from": ["user"]})["result"]["entries"]
        methods = [e["method"] for e in entries]
        r.check("W4 manual control input is recorded as «user»",
                {"click", "type", "press"} <= set(methods) and all(e["via"] == "ui" for e in entries), methods)
        r.check("W4 the typed text reached the page",
                cli("expect", {"space": opened, "assert": {"kind": "value", "locator": {"selector": "#q"}, "value": "hola"}}).get("ok"), "expect value")
        actors = view()["actors"]
        r.check("W4 the chip says the person acted", (actors.get(opened) or {}).get("label") == "Tú (ventana)", actors.get(opened))
        capture("042b-manual-control-dark-es.png")
        sup({"close": opened})
        freed = wait_for(lambda: (lambda x: x if any(p["name"] == "qa-shop" and not p["space"] for p in x["profiles"]) else None)(
            (sup({"profiles": {"action": "list"}}), time.sleep(0.4), sup()["result"])[2]), 15)
        r.check("W4 closing the space frees the profile", freed, sup()["result"])
        r.check("W4 the manual control ends with the space", sup()["result"]["control"] is None, sup()["result"])
        sup({"profiles": {"confirmDelete": "qa-shop"}})
        view({"prefs": {"open": True, "section": "profiles"}})
        settings("light", "en")
        time.sleep(0.6)
        capture("042b-profiles-delete-confirm-light-en.png")
        sup({"profiles": {"action": "delete", "name": "qa-shop"}})
        gone = wait_for(lambda: (lambda x: x if not x["profiles"] else None)(sup()["result"]), 10)
        r.check("W4 delete from the section", gone is not None, sup()["result"])

        # W5 (spec 058, C6) what the person stopped outlives a restart of the window.
        nav = lambda who: tagged(app.sock, "status", {"space": "none"}, who).get("error", {}).get("code")
        D = {"id": "mcp-d1", "kind": "mcp", "name": "cursor", "version": "1"}
        nav(D)
        sup({"connection": {"id": "mcp-d1", "action": "revoke"}})
        app.stop()
        app = App(binary, work, env, window=True, monitor=options.monitor)
        r.check("W5 the window opens again", app.wait_ready())
        wid = own_window(app.process.pid) if shots else None
        settings("dark", "es")
        row = {c["id"]: c for c in sup()["result"]["connections"]}.get("mcp-d1", {})
        r.check("W5 the revoked agent is listed before it comes back, with Reanudar",
                row.get("state") == "revoked" and row.get("actions") == ["resume"]
                and "antes de reiniciar" in (row.get("notice") or ""), row)
        D2 = dict(D, id="mcp-d2")
        r.check("W5 its new session is refused", nav(D2) == "CONNECTION_REVOKED", nav(D2))
        view({"prefs": {"open": True, "section": "agents"}})
        view({"prefs": {"reveal": "agents"}})
        capture("058-agents-earlier-run-dark-es.png")
        settings("light", "en")
        capture("058-agents-earlier-run-light-en.png")
        sup({"connection": {"id": "mcp-d2", "action": "resume"}})
        r.check("W5 Reanudar gives access back", nav(D2) not in ("CONNECTION_REVOKED", "CONNECTION_PAUSED"), nav(D2))
    finally:
        app.stop()
        server.shutdown()
        if r.failed == 0:
            shutil.rmtree(work, ignore_errors=True)
        else:
            print(f"work dir kept: {work}")
    print(f"\n{r.passed} passed, {r.failed} failed")
    return 1 if r.failed else 0


if __name__ == "__main__":
    raise SystemExit(main())
