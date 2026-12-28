#!/usr/bin/env python3
"""Spec 057 (phase 1) E2E: Nautaz without any browser engine.

Needs the default build (no CEF): the real `nautaz serve` over a private socket, with no
DISPLAY/WAYLAND_DISPLAY and HOME, XDG_* and TMPDIR inside the session folder. Covers N01
(start, `shutdown`, SIGTERM/SIGINT, socket removed, no network, configuration untouched),
N04 (`ENGINE_NOT_INSTALLED`, host commands, `capabilities`), N05 (`--require-engine`,
`gherkin` and `gherkin --project` exit 3) and N06 (`doctor`, MCP connection).

    cargo build --locked
    env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s3_no_engine057.py $PWD/target/debug/nautaz
"""
import json
import os
import pathlib
import signal
import stat
import subprocess
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from gate_common import Daemon, run_gate, terminate, wait_until  # noqa: E402

CODE = "ENGINE_NOT_INSTALLED"
FEATURE = """Feature: No engine
  Scenario: Unknown step
    Given nothing like this exists

  Scenario: First
    Given a clean space of 800 by 600

  Scenario: Second
    Given a clean space of 800 by 600
"""


class NoEngineDaemon(Daemon):
    """`nautaz serve` with an environment that has no display at all."""

    def __init__(self, session, env, name, *extra):  # noqa: super().__init__ sets a display
        self.session, self.name, self.counter = session, name, 0
        self.socket_path = session.root / "sockets" / f"{name}.sock"
        self.stdout_path = session.root / f"serve-{name}.stdout"
        self.stderr_path = session.root / f"serve-{name}.stderr"
        with open(self.stdout_path, "wb") as out, open(self.stderr_path, "wb") as err:
            self.process = subprocess.Popen(
                [str(session.binary), "serve", "--socket", str(self.socket_path), *extra],
                stdin=subprocess.DEVNULL, stdout=out, stderr=err, env=env)
        session.processes.append(self.process)


def tree(folder):
    return sorted(str(p.relative_to(folder)) for p in folder.rglob("*")) if folder.exists() else []


def inet_sockets(pid):
    """Inodes of the TCP/UDP sockets the process holds (Linux)."""
    held = set()
    for fd in pathlib.Path(f"/proc/{pid}/fd").iterdir():
        try:
            target = os.readlink(fd)
        except OSError:
            continue
        if target.startswith("socket:["):
            held.add(target[8:-1])
    inet = set()
    for table in ("tcp", "tcp6", "udp", "udp6"):
        for line in pathlib.Path(f"/proc/{pid}/net/{table}").read_text().splitlines()[1:]:
            inet.add(line.split()[9])
    return held & inet


