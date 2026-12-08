#!/usr/bin/env python3
"""Spec 042-A window E2E: the «Conectar mi agente» / «Connect my agent» assistant.

Opens the window briefly on the existing display (never Xephyr) with its own `--socket`,
an isolated HOME/XDG and fake `claude`/`codex` CLIs on PATH that log their argv (the same
fakes as `e2e_s3_connect042.py`), and drives the assistant through the `ui.connect` hook
(same paths as its controls). Never touches the real ~/.claude.json, ~/.codex or ~/.cursor:
  - A1 entry points: empty state and Settings › Agentes (back to Settings on close).
  - A2 Elegir agente: detection per client (CLI found with version, not detected, manual).
  - A3 Claude Code project scope in a folder with spaces (folder from the chooser answer):
       preview → apply → preview again «unchanged» (bytes kept) → revert.
  - A4 Claude Code user scope through the fake CLI (exact argv), Codex user, Cursor project
       keeping another server byte for byte (its secret never shown), CONFLICT with a
       foreign entry, CONFIG_INVALID untouched, CONFIG_CHANGED, generic manual copy.
  - A5 Verificar: doctor stages against the window's own socket (test space closed),
       «agente conectado» only after a simulated host `initialize` through `nautaz mcp`.
  - A6 «Agentes» summary per host.
Screenshots (`--shots DIR`) in light ES and dark EN; look at them.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  DISPLAY=:1 python3 examples/e2e_s3_connect_wizard.py $PWD/target/debug/nautaz --shots DIR
"""
import argparse
import json
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from e2e_s3_canopy import App, Results, own_window, wait_for  # noqa: E402
from e2e_s3_connect042 import FAKE_CLAUDE, FAKE_CODEX  # noqa: E402

