#!/usr/bin/env python3
"""Specs 055–057 window E2E: the base package's window without an engine and «Motores web».

Needs the folder `scripts/package_linux_engines.py` wrote. Opens the base's window on the
existing DISPLAY (never Xephyr), with an isolated HOME, its own socket and keys made for this
run, and drives it through the `ui.engines` hook (the same paths as its buttons):
no engine → agent assistant → refused package → install → restart → a page opens → default,
update, rollback, in use → remove → no engine again.

    python3 scripts/package_linux_engines.py --out-dir DIR
    python3 examples/e2e_s3_engines_ui.py DIR --monitor DP-0 [--shots SHOTS] [--full NAUTAZ]

`--full` is the executable of a full build: it checks that Chromium shows as included.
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
from e2e_s3_canopy import App, Results, code, mcp_call, own_window, wait_for  # noqa: E402
from e2e_s3_engines055 import Packages, unpack_base  # noqa: E402
from gate_common import Fixture  # noqa: E402

PAGE = "<!doctype html><title>Motor instalado</title><body style='font:28px sans-serif;padding:40px'><h1>Pages open</h1>"


class Window(App):
    """The window, its `ui.engines` hook and its screenshots."""

    def __init__(self, binary, work, env, monitor, shots):
        super().__init__(str(binary), work, env, window=True, monitor=monitor)
        self.shots = shots

    def engines(self, **params):
        return self.stdin("ui.engines", params)

    def state(self):
        return self.engines()["result"]

    def settle(self, timeout=120):
        """The state once no job runs, and every phase seen meanwhile."""
        phases, end = [], time.monotonic() + timeout
        while time.monotonic() < end:
            state = self.state()
            if not state["work"] and state["loaded"]:
                return state, phases
            if state["work"] and state["work"]["phase"] not in phases:
                phases.append(state["work"]["phase"])
            time.sleep(0.05)
        raise TimeoutError(state)

    def do(self, **params):
        """Presses a button and waits for its job; an error of the hook is returned as is."""
        reply = self.engines(**params)
        return self.settle()[0] if reply["ok"] else reply["error"]

    def look(self, theme, locale):
        self.stdin("ui.settings", {"theme": theme, "locale": locale})

    def settings_open(self):
        return self.stdin("ui.view", {})["result"]["prefs"]["open"]

    def shot(self, name):
        if not self.shots:
            return
        time.sleep(0.8)
        window = own_window(self.process.pid)
        subprocess.run(["import", "-window", window, str(self.shots / f"{name}.png")], check=False)


def resize(window, width, height):
    from Xlib import display
    connection = display.Display()
    connection.create_resource_object("window", int(window, 16)).configure(width=width, height=height)
    connection.sync()
    time.sleep(0.5)


def tree(folder):
    return sorted(str(path.relative_to(folder)) for path in folder.rglob("*") if path.is_file())


def children(pid):
    out = subprocess.run(["ps", "-o", "pid=,stat=,comm=", "--ppid", str(pid)], capture_output=True, text=True).stdout
    return [line.split() for line in out.splitlines()]


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("packages", type=pathlib.Path)
    parser.add_argument("--monitor")
    parser.add_argument("--shots", type=pathlib.Path)
    parser.add_argument("--full", type=pathlib.Path)
    parser.add_argument("--base-binary", type=pathlib.Path, help="another base executable of the same version")
    options = parser.parse_args()
    if not os.environ.get("DISPLAY"):
        raise SystemExit("needs DISPLAY (the window opens on the existing display)")
    if options.shots:
        options.shots.mkdir(parents=True, exist_ok=True)
    work = pathlib.Path(tempfile.mkdtemp(prefix="nautaz-e2e-engines-ui-"))
    r, windows = Results(), []
    try:
        body(options, work, r, windows)
    except Exception as error:  # noqa: BLE001 - recorded as a FAIL, never hidden
        import traceback

        traceback.print_exc()
        r.check(f"script completed without exception ({type(error).__name__})", False, str(error))
    finally:
        for window in windows:
            window.stop()
        if r.failed:
            print((work / "nautaz.err").read_text(errors="replace")[-3000:], file=sys.stderr)
        subprocess.run(["chmod", "-R", "u+w", work], check=False)
        shutil.rmtree(work, ignore_errors=True)
    print(f"\n{r.passed} passed, {r.failed} failed")
    return 1 if r.failed else 0


def body(options, work, r, windows):
    packages = options.packages.resolve()
    bundle = unpack_base(packages, work / "base")
    binary = options.base_binary.resolve() if options.base_binary else bundle / "bin/nautaz"
    home = work / "home"
    home.mkdir()
    (work / "run").mkdir(mode=0o700)
    env = {key: os.environ[key] for key in ("PATH", "DISPLAY", "XAUTHORITY", "LANG") if key in os.environ}
    env |= {"HOME": str(home), "XDG_RUNTIME_DIR": str(work / "run"), "LD_LIBRARY_PATH": "/user/libs:/more",
            "NAUTAZ_NO_UPDATE_CHECK": "1"}
    engines = home / ".local/share/nautaz/engines"

    def nautaz(*argv, **extra):
        done = subprocess.run([str(binary), *argv], capture_output=True, text=True, timeout=120,
                              stdin=subprocess.DEVNULL, env={**env, **extra})
        lines = done.stdout.strip().splitlines()
        return done.returncode, json.loads(lines[-1]) if lines else None, done.stderr

    made = Packages(packages, work, nautaz)
    first = made.make("first")
    build = made.descriptor["buildId"]
    # The same files under another build name: a second build without another download.
    second = made.make("second", buildId=build + "-b")
    key, stranger = f"{made.key}.pub.json", f"{made.make_key('stranger')}.pub.json"

    # --- no display ------------------------------------------------------------------------
    done = subprocess.run([str(binary)], capture_output=True, text=True, timeout=30, stdin=subprocess.DEVNULL,
                          env={k: v for k, v in env.items() if k != "DISPLAY"})
    r.check("N01 without a display it says so and ends", done.returncode == 1 and "DISPLAY" in done.stderr
            and not done.stdout, [done.returncode, done.stdout, done.stderr])

    # --- the window without an engine (N01, N04, N06) ----------------------------------------
    app = Window(binary, work, env, options.monitor, options.shots)
    windows.append(app)
    if not r.check("N01 the window opens without an engine and serves its socket", app.wait_ready()):
        return
    state, _ = app.settle()
    r.check("N01 it says what is missing, with no failure", state["browser"] is False and state["manage"] == "managed"
            and state["active"] is None and state["failure"] is None and state["missing"], state)
    r.check("N01 opening it wrote nothing", tree(home) == [], tree(home))
    sockets = subprocess.run(["ss", "-tunap"], capture_output=True, text=True).stdout
    r.check("N01 it has no network connection", f"pid={app.process.pid}," not in sockets)
    capabilities = app.call("capabilities")
    r.check("N01 capabilities: no engine, a window", capabilities["browserAvailable"] is False
            and capabilities["engines"] == [] and capabilities["window"]["present"] is True, capabilities.get("window"))
    r.check("N04 an engine command over the socket", code(app.raw("space.create", {})) == "ENGINE_NOT_INSTALLED")
    status, reply, _ = nautaz("cli", "space.create", "{}", "--socket", str(app.sock))
    r.check("N04 and from the CLI", status == 1 and reply["error"]["code"] == "ENGINE_NOT_INSTALLED", reply)
    reply = mcp_call(str(binary), app.sock, env, "workspace", {"action": "create"})
    r.check("N04 and from MCP", "ENGINE_NOT_INSTALLED" in json.dumps(reply), reply)
    r.check("M14 the socket has no engines command, not even with a window's label",
            not app.raw("ui.engines", {"open": True, "source": "ui"})["ok"]
            and not app.raw("engines", {"action": "install", "source": "ui"})["ok"])
    status, reply, err = nautaz("doctor", "--json", "--socket", str(app.sock))
    r.check("N06 doctor works and skips only what needs an engine",
            reply["stages"]["endpoint"]["status"] == "pass" and reply["stages"]["isolated"]["status"] == "skip", reply["stages"])
    group = app.stdin("ui.group", {"create": True})
    r.check("N04 «Grupo responsive» is disabled and says why", code(group) == "ENGINE_NOT_INSTALLED", group)
    app.look("light", "es")
    app.shot("01-sin-motor-claro-es")
    app.look("dark", "en")
    app.shot("02-no-engine-dark-en")
    for section in ("sessions", "profiles"):
        app.stdin("ui.view", {"prefs": {"open": True, "section": section}})
        app.shot(f"03-{section}-dark-en")
    app.stdin("ui.view", {"prefs": {"open": False}})
    wizard = app.stdin("ui.connect", {"open": True})["result"]
    wizard = wait_for(lambda: (lambda s: s if s["clients"] and not s["listing"] else None)(
        app.stdin("ui.connect", {})["result"]), 20) or wizard
    r.check("N06 «Conectar mi agente» opens and lists the agents", wizard["open"] and len(wizard["clients"] or []) == 4, wizard)
    app.look("light", "es")
    app.shot("04-asistente-claro-es")
    app.stdin("ui.connect", {"open": False})
    app.stdin("ui.view", {"prefs": {"open": False}})

    # --- «Motores web» and refused packages (M08, M15) ---------------------------------------
    app.engines(open=True)
    app.shot("05-motores-vacio-claro-es")
    r.check("M18 nothing to verify, remove or choose yet", app.do(remove=True)["message"]
            and app.state()["actions"]["default"] == {"disabled": "WhyNotInstalled"}, app.state()["actions"])
    app.engines(form=True)
    app.engines(set={"descriptor": str(first)})
    state = app.do(review=True)
    r.check("M08 without a key only the release key inside Nautaz counts", state["failure"]["code"] == "ENGINE_SIGNATURE_INVALID"
            and state["form"]["preview"] is None, state)
    app.engines(set={"descriptor": str(first), "key": stranger})
    state = app.do(review=True)
    r.check("M08 a key that did not sign it is refused in words", state["failure"]["code"] == "ENGINE_SIGNATURE_INVALID"
            and "No se ha instalado nada" in state["failure"]["text"] and state["form"]["preview"] is None, state)
    r.check("M08 and nothing was written", not engines.exists() and not app.engines(install=True)["ok"])
    app.shot("06-firma-invalida-claro-es")

    # --- review and install (M10, M15, M18) --------------------------------------------------
    app.engines(picked={"field": "key", "result": "file://" + key})
    state = app.do(review=True)
    shown = dict(state["form"]["preview"]["lines"])
    parts = {part["role"]: sum(file["size"] for file in part["files"]) for part in made.descriptor["components"]}
    r.check("M15 before installing: build, parts, space and the signing key", shown["Compilación"] == build
            and shown["Firmado con la clave"] == json.loads(pathlib.Path(key).read_text())["keyId"] and "Navegador Chromium" in shown
            and "Adaptador de Nautaz" in shown and state["form"]["preview"]["neededBytes"] == sum(parts.values())
            and state["form"]["preview"]["freeBytes"] > 0, shown)
    r.check("M15 the review wrote nothing", not engines.exists())
    app.shot("07-revision-claro-es")
    app.look("dark", "en")
    app.engines(install=True)
    slowest, phases = 0.0, []
    while (state := app.state())["work"]:
        started = time.monotonic()
        app.call("capabilities")
        slowest = max(slowest, time.monotonic() - started)
        if state["work"]["phase"] not in phases:
            phases.append(state["work"]["phase"])
            if state["work"]["phase"] == "PhaseExtracting":
                app.shot("08-installing-dark-en")
    r.check(f"M18 the window answers while it installs (worst {slowest * 1000:.0f} ms)", slowest < 0.5)
    r.check("M18 the phases are shown", {"PhaseVerifying", "PhaseExtracting", "PhaseTesting"} <= set(phases), phases)
    r.check("M09 Chromium is installed and healthy", state["active"] and state["active"]["buildId"] == build
            and state["active"]["state"] == "ready" and state["notice"] and state["form"] is None, state)
    r.check("N02 a restart is offered, not done", state["restart"] == "first" and state["browser"] is False
            and code(app.raw("space.create", {})) == "ENGINE_NOT_INSTALLED", state)
    r.check("M08 the key was not remembered", not [path for path in home.rglob("*") if path.is_file()
            and engines not in path.parents and "stranger" in path.read_text(errors="replace")]
            and json.loads(pathlib.Path(key).read_text()) and "good.pub" not in json.dumps(state), None)
    app.shot("09-installed-dark-en")
    app.stdin("ui.view", {"prefs": {"open": False}})
    app.look("light", "es")
    app.shot("10-reiniciar-claro-es")

    # --- restart (N02) ---------------------------------------------------------------------
    # The window saves on its next frame: compare with what it saved, not with what was there.
    saved = lambda: json.loads((home / ".config/nautaz/desktop.json").read_text())
    r.check("N02 the last preferences are saved before the restart",
            wait_for(lambda: (saved().get("theme"), saved().get("locale")) == ("light", "es"), 5))
    preferences = saved()
    pid, argv = app.process.pid, pathlib.Path(f"/proc/{app.process.pid}/cmdline").read_bytes().split(b"\0")[1:]

    def restart():
        started = time.monotonic()
        reply = app.engines(restart=True)
        assert reply["ok"], reply
        time.sleep(0.3)
        ready = wait_for(lambda: app.wait_ready(5) and app.state()["restarting"] is False, 40)
        return ready, time.monotonic() - started

    ready, seconds = restart()
    if not r.check(f"N02 Nautaz restarts on the user's order ({seconds:.1f} s)", ready):
        return
    state = app.do(refresh=True)
    proc = pathlib.Path(f"/proc/{pid}")
    r.check("N02 same process, same arguments, now the engine", app.process.poll() is None
            and proc.joinpath("cmdline").read_bytes().split(b"\0")[1:] == argv
            and str(engines) in os.readlink(proc / "exe") and state["browser"] is True, os.readlink(proc / "exe"))
    r.check("N02 preferences are kept", json.loads((home / ".config/nautaz/desktop.json").read_text()) == preferences)
    pages = Fixture({"/": PAGE})
    space = app.call("space.create", {"viewport": {"width": 1100, "height": 700}})["space"]
    app.call("navigate", {"space": space, "url": pages.base + "/"})
    app.call("wait", {"space": space, "condition": {"kind": "load"}, "timeoutMs": 20000})
    r.check("N02 a real page opens", "Pages open" in json.dumps(app.call("text", {"space": space})))
    app.shot("11-pagina-claro-es")

    # --- the window on the installed engine (M12, M15) ---------------------------------------
    app.engines(open=True)
    app.do(refresh=True)
    state = app.state()
    r.check("M15 it manages the same store and knows its own build", state["manage"] == "managed"
            and state["running"]["buildId"] == build and state["active"]["thisWindow"] is True
            and state["restart"] is None, state)
    r.check("M12 its own engine cannot be removed, and it says why",
            state["actions"]["remove"] == {"disabled": "WhyUsedHere"}
            and "Lo usa esta ventana" in app.engines(remove=True)["error"]["message"], state["actions"])
    app.shot("12-en-uso-claro-es")
    state = app.do(verify=True)
    r.check("M15 the settings stay open while it works", app.settings_open())
    r.check("M09 verify", state["notice"] and state["failure"] is None, state)
    for mode in ("headless", "desktop"):
        state = app.do(default={"mode": mode, "chromium": True})
        r.check(f"M12 default for {mode}", state["defaults"][mode] == "chromium", state["defaults"])
    r.check("M12 the CLI sees the same defaults", nautaz("engines", "default")[1]["result"]["defaults"]
            == {"headless": "chromium", "desktop": "chromium"})
    state = app.do(default={"mode": "desktop", "chromium": False})
    r.check("M12 back to automatic", state["defaults"] == {"headless": "chromium", "desktop": None}, state["defaults"])

    # --- a second build: update and rollback --------------------------------------------------
    app.engines(form=True)
    app.engines(set={"descriptor": str(second), "key": key})
    state = app.do(review=True)
    lines = dict(state["form"]["preview"]["lines"])
    r.check("E08 the parts already installed are reused", state["form"]["preview"]["neededBytes"] == 0
            and lines["Navegador Chromium"] == "ya instalado, se reutiliza", lines)
    state = app.do(install=True)
    r.check("N02 the update offers a restart and keeps the previous build", state["active"]["buildId"] == build + "-b"
            and state["previous"]["buildId"] == build and state["restart"] == "switch", state)
    r.check("M12 the page is still open", "Pages open" in json.dumps(app.call("text", {"space": space})))
    app.shot("13-actualizado-claro-es")
    state = app.do(rollback=True)
    r.check("M12 rollback: the running build is active again and no restart is needed",
            state["active"]["buildId"] == build and state["restart"] is None and state["notice"], state)
    app.engines(removePrevious=True)
    app.shot("14-confirmar-claro-es")
    state = app.do(confirm=True)
    r.check("M12 the other build can be removed", state["previous"] is None and state["active"]["buildId"] == build
            and "liberado" in (state["notice"] or ""), state)

    # A restart from the engine, too: nothing of the old process stays behind.
    app.engines(form=True)
    app.engines(set={"descriptor": str(second), "key": key})
    app.do(review=True)
    app.do(install=True)
    before = {child[0] for child in children(pid)}
    ready, seconds = restart()
    state = app.do(refresh=True)
    r.check(f"N02 restarting from an engine ({seconds:.1f} s) changes the build", ready
            and state["running"]["buildId"] == build + "-b" and state["restart"] is None, state)
    left = [child for child in children(pid) if child[0] in before or child[1].startswith("Z")]
    r.check("N02 no orphans, no zombies of the old process", not left, left)
    variables = dict(item.split("=", 1) for item in (proc / "environ").read_bytes().decode().split("\0") if "=" in item)
    r.check("N02 the user's library path does not grow", variables["LD_LIBRARY_PATH"].count("/lib:") == 1
            and variables["LD_LIBRARY_PATH"].endswith("/user/libs:/more"), variables["LD_LIBRARY_PATH"])
    app.stop()
    r.check("N02 it closes cleanly", app.process.returncode == 0 and not app.sock.exists(), app.process.returncode)

    # --- an engine that cannot start: the window opens and says so ----------------------------
    adapter = next((engines / "components").glob("adapter-*/bin/nautaz"))
    adapter.parent.chmod(0o755)
    moved = adapter.with_name("moved")
    adapter.rename(moved)
    app = Window(binary, work, env, options.monitor, options.shots)
    windows.append(app)
    r.check("N03 a damaged engine does not close the door", app.wait_ready())
    state, _ = app.settle()
    r.check("N03 the window says what is wrong", state["browser"] is False and state["failure"]
            and state["active"]["state"] != "ready" and state["restart"] is None, state)
    app.look("dark", "es")
    app.shot("15-motor-danado-oscuro-es")
    app.engines(open=True)
    app.shot("16-motor-danado-ajustes-oscuro-es")
    app.engines(form=True)
    app.engines(set={"descriptor": str(second), "key": key})
    app.do(review=True)
    state = app.do(install=True)
    r.check("N03 installing the package again repairs it", state["active"]["state"] == "ready"
            and state["failure"] is None and state["restart"] == "first", state)

    # --- remove everything (N03) --------------------------------------------------------------
    app.look("light", "en")
    app.engines(remove=True)
    app.shot("17-remove-light-en")
    state = app.do(confirm=True)
    r.check("N03 removed: no engine and nothing to restart for", state["active"] is None and state["restart"] is None
            and "freed" in state["notice"] and not list((engines / "components").iterdir()), state)
    app.stop()
    app = Window(binary, work, env, options.monitor, options.shots)
    windows.append(app)
    r.check("N03 the next start is the window without an engine", app.wait_ready() and app.settle()[0]["missing"]
            and app.state()["failure"] is None)
    # Corrupt preferences are repaired by choosing a default.
    preferences = home / ".config/nautaz/engines.json"
    preferences.write_text("{")
    app.engines(open=True)
    state = app.do(refresh=True)
    r.check("M12 unreadable defaults are explained", (state["failure"] or {}).get("code") == "ENGINE_PREFERENCES_INVALID", state)
    app.shot("18-defaults-damaged-light-en")
    state = app.do(default={"mode": "headless", "chromium": False})
    r.check("M12 and choosing one repairs them, keeping a copy", state["failure"] is None
            and preferences.with_name("engines.json.invalid").read_text() == "{", state)
    if options.shots:
        resize(own_window(app.process.pid), 720, 480)
        app.look("light", "es")
        app.engines(form=True)
        app.shot("19-estrecha-claro-es")
    app.stop()

    if options.full:
        app = Window(options.full.resolve(), work, {**env, "LD_LIBRARY_PATH": str(options.full.resolve().parent)},
                     options.monitor, options.shots)
        windows.append(app)
        r.check("M15 the full build opens", app.wait_ready())
        app.engines(open=True)
        state, _ = app.settle()
        r.check("M15 there Chromium is included and cannot be changed", state["manage"] == "included"
                and state["browser"] is True and state["running"]["version"]
                and not any(state["actions"].values()) and not app.engines(form=True)["ok"], state)
        app.look("light", "es")
        app.shot("20-incluido-claro-es")
        app.stop()


if __name__ == "__main__":
    sys.exit(main())