def body(session, results):
    check = results.check
    env = {k: v for k, v in session.env(display=False).items()
           if not k.startswith("NAUTAZ_") and k not in ("WAYLAND_DISPLAY", "DBUS_SESSION_BUS_ADDRESS", "XDG_DATA_HOME")}
    env["NAUTAZ_NO_UPDATE_CHECK"] = "1"
    env["NAUTAZ_ARTIFACTS"] = str(session.root / "artifacts")
    env["XDG_RUNTIME_DIR"] = str(session.root / "run")
    (session.root / "run").mkdir(mode=0o700)
    config = session.root / "home" / ".config"
    binary = str(session.binary)

    def nautaz(*args, timeout=60):
        done = subprocess.run([binary, *args], capture_output=True, text=True, timeout=timeout, env=env)
        return done.returncode, done.stdout, done.stderr

    # --- N01: start ---------------------------------------------------------------------
    daemon = NoEngineDaemon(session, env, "a")
    if not check("N01 serve starts without engine or display", daemon.ready(10), daemon.stderr_path.read_text()):
        return
    sock = str(daemon.socket_path)
    check("N01 socket is private (0600)", stat.S_IMODE(daemon.socket_path.stat().st_mode) == 0o600)
    maps = pathlib.Path(f"/proc/{daemon.process.pid}/maps").read_text()
    check("N01 the process loads no CEF library", "libcef" not in maps)

    # --- N04: capabilities and commands -------------------------------------------------
    caps = daemon.call("capabilities")
    check("N04 capabilities: engine none, no browser, engines []",
          caps["engine"] == "none" and caps["browserAvailable"] is False and caps["engines"] == [], caps)
    check("N04 capabilities: commands available without an engine",
          sorted(caps["commands"]) == ["artifacts", "cancel", "capabilities", "connections", "crux", "group",
                                       "layout", "profiles", "shutdown", "space.list"], caps["commands"])
    check("N04 capabilities: host facts present",
          caps["window"] == {"present": False, "control": "socket"} and "quotas" in caps["artifacts"], caps)
    check("N04 space.list is empty", daemon.call("space.list") == [])
    config_before = tree(config)
    for method, params in [
        ("space.create", {}), ("space.create", {"name": "shop", "reuse": True}),
        ("space.create", {"profile": "qa"}), ("navigate", {"space": "s", "url": "https://example.com"}),
        ("status", {"space": "s"}), ("status", {"space": "@shop"}), ("screenshot", {"space": "s"}),
        ("wait", {"space": "s", "condition": {"kind": "handoff"}}), ("cookies", {"action": "sources"}),
        ("group", {"action": "create", "presets": ["mobile", "desktop"]}),
    ]:
        error = daemon.call(method, params, ok=False)
        check(f"N04 {method} {json.dumps(params)[:44]} -> {CODE}",
              error["code"] == CODE and "nautaz engines install --from <file>" in error["message"], error)
    check("N04 refused commands leave no space and no file",
          daemon.call("space.list") == [] and tree(config) == config_before
          and not [p for p in (session.root / "artifacts").rglob("*") if p.is_file()], tree(config))
    code, reply = daemon.cli("space.create", {})
    check("N04 cli: exit 1 with the code", code == 1 and reply["error"]["code"] == CODE, reply)

    # --- host commands ------------------------------------------------------------------
    check("host: artifacts dirs", "recordings" in json.dumps(daemon.call("artifacts", {"action": "dirs"})))
    check("host: report brands", daemon.try_call("artifacts", {"action": "reportBrands"})[0])
    created = daemon.call("profiles", {"action": "create", "name": "qa"})
    check("host: QA profile created and listed",
          created["created"]["name"] == "qa" and daemon.call("profiles", {"action": "list"})["profiles"][0]["name"] == "qa", created)
    check("host: space.create on that profile is refused and leaves it free",
          daemon.call("space.create", {"profile": "qa"}, ok=False)["code"] == CODE
          and daemon.call("profiles", {"action": "list"})["profiles"][0]["busy"] is False)
    check("host: group presets", "presets" in daemon.call("group", {"action": "presets"}))
    check("host: layout is a no-op", daemon.call("layout", {"action": "status"})["desktop"] is False)
    check("host: cancel answers", daemon.try_call("cancel", {})[0])
    check("host: crux keeps its own error", daemon.call("crux", {"origin": "https://example.com"}, ok=False)["code"] == "CRUX_NO_API_KEY")
    check("N01 no TCP/UDP socket open", not inet_sockets(daemon.process.pid))

    # --- N06: agents --------------------------------------------------------------------
    mcp = subprocess.Popen([binary, "mcp", "--socket", sock], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                           stderr=subprocess.DEVNULL, text=True, env=env)
    session.processes.append(mcp)

    def rpc(ident, method, params):
        mcp.stdin.write(json.dumps({"jsonrpc": "2.0", "id": ident, "method": method, "params": params}) + "\n")
        mcp.stdin.flush()
        return json.loads(mcp.stdout.readline())

    rpc(1, "initialize", {"protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": {"name": "claude-code", "version": "1"}})
    tool = rpc(2, "tools/call", {"name": "workspace", "arguments": {"action": "create"}})
    check("N06 MCP workspace create is a tool error with the code",
          tool["result"].get("isError") is True and CODE in json.dumps(tool), tool)
    connections = daemon.call("connections", {"action": "list"})["connections"]
    check("N06 the agent appears in connections", any("claude" in json.dumps(c) for c in connections), connections)
    mcp.stdin.close()
    terminate(mcp)

    code, out, err = nautaz("doctor", "--json", "--socket", sock)
    report = json.loads(out)
    stages = report["stages"]
    check("N06 doctor: executable, endpoint and mcp pass",
          all(stages[s]["status"] == "pass" for s in ("executable", "endpoint", "mcp")), stages)
    check("N06 doctor: endpoint says there is no browser", stages["endpoint"]["browserAvailable"] is False, stages)
    check("N06 doctor: isolated space skipped with code and reason",
          stages["isolated"]["status"] == "skip" and stages["isolated"]["code"] == CODE
          and "no browser engine" in stages["isolated"]["reason"], stages["isolated"])
    check("N06 doctor: ok and exit 0 (nothing failed)", report["ok"] is True and code == 0, (code, err))
    code, out, _ = nautaz("doctor", "--socket", sock)
    check("N06 doctor text shows the skipped stage", code == 0 and "[skip] isolated" in out and "no browser engine" in out, out)

    # --- N05: gherkin -------------------------------------------------------------------
    work = session.root / "work"
    (work / "features").mkdir(parents=True)
    feature = work / "features" / "f.feature"
    feature.write_text(FEATURE)
    files = {k: work / v for k, v in {"--json-report": "r.json", "--junit": "r.xml", "--ctrf": "c.json"}.items()}
    code, out, err = nautaz("gherkin", str(feature), "--socket", sock, "--retries", "2",
                            *[x for k, v in files.items() for x in (k, str(v))])
    check("N05 gherkin: exit 3 with the code on stderr", code == 3 and CODE in err, (code, out, err))
    data = json.loads(files["--json-report"].read_text())
    check("N05 gherkin: no scenario ran, reports written",
          data["status"] == "failed" and data["scenarios"][0]["failure"] == "infrastructure" and data["summary"]["steps"] == 0
          and [s.get("notRun") for s in data["scenarios"][1:]] == [CODE, CODE]
          and '<error message="ENGINE_NOT_INSTALLED' in files["--junit"].read_text() and files["--ctrf"].exists(), data)
    project = work / "p.json"
    project.write_text(json.dumps({
        "schema": "nautaz.project/v1", "name": "p", "suites": [{"id": "s", "features": ["features/f.feature"]}],
        "viewports": ["mobile", "desktop"], "artifactsDir": "out"}))
    code, out, err = nautaz("gherkin", "--project", str(project), "--socket", sock)
    summary = json.loads(out) if out.strip() else {}
    check("N05 gherkin --project: exit 3, the code once on stderr", code == 3 and err.count(CODE) == 1, (code, err))
    check("N05 gherkin --project: every cell names the code",
          summary.get("exit") == 3 and [c["features"][0]["error"]["code"] for c in summary["cells"]] == [CODE, CODE], summary)
    code, _, _ = nautaz("gherkin", str(feature), "--dry-run")
    check("gherkin --dry-run still needs no daemon or engine", code == 1)

    # --- N05: --require-engine ----------------------------------------------------------
    strict = session.root / "sockets" / "strict.sock"
    for args in (["--require-engine"], ["--require-engine", "chromium"], ["--require-engine=firefox"]):
        code, out, err = nautaz("serve", *args, "--socket", str(strict))
        check(f"N05 serve {' '.join(args)}: exit 1 with the code, no socket",
              code == 1 and CODE in err and out == "" and not strict.exists(), (code, out, err))
    code, _, err = nautaz("serve", "--require-engine", "gecko", "--socket", str(strict))
    check("N05 an unknown engine name is a usage error (exit 2)", code == 2 and "INVALID_ARGUMENT" in err and not strict.exists(), (code, err))
    code, _, err = nautaz("serve", "--socket", sock)
    check("a second daemon on the same socket is refused", code == 1 and "SOCKET_BUSY" in err, (code, err))
    check("the first daemon still answers", daemon.call("space.list") == [])

    # --- N01: orderly close -------------------------------------------------------------
    check("shutdown answers", daemon.call("shutdown") == {"shuttingDown": True})
    exited = wait_until(lambda: daemon.process.poll() is not None, 10)
    check("shutdown: exit 0 and socket removed", exited and daemon.process.returncode == 0 and not daemon.socket_path.exists(), daemon.process.returncode)
    check("daemon stdout is empty (JSON only)", daemon.stdout_path.read_text() == "", daemon.stdout_path.read_text())
    for sig in (signal.SIGTERM, signal.SIGINT):
        other = NoEngineDaemon(session, env, sig.name.lower(), "--profile", str(session.root / "ignored"))
        check(f"{sig.name}: started", other.ready(10), other.stderr_path.read_text())
        other.process.send_signal(sig)
        wait_until(lambda: other.process.poll() is not None, 10)
        check(f"{sig.name}: exit 0 and socket removed", other.process.returncode == 0 and not other.socket_path.exists(), other.process.returncode)
    log = other.stderr_path.read_text()
    check("--profile is ignored with a warning and not created", "--profile" in log and not (session.root / "ignored").exists(), log)


if __name__ == "__main__":
    run_gate("s3_no_engine057", body)
