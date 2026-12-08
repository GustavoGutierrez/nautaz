#!/usr/bin/env python3
"""Spec 042-A E2E: `nautaz connect` and `nautaz doctor` (headless, isolated HOME).

Never touches the real user's client configs: HOME, XDG_CONFIG_HOME and PATH point to the
session directory, and `claude`/`codex` are fake CLIs that log their argv. Covers C01-C03:
list, cursor user/project preview -> apply -> idempotent apply -> revert, a foreign `nautaz`
entry kept, invalid JSON untouched, stale `--expect`, paths with spaces, the official CLI
paths (exact argv), doctor with and without the daemon, and "agent connected" after a host
`initialize` observed by `nautaz mcp`.

    env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s3_connect042.py $PWD/target/debug/nautaz
"""
import json
import os
import pathlib
import shutil
import stat
import subprocess
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from gate_common import Daemon, run_gate, terminate  # noqa: E402

FAKE_CLAUDE = r'''#!/usr/bin/env python3
import json, os, pathlib, sys
argv = sys.argv[1:]
with open(os.environ["FAKE_LOG"], "a") as log:
    log.write(json.dumps({"cli": "claude", "argv": argv}) + "\n")
if argv == ["--version"]:
    print("9.9.9 (Fake Claude Code)"); sys.exit(0)
path = pathlib.Path(os.environ["HOME"]) / ".claude.json"
data = json.loads(path.read_text()) if path.exists() else {}
servers = data.setdefault("mcpServers", {})
if argv[:3] == ["mcp", "add-json", "nautaz"] and argv[4:] == ["-s", "user"]:
    if "nautaz" in servers:
        print("MCP server nautaz already exists in user config", file=sys.stderr); sys.exit(1)
    servers["nautaz"] = json.loads(argv[3])
elif argv == ["mcp", "remove", "nautaz", "-s", "user"]:
    if servers.pop("nautaz", None) is None:
        print("No user-scoped MCP server found with name: nautaz", file=sys.stderr); sys.exit(1)
else:
    print("fake claude: unsupported " + " ".join(argv), file=sys.stderr); sys.exit(2)
path.write_text(json.dumps(data, indent=2))
'''

FAKE_CODEX = r'''#!/usr/bin/env python3
import json, os, pathlib, sys
argv = sys.argv[1:]
with open(os.environ["FAKE_LOG"], "a") as log:
    log.write(json.dumps({"cli": "codex", "argv": argv}) + "\n")
if argv == ["--version"]:
    print("codex-cli 0.0.0-fake"); sys.exit(0)
state = pathlib.Path(os.environ["HOME"]) / ".fake-codex.json"
servers = json.loads(state.read_text()) if state.exists() else {}
if argv[:3] == ["mcp", "add", "nautaz"]:
    rest = argv[3:]; env = {}
    while rest and rest[0] == "--env":
        key, _, value = rest[1].partition("="); env[key] = value; rest = rest[2:]
    assert rest[0] == "--", rest
    servers["nautaz"] = {"command": rest[1], "args": rest[2:], "env": env or None}
elif argv == ["mcp", "get", "nautaz", "--json"]:
    entry = servers.get("nautaz")
    if entry is None:
        print("Error: No MCP server named 'nautaz' found.", file=sys.stderr); sys.exit(1)
    print(json.dumps({"name": "nautaz", "enabled": True, "transport": dict(type="stdio", env_vars=[], cwd=None, **entry)}))
    sys.exit(0)
elif argv == ["mcp", "remove", "nautaz"]:
    servers.pop("nautaz", None)
else:
    print("fake codex: unsupported " + " ".join(argv), file=sys.stderr); sys.exit(2)
state.write_text(json.dumps(servers))
'''

SECRET = "sk-very-secret-token-042"