SECRET = "sk-wizard-secret-token-042"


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
    work = pathlib.Path(tempfile.mkdtemp(prefix="nautaz-e2e-connect-wizard-"))
    home = work / "home"
    home.mkdir()
    fakebin = work / "fake bin"
    fakebin.mkdir()
    for name, script in (("claude", FAKE_CLAUDE), ("codex", FAKE_CODEX)):
        (fakebin / name).write_text(script)
        (fakebin / name).chmod(0o755)
    log = work / "fake.log"
    env = dict(os.environ, LD_LIBRARY_PATH=str(pathlib.Path(binary).parent), HOME=str(home),
               XDG_CONFIG_HOME=str(home / ".config"), XDG_DATA_HOME=str(home / ".local/share"),
               NAUTAZ_ARTIFACTS=str(work / "artifacts"), PATH=f"{fakebin}:/usr/bin:/bin", FAKE_LOG=str(log))
    for key in ("NAUTAZ_PROFILE", "NAUTAZ_CONFIG_DIR", "CLAUDE_CONFIG_DIR", "APPIMAGE", "NAUTAZ_LAUNCHER_LIB",
                "NAUTAZ_CLIENT_ID", "NAUTAZ_CLIENT_NAME", "NAUTAZ_QA_PROFILES_DIR"):
        env.pop(key, None)
    config = home / ".config" / "nautaz"
    r = Results()
    app = App(binary, work, env, window=True, monitor=options.monitor)
    wid = None

    def capture(name):
        if shots and wid:
            time.sleep(1.2)
            subprocess.run(["import", "-window", wid, str(shots / name)], check=False)
            print("shot:", shots / name, flush=True)

    def wiz(params=None):
        reply = app.stdin("ui.connect", params or {})
        return reply

    def state():
        return wiz()["result"]

    def settle(predicate, timeout=30):
        return wait_for(lambda: (lambda s: s if predicate(s) else None)(state()), timeout) or state()

    def idle(s):
        return s["busy"] is None

    def previewed(s):
        return idle(s) and s["preview"] is not None and not s["listing"]

    def settings(theme, locale):
        app.stdin("ui.settings", {"theme": theme, "locale": locale})

    def fake_calls(cli):
        if not log.exists():
            return []
        return [i["argv"] for i in map(json.loads, log.read_text().splitlines()) if i["cli"] == cli]

    def choose(host, scope=None, project=None):
        wiz({"open": True})
        wiz({"choose": host})
        wiz({"next": True})
        if scope:
            wiz({"scope": scope})
        if project is not None:
            wiz({"browse": {"result": str(project)}})
        return settle(previewed)

    try:
        if not r.check("W0 window ready on its own socket", app.wait_ready()):
            return 1
        wid = own_window(app.process.pid) if shots else None
        settings("light", "es")
        time.sleep(0.6)
        capture("01-empty-light-es.png")

        # --- A1/A2 entry and detection ----------------------------------------------------
        s = wiz({"open": True})["result"]
        r.check("A1 the empty state's button opens the assistant on «Elegir agente»", s["open"] and s["step"] == "choose", s)
        s = settle(lambda s: s["clients"] is not None and not s["listing"])
        clients = {c["client"]: c for c in s["clients"] or []}
        r.check("A2 four clients", set(clients) == {"claude-code", "codex", "cursor", "generic"}, clients)
        r.check("A2 fake claude found on PATH with its version",
                clients["claude-code"]["detected"] == "cli" and "9.9.9" in clients["claude-code"]["label"], clients["claude-code"])
        r.check("A2 fake codex found", clients["codex"]["detected"] == "cli", clients["codex"])
        r.check("A2 cursor not detected (inconclusive)", clients["cursor"]["detected"] == "none"
                and clients["cursor"]["label"] == "No detectado", clients["cursor"])
        r.check("A2 generic is manual", clients["generic"]["detected"] == "manual", clients["generic"])
        r.check("A2 Next needs a choice", s["actions"]["next"] is False, s["actions"])
        wiz({"choose": "claude-code"})
        capture("02-choose-light-es.png")

        # --- A3 Claude Code project scope, folder with spaces ---------------------------
        project = work / "Mi Proyecto con espacios ñ"
        project.mkdir()
        wiz({"next": True})
        wiz({"scope": "project"})
        s = state()
        r.check("A3 project scope waits for a folder", s["needsProject"] and s["preview"] is None
                and s["actions"]["apply"] != "enabled", s)
        wiz({"browse": {"result": str(project)}})
        s = settle(previewed)
        mcp_json = project / ".mcp.json"
        p = s["preview"] or {}
        r.check("A3 preview: create in <folder with spaces>/.mcp.json",
                s["project"] == str(project) and p.get("plan") == "create" and p.get("method") == "file"
                and p.get("target") == str(mcp_json), s)
        r.check("A3 preview diff adds only the nautaz entry",
                p.get("diff", [""])[0] == '+"nautaz": {' and all(line.startswith("+") for line in p.get("diff", []))
                and any(binary in line for line in p.get("diff", [])), p.get("diff"))
        r.check("A3 preview writes nothing", not mcp_json.exists())
        capture("03-configure-project-light-es.png")
        wiz({"apply": True})
        s = settle(lambda s: idle(s) and s["notice"] is not None and not s["preview"] is None and s["preview"]["plan"] != "create")
        written = json.loads(mcp_json.read_text()) if mcp_json.exists() else {}
        r.check("A3 apply: created, file has the entry (type stdio)",
                (s["notice"] or {}).get("kind") == "done" and written.get("mcpServers", {}).get("nautaz", {}).get("type") == "stdio", (s["notice"], written))
        r.check("A3 after apply the preview is «unchanged» and Apply is disabled",
                s["preview"]["plan"] == "unchanged" and isinstance(s["actions"]["apply"], dict) and s["actions"]["revert"] == "enabled",
                (s["preview"]["plan"], s["actions"]))
        before = mcp_json.read_bytes()
        wiz({"preview": True})
        s = settle(previewed)
        r.check("A3 second run is idempotent (unchanged, bytes kept)",
                s["preview"]["plan"] == "unchanged" and mcp_json.read_bytes() == before, s["preview"])
        refused = wiz({"apply": True})
        r.check("A3 a second Apply is refused while unchanged", refused.get("ok") is False, refused)
        capture("04-configured-light-es.png")
        wiz({"revert": True})
        s = settle(lambda s: idle(s) and (s["notice"] or {}).get("kind") == "done" and s["preview"] is not None and s["preview"]["plan"] == "create")
        r.check("A3 revert removes only Nautaz's entry", json.loads(mcp_json.read_text()) == {"mcpServers": {}}, mcp_json.read_text())

        # --- A4 foreign entry: conflict -------------------------------------------------
        foreign_dir = work / "foreign project"
        foreign_dir.mkdir()
        foreign = '{"mcpServers": {"nautaz": {"command": "npx", "args": ["other-nautaz"], "env": {"TOKEN": "' + SECRET + '"}}}}\n'
        (foreign_dir / ".mcp.json").write_text(foreign)
        wiz({"back": True})
        wiz({"choose": "claude-code"})
        wiz({"next": True})
        wiz({"scope": "project"})
        wiz({"project": str(foreign_dir)})
        s = settle(previewed)
        r.check("A4 foreign entry: plan conflict, Apply disabled", s["preview"]["plan"] == "conflict"
                and isinstance(s["actions"]["apply"], dict), (s["preview"]["plan"], s["actions"]))
        r.check("A4 foreign entry contents never reported", SECRET not in json.dumps(s) and "other-nautaz" not in json.dumps(s))
        refused = wiz({"apply": True})
        r.check("A4 conflict: apply refused, file kept", refused.get("ok") is False
                and (foreign_dir / ".mcp.json").read_text() == foreign, refused)
        capture("05-conflict-light-es.png")

        # --- A4 Claude Code user scope through the fake CLI -----------------------------
        wiz({"scope": "user"})
        s = settle(previewed)
        r.check("A4 claude user: CLI method, plan create", s["preview"]["method"] == "cli" and s["preview"]["plan"] == "create"
                and s["preview"]["target"] == str(home / ".claude.json"), s["preview"])
        wiz({"apply": True})
        s = settle(lambda s: idle(s) and s["notice"] is not None and s["preview"] is not None and s["preview"]["plan"] == "unchanged")
        adds = [argv for argv in fake_calls("claude") if argv[:3] == ["mcp", "add-json", "nautaz"]]
        r.check("A4 claude user: exact argv `mcp add-json nautaz <json> -s user`",
                len(adds) == 1 and adds[0][4:] == ["-s", "user"] and json.loads(adds[0][3])["command"] == binary, adds)
        claude_json = json.loads((home / ".claude.json").read_text())
        r.check("A4 claude user configured", "nautaz" in claude_json.get("mcpServers", {}) and s["preview"]["owned"], s["preview"])
        claude_applied = s["appliedAt"]

        # --- A4 Codex user ---------------------------------------------------------------
        s = choose("codex")
        r.check("A4 codex: user only, preview create", s["scopes"] == ["user"] and s["preview"]["plan"] == "create", s["preview"])
        wiz({"apply": True})
        s = settle(lambda s: idle(s) and s["notice"] is not None and s["preview"] is not None and s["preview"]["plan"] == "unchanged")
        codex_adds = [argv for argv in fake_calls("codex") if argv[:3] == ["mcp", "add", "nautaz"]]
        r.check("A4 codex: `codex mcp add nautaz … -- <nautaz> mcp --socket <window>`",
                len(codex_adds) == 1 and codex_adds[0][-4:] == [binary, "mcp", "--socket", str(app.sock)], codex_adds)

        # --- A4 Cursor project: other server kept, never shown ---------------------------
        cursor_project = work / "cursor app"
        (cursor_project / ".cursor").mkdir(parents=True)
        cursor_file = cursor_project / ".cursor" / "mcp.json"
        original = ('{\n    "theme": "dark",\n    "mcpServers": {\n        "github": {"command": "gh-mcp", "args": ["--token", "'
                    + SECRET + '"]}\n    }\n}\n')
        cursor_file.write_text(original)
        s = choose("cursor", "project", cursor_project)
        r.check("A4 cursor project: create, one other server counted", s["preview"]["plan"] == "create"
                and s["preview"]["otherServers"] == 1 and s["preview"]["target"] == str(cursor_file), s["preview"])
        r.check("A4 the other server's secret is never reported", SECRET not in json.dumps(s) and "gh-mcp" not in json.dumps(s))
        capture("06-cursor-other-servers-light-es.png")
        wiz({"apply": True})
        s = settle(lambda s: idle(s) and s["notice"] is not None and s["preview"] is not None and s["preview"]["plan"] == "unchanged")
        text = cursor_file.read_text()
        r.check("A4 cursor apply keeps the other server and the rest byte for byte",
                text.startswith(original[: original.index("]}") + 2]) and json.loads(text)["mcpServers"]["github"]["args"][1] == SECRET
                and "nautaz" in json.loads(text)["mcpServers"], text)
        wiz({"revert": True})
        s = settle(lambda s: idle(s) and s["preview"] is not None and s["preview"]["plan"] == "create")
        r.check("A4 cursor revert restores the original bytes", cursor_file.read_text() == original, cursor_file.read_text())
        # CONFIG_CHANGED: the file changes between the preview and Apply.
        cursor_file.write_text(original.replace("dark", "light"))
        wiz({"apply": True})
        s = settle(lambda s: idle(s) and s["lastError"] == "CONFIG_CHANGED" and s["notice"] is not None)
        r.check("A4 changed since the preview: CONFIG_CHANGED, file untouched",
                (s["notice"] or {}).get("code") == "CONFIG_CHANGED" and cursor_file.read_text() == original.replace("dark", "light"), s["notice"])
        settle(previewed)
        capture("07-config-changed-light-es.png")

        # --- A4 invalid JSON untouched -----------------------------------------------------
        broken = work / "broken project"
        (broken / ".cursor").mkdir(parents=True)
        (broken / ".cursor" / "mcp.json").write_text("{not json")
        wiz({"project": str(broken)})
        s = settle(previewed)
        r.check("A4 invalid JSON: CONFIG_INVALID, manual copy offered, file untouched",
                s["preview"]["error"] == "CONFIG_INVALID" and s["actions"]["copy"] == "enabled"
                and (broken / ".cursor" / "mcp.json").read_text() == "{not json", s["preview"])

        # --- A4 generic manual copy -------------------------------------------------------
        s = choose("generic")
        r.check("A4 generic: manual plan, Apply/Revert hidden", s["preview"]["plan"] == "manual"
                and s["actions"]["apply"] == "hidden" and s["actions"]["revert"] == "hidden", s["actions"])
        copied = wiz({"copy": True})["result"]
        r.check("A4 generic: copy gives the command and the JSON block",
                copied["copied"] and binary in (copied["clipboard"] or "") and '"mcpServers"' in (copied["clipboard"] or ""), copied.get("clipboard"))
        capture("08-generic-light-es.png")

        # --- A5 Verify on Claude Code user (dark EN) ---------------------------------------
        settings("dark", "en")
        s = choose("claude-code", "user")
        r.check("A5 claude user still configured", s["preview"]["plan"] == "unchanged", s["preview"])
        wiz({"next": True})
        s = settle(lambda s: idle(s) and s["stages"] is not None and all(x["status"] not in ("running", "waiting") for x in s["stages"]), 90)
        stages = {x["stage"]: x for x in s["stages"] or []}
        r.check("A5 doctor stages all pass against the window's socket",
                all(stages.get(n, {}).get("status") == "pass" for n in ("executable", "endpoint", "mcp", "isolated")), s["stages"])
        r.check("A5 isolated stage closed its test space", "closed" in (stages.get("isolated", {}).get("detail") or "")
                and app.call("space.list") == [], stages.get("isolated"))
        levels = s["levels"] or {}
        r.check("A5 configured + server checked, agent waiting (the doctor's own session does not count)",
                levels == {"configured": "yes", "server": "yes", "agent": "waiting"}, levels)
        time.sleep(2.5)
        r.check("A5 still waiting without a host call", state()["levels"]["agent"] == "waiting")
        capture("09-verify-waiting-dark-en.png")
        host = subprocess.Popen([binary, "mcp", "--socket", str(app.sock)], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                stderr=subprocess.DEVNULL, text=True, env=env)
        host.stdin.write(json.dumps({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": {"name": "claude-code", "version": "2.1.0"}}}) + "\n")
        host.stdin.flush()
        first = json.loads(host.stdout.readline() or "{}")
        host.stdin.close()
        host.wait(timeout=10)
        r.check("A5 simulated host initialize answered", "result" in first, first)
        s = settle(lambda s: (s["levels"] or {}).get("agent") == "yes", 15)
        r.check("A5 «agent connected» after the observed host call", s["levels"] == {"configured": "yes", "server": "yes", "agent": "yes"}
                and s["seen"] == "claude-code 2.1.0" and claude_applied is not None, (s["levels"], s["seen"]))
        capture("10-verify-connected-dark-en.png")
        r.check("A5 observation recorded under the isolated config", (config / "mcp-clients" / "claude-code.json").exists())

        # --- A6 Settings › Agents summary; open from Settings and back ---------------------
        wiz({"open": False})
        app.stdin("ui.view", {"prefs": {"open": True, "section": "agents"}})
        wiz({"summary": True})
        s = settle(lambda s: s["summary"] is not None and not s["listing"])
        summary = {row["client"]: row for row in s["summary"] or []}
        r.check("A6 summary: claude-code configured, server checked, agent connected",
                summary.get("claude-code", {}).get("levels") == {"configured": "yes", "server": "yes", "agent": "yes"}, summary)
        r.check("A6 summary: codex configured, waiting for its agent",
                summary.get("codex", {}).get("levels") == {"configured": "yes", "server": "yes", "agent": "waiting"}, summary.get("codex"))
        r.check("A6 summary: cursor not configured, generic not applicable",
                summary.get("cursor", {}).get("levels", {}).get("configured") == "no"
                and summary.get("generic", {}).get("levels", {}).get("configured") == "n/a", summary)
        capture("11-settings-agents-dark-en.png")
        s = wiz({"open": True, "from": "settings"})["result"]
        prefs = app.stdin("ui.view", {})["result"]["prefs"]
        r.check("A1 from Settings: the settings modal closes underneath", s["open"] and s["fromSettings"] and not prefs["open"], prefs)
        settings("light", "es")
        capture("12-choose-from-settings-light-es.png")
        wiz({"open": False})
        prefs = app.stdin("ui.view", {})["result"]["prefs"]
        r.check("A1 closing goes back to Settings › Agentes", prefs["open"] and prefs["section"] == "agents", prefs)
        capture("13-settings-agents-light-es.png")
        settings("dark", "en")
        app.stdin("ui.view", {"prefs": {"open": False}})
        capture("14-empty-dark-en.png")
        wiz({"open": True})
        wiz({"choose": "cursor"})
        capture("15-choose-dark-en.png")
        wiz({"next": True})
        wiz({"scope": "project"})
        wiz({"project": str(cursor_project)})
        settle(previewed)
        capture("16-configure-dark-en.png")
        wiz({"project": str(foreign_dir)})
        wiz({"choose": "claude-code"})
        wiz({"next": True})
        wiz({"scope": "project"})
        wiz({"project": str(foreign_dir)})
        settle(previewed)
        capture("17-conflict-dark-en.png")
        s = wiz({"open": False})["result"]
        r.check("A1 Esc/close writes nothing pending", not s["open"] and (foreign_dir / ".mcp.json").read_text() == foreign)
    finally:
        app.stop()
        if r.failed == 0:
            shutil.rmtree(work, ignore_errors=True)
        else:
            print(f"work dir kept: {work}")
    print(f"\n{r.passed} passed, {r.failed} failed")
    return 1 if r.failed else 0


if __name__ == "__main__":
    raise SystemExit(main())