def body(session, results):
    check = results.check
    home = session.root / "home"
    fakebin = session.root / "fake bin"
    fakebin.mkdir()
    for name, script in (("claude", FAKE_CLAUDE), ("codex", FAKE_CODEX)):
        path = fakebin / name
        path.write_text(script)
        path.chmod(0o755)
    log = session.root / "fake.log"
    env = session.env(display=False)
    env.pop("WAYLAND_DISPLAY", None)
    env.pop("NAUTAZ_CONFIG_DIR", None)
    env.pop("CLAUDE_CONFIG_DIR", None)
    env.pop("APPIMAGE", None)
    env.pop("NAUTAZ_LAUNCHER_LIB", None)
    env["PATH"] = f"{fakebin}:/usr/bin:/bin"
    env["FAKE_LOG"] = str(log)
    config = home / ".config" / "nautaz"
    socket_path = session.root / "sockets" / "a.sock"
    binary = str(session.binary)

    def nautaz(*args, binary=binary, cwd=None, expect_json=True):
        completed = subprocess.run(
            [binary, *args], capture_output=True, text=True, timeout=120, env=env, cwd=cwd
        )
        if not expect_json:
            return completed.returncode, completed.stdout, completed.stderr
        lines = completed.stdout.strip().splitlines()
        assert len(lines) == 1, (args, completed.stdout, completed.stderr)
        return completed.returncode, json.loads(lines[0])

    def connect(*args, **kw):
        return nautaz("connect", *args, "--socket", str(socket_path), "--json", **kw)

    def fake_calls(cli):
        if not log.exists():
            return []
        return [item["argv"] for item in map(json.loads, log.read_text().splitlines()) if item["cli"] == cli]

    # --- connect list -------------------------------------------------------------------
    code, listed = connect("list")
    by_client = {item["client"]: item for item in listed.get("clients", [])}
    check("C01 list: exit 0 and four clients", code == 0 and set(by_client) == {"claude-code", "codex", "cursor", "generic"}, listed)
    check("C01 list: fake claude/codex detected on PATH with version",
          by_client["claude-code"]["detection"] == {"detected": True, "how": "cli-on-path", "version": "9.9.9 Fake Claude Code"}
          and by_client["codex"]["detection"]["version"] == "codex-cli 0.0.0-fake", by_client)
    check("C01 list: cursor not detected without ~/.cursor", by_client["cursor"]["detection"]["detected"] is False, by_client["cursor"])
    check("C01 list: executable is this binary", listed["executable"]["path"] == binary, listed["executable"])

    # --- cursor user: preview -> apply -> apply -> revert -------------------------------
    cursor_user = home / ".cursor" / "mcp.json"
    code, preview = connect("cursor")
    expected_entry = {"command": binary, "args": ["mcp", "--socket", str(socket_path)],
                      "env": {"LD_LIBRARY_PATH": str(session.binary.parent)}}
    check("C02 cursor user preview: create, absent fingerprint, proposed entry",
          code == 0 and preview["scope"] == "user" and preview["plan"] == "create"
          and preview["fingerprint"] == "absent" and preview["entry"] == expected_entry
          and preview["target"] == str(cursor_user), preview)
    check("C02 cursor user preview: manual JSON block", preview["manual"]["json"] == {"mcpServers": {"nautaz": expected_entry}}, preview["manual"])
    check("C02 preview writes nothing", not cursor_user.exists() and not (config / "connections.json").exists())
    code, applied = connect("cursor", "--apply", "--expect", "absent")
    written = json.loads(cursor_user.read_text()) if cursor_user.exists() else None
    check("C02 cursor user apply: created", code == 0 and applied["result"] == "create"
          and written == {"mcpServers": {"nautaz": expected_entry}}, (applied, written))
    check("C02 new user file is 0600", cursor_user.exists() and stat.S_IMODE(cursor_user.stat().st_mode) == 0o600)
    ledger = json.loads((config / "connections.json").read_text()) if (config / "connections.json").exists() else {}
    check("C02 ledger records the entry (0600)",
          ledger.get("connections", [{}])[0].get("entry") == expected_entry
          and stat.S_IMODE((config / "connections.json").stat().st_mode) == 0o600, ledger)
    before = cursor_user.read_bytes()
    code, again = connect("cursor", "--apply")
    check("C02 second apply is unchanged (idempotent)", code == 0 and again["result"] == "unchanged" and cursor_user.read_bytes() == before, again)
    code, preview = connect("cursor")
    check("C02 preview after apply: configured, owned by Nautaz",
          preview["state"] == "configured" and preview["ownedByNautaz"] is True, preview)
    code, reverted = connect("cursor", "--revert")
    check("C02 revert removes only the own entry",
          code == 0 and reverted["result"] == "remove" and json.loads(cursor_user.read_text()) == {"mcpServers": {}}, reverted)
    code, reverted = connect("cursor", "--revert")
    check("C02 second revert: nothing to revert", code == 0 and reverted["result"] == "nothing-to-revert", reverted)

    # --- cursor project with spaces, foreign servers kept byte for byte ------------------
    project = session.root / "My Project ñ"
    (project / ".cursor").mkdir(parents=True)
    original = ('{\n    "theme": "dark",\n    "mcpServers": {\n        "github": {"command": "gh-mcp", "args": ["--token", "'
                + SECRET + '"]}\n    }\n}\n')
    project_file = project / ".cursor" / "mcp.json"
    project_file.write_text(original)
    project_file.chmod(0o640)
    code, preview = connect("cursor", "--project", str(project))
    raw_preview = json.dumps(preview)
    check("C01 project with spaces: default scope project, plan create",
          code == 0 and preview["scope"] == "project" and preview["target"] == str(project_file.resolve()) and preview["plan"] == "create", preview)
    check("C02 other servers never printed (secret absent from preview)", SECRET not in raw_preview)
    code, applied = connect("cursor", "--project", str(project), "--apply", "--expect", preview["fingerprint"])
    text = project_file.read_text()
    check("C02 project apply keeps the other server byte for byte",
          code == 0 and text.startswith(original[: original.index("]}") + 2]) and text.endswith("\n    }\n}\n")
          and json.loads(text)["mcpServers"]["github"]["args"][1] == SECRET
          and json.loads(text)["mcpServers"]["nautaz"] == expected_entry, text)
    check("C02 project apply keeps the file mode (0640)", stat.S_IMODE(project_file.stat().st_mode) == 0o640)
    check("C02 apply output never contains the secret", SECRET not in json.dumps(applied))
    code, reverted = connect("cursor", "--project", str(project), "--revert")
    check("C02 project revert restores the original bytes", code == 0 and project_file.read_text() == original, project_file.read_text())

    # --- stale --expect ----------------------------------------------------------------
    code, preview = connect("cursor", "--project", str(project))
    project_file.write_text(original.replace("dark", "light"))
    code, stale = connect("cursor", "--project", str(project), "--apply", "--expect", preview["fingerprint"])
    check("C02 stale --expect: CONFIG_CHANGED, file untouched",
          code == 1 and stale["error"]["code"] == "CONFIG_CHANGED" and stale["error"]["action"]
          and project_file.read_text() == original.replace("dark", "light"), stale)

    # --- foreign nautaz entry: conflict, kept ------------------------------------------
    foreign_dir = session.root / "foreign"
    foreign_dir.mkdir()
    foreign = '{"mcpServers": {"nautaz": {"command": "npx", "args": ["other-nautaz"]}}}\n'
    (foreign_dir / ".mcp.json").write_text(foreign)
    code, preview = connect("claude-code", "--project", str(foreign_dir))
    check("C02 foreign entry: state foreign, plan conflict", code == 0 and preview["state"] == "foreign" and preview["plan"] == "conflict", preview)
    code, conflict = connect("claude-code", "--project", str(foreign_dir), "--apply")
    check("C02 foreign entry: apply -> CONFLICT, file kept",
          code == 1 and conflict["error"]["code"] == "CONFLICT" and (foreign_dir / ".mcp.json").read_text() == foreign, conflict)
    code, conflict = connect("claude-code", "--project", str(foreign_dir), "--revert")
    check("C02 foreign entry: revert -> REVERT_CONFLICT, file kept",
          code == 1 and conflict["error"]["code"] == "REVERT_CONFLICT" and (foreign_dir / ".mcp.json").read_text() == foreign, conflict)

    # --- invalid JSON ------------------------------------------------------------------
    invalid_dir = session.root / "invalid"
    invalid_dir.mkdir()
    invalid = '{\n  // comment\n  "mcpServers": {}\n}\n'
    (invalid_dir / ".mcp.json").write_text(invalid)
    code, broken = connect("claude-code", "--project", str(invalid_dir), "--apply")
    check("C02 invalid JSON: CONFIG_INVALID with action and manual alternative, untouched",
          code == 1 and broken["error"]["code"] == "CONFIG_INVALID" and broken["error"]["action"]
          and "json" in broken.get("manual", {}) and (invalid_dir / ".mcp.json").read_text() == invalid, broken)

    # --- claude-code project: type stdio -------------------------------------------------
    clean = session.root / "clean project"
    clean.mkdir()
    code, applied = connect("claude-code", "--project", str(clean), "--apply")
    mcp_json = json.loads((clean / ".mcp.json").read_text())
    check("C02 claude-code project: .mcp.json with type stdio",
          code == 0 and mcp_json == {"mcpServers": {"nautaz": {"type": "stdio", **expected_entry}}}, mcp_json)

    # --- codex user via its CLI (fake) -------------------------------------------------
    log.write_text("")
    code, preview = connect("codex")
    check("C02 codex preview: method cli, plan create", code == 0 and preview["method"] == "cli" and preview["plan"] == "create", preview)
    code, applied = connect("codex", "--apply", "--expect", preview["fingerprint"])
    add = ["mcp", "add", "nautaz", "--env", f"LD_LIBRARY_PATH={session.binary.parent}", "--", binary, "mcp", "--socket", str(socket_path)]
    calls = fake_calls("codex")
    check("C01 codex apply: exact argv (no shell)", code == 0 and applied["result"] == "create" and add in calls, (applied, calls))
    check("C01 codex: never asked for other servers", all(call[:2] != ["mcp", "list"] for call in calls), calls)
    code, again = connect("codex", "--apply")
    check("C02 codex second apply: unchanged, no add", code == 0 and again["result"] == "unchanged" and fake_calls("codex").count(add) == 1, again)
    code, project_scope = connect("codex", "--scope", "project")
    check("C02 codex project scope: SCOPE_UNSUPPORTED with TOML alternative",
          code == 1 and project_scope["error"]["code"] == "SCOPE_UNSUPPORTED" and "[mcp_servers.nautaz]" in project_scope["manual"]["toml"], project_scope)
    code, reverted = connect("codex", "--revert")
    check("C02 codex revert: `codex mcp remove nautaz`", code == 0 and reverted["result"] == "remove" and ["mcp", "remove", "nautaz"] in fake_calls("codex"), reverted)

    # --- claude-code user via its CLI (fake) -------------------------------------------
    claude_json = home / ".claude.json"
    claude_json.write_text(json.dumps({"numStartups": 3, "mcpServers": {"github": {"command": "gh", "args": ["--token", SECRET]}}}))
    log.write_text("")
    code, preview = connect("claude-code")
    check("C02 claude user preview: cli, create, secret never printed",
          code == 0 and preview["method"] == "cli" and preview["plan"] == "create" and SECRET not in json.dumps(preview), preview)
    code, applied = connect("claude-code", "--apply")
    calls = fake_calls("claude")
    adds = [call for call in calls if call[:3] == ["mcp", "add-json", "nautaz"]]
    check("C01 claude apply: `claude mcp add-json nautaz <json> -s user`",
          code == 0 and applied["result"] == "create" and len(adds) == 1 and adds[0][4:] == ["-s", "user"]
          and json.loads(adds[0][3]) == {"type": "stdio", **expected_entry}, (applied, calls))
    check("C01 claude: never `claude mcp list`", all(call[:2] != ["mcp", "list"] for call in calls), calls)
    stored = json.loads(claude_json.read_text())
    check("C02 claude: other user servers kept", stored["mcpServers"]["github"]["args"][1] == SECRET and stored["numStartups"] == 3)
    # Own stale entry (different socket) -> update = remove + add.
    other_socket = session.root / "sockets" / "b.sock"
    log.write_text("")
    code, updated = nautaz("connect", "claude-code", "--socket", str(other_socket), "--json", "--apply")
    calls = fake_calls("claude")
    check("C02 claude own stale entry: update via remove then add-json",
          code == 0 and updated["result"] == "update" and calls[-2:][0] == ["mcp", "remove", "nautaz", "-s", "user"]
          and calls[-1][:3] == ["mcp", "add-json", "nautaz"], (updated, calls))
    code, back = connect("claude-code", "--apply")
    check("C02 claude back to the main socket", code == 0 and back["result"] == "update", back)

    # --- path with spaces in the executable --------------------------------------------
    spaced = session.binary.parent / f"e2e042 bin {os.getpid()}"
    spaced.mkdir()
    try:
        os.link(session.binary, spaced / "nautaz")
        os.link(session.binary.parent / "libcef.so", spaced / "libcef.so")
        code, spaced_preview = nautaz("connect", "generic", "--socket", str(socket_path), "--json", binary=str(spaced / "nautaz"))
        entry = spaced_preview.get("entry", {})
        check("C01 executable path with spaces: entry command and library path",
              code == 0 and entry.get("command") == str(spaced / "nautaz") and entry.get("env") == {"LD_LIBRARY_PATH": str(spaced)}, spaced_preview)
        host_env = {k: v for k, v in env.items() if k != "LD_LIBRARY_PATH"}
        host_env.update(entry.get("env", {}))
        host_env["NAUTAZ_MCP_OBSERVE"] = "0"
        process = subprocess.Popen([entry["command"], *entry["args"]], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                   stderr=subprocess.DEVNULL, text=True, env=host_env)
        process.stdin.write(json.dumps({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": {"name": "spaces-host"}}}) + "\n")
        process.stdin.flush()
        reply = json.loads(process.stdout.readline() or "{}")
        process.stdin.close()
        terminate(process)
        check("C01 a host starts the entry from argv (spaces) and initializes",
              reply.get("result", {}).get("protocolVersion") == "2025-11-25", reply)
    finally:
        shutil.rmtree(spaced, ignore_errors=True)

    # --- doctor ------------------------------------------------------------------------
    code, out, err = nautaz("doctor", "--json", "--socket", str(socket_path), expect_json=False)
    report = json.loads(out)
    endpoint = report["stages"]["endpoint"]
    check("C03 doctor without daemon: exit 1, endpoint fails with an action",
          code == 1 and report["ok"] is False and endpoint["status"] == "fail" and endpoint["code"] == "ENDPOINT_UNREACHABLE"
          and "nautaz serve" in endpoint["action"], report["stages"])
    check("C03 doctor without daemon: mcp passes, isolated skipped",
          report["stages"]["mcp"]["status"] == "pass" and report["stages"]["isolated"]["status"] == "skip", report["stages"])
    code, out, _ = nautaz("doctor", "--socket", str(socket_path), expect_json=False)
    check("C03 doctor human output is a checklist", code == 1 and "[fail] endpoint" in out and "What to do:" in out, out)

    daemon = Daemon(session, "a", extra_args=["--headless"], extra_env={k: env[k] for k in ("PATH", "FAKE_LOG")})
    try:
        check("daemon ready", daemon.ready())
        code, out, _ = nautaz("doctor", "--json", "--socket", str(socket_path), "--client", "claude-code", expect_json=False)
        report = json.loads(out)
        stages = report["stages"]
        check("C03 doctor with daemon: every stage passes, exit 0",
              code == 0 and report["ok"] is True and all(stages[name]["status"] == "pass" for name in ("executable", "endpoint", "mcp", "isolated")), stages)
        check("C03 isolated check closed its space", stages["isolated"].get("closed") is True and daemon.call("space.list") == [], stages["isolated"])
        claude = report["clients"][0]
        check("C03 claude-code configured and server verified, not yet connected",
              claude["configured"] is True and claude["serverVerified"] is True and claude["agentConnected"] is False, claude)
        check("C03 the doctor's own MCP session is not recorded", not (config / "mcp-clients" / "nautaz-doctor.json").exists())

        # A host speaking to the configured entry: initialize with clientInfo claude-code.
        host_env = dict(env)
        process = subprocess.Popen([binary, "mcp", "--socket", str(socket_path)], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                   stderr=subprocess.DEVNULL, text=True, env=host_env)
        process.stdin.write(json.dumps({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": {"name": "claude-code", "version": "2.1.0"}}}) + "\n")
        process.stdin.write(json.dumps({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {
            "name": "workspace", "arguments": {"action": "list"}}}) + "\n")
        process.stdin.flush()
        first = json.loads(process.stdout.readline() or "{}")
        second = json.loads(process.stdout.readline() or "{}")
        process.stdin.close()
        terminate(process)
        check("host initialize and tools/call answered", "result" in first and "result" in second, (first, second))
        observed_path = config / "mcp-clients" / "claude-code.json"
        observed = json.loads(observed_path.read_text()) if observed_path.exists() else {}
        check("C03 observation recorded without arguments",
              observed.get("name") == "claude-code" and observed.get("version") == "2.1.0" and isinstance(observed.get("lastToolCallAt"), int)
              and set(observed) == {"name", "version", "era", "firstSeenAt", "lastSeenAt", "lastToolCallAt"}
              and stat.S_IMODE(observed_path.stat().st_mode) == 0o600, observed)
        code, out, _ = nautaz("doctor", "--json", "--socket", str(socket_path), "--client", "claude-code", "--no-isolated", expect_json=False)
        report = json.loads(out)
        claude = report["clients"][0]
        check("C03 agent connected after the observed host call",
              claude["agentConnected"] is True and claude["observedVersion"] == "2.1.0", claude)
        check("C03 --no-isolated skips the isolated stage", report["stages"]["isolated"]["status"] == "skip", report["stages"])
    finally:
        daemon.shutdown()

    # --- revert claude user and leave the session clean ---------------------------------
    code, reverted = connect("claude-code", "--revert")
    check("C02 claude user revert", code == 0 and reverted["result"] == "remove"
          and "nautaz" not in json.loads(claude_json.read_text())["mcpServers"], reverted)


if __name__ == "__main__":
    run_gate("s3_connect042", body)
