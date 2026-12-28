#!/usr/bin/env python3
"""Spec 056 (M04) window E2E: the panel of a space whose engine runs in its own process.

Opens the window briefly on the existing display with its own socket and an isolated HOME. A
real Chromium space next to one of the executor of the tests (debug builds only): the panel
says in words that it is not live, then shows the last capture; engine names in the footers;
no handoff to a page nobody can touch; a dead engine keeps the window alive.

    DISPLAY=:1 python3 examples/e2e_s3_engine_panels_ui.py $PWD/target/debug/nautaz --monitor DP-0 --shots DIR
"""
import argparse
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from e2e_s3_canopy import App, Results, own_window, wait_for  # noqa: E402
from e2e_s3_engine_router047 import executors  # noqa: E402
from e2e_s3_handoff_ui import fixtures  # noqa: E402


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
    binary = pathlib.Path(options.binary).resolve()
    work = pathlib.Path(tempfile.mkdtemp(prefix="nautaz-e2e-047-ui-"))
    home = work / "home"
    home.mkdir()
    env = dict(os.environ, LD_LIBRARY_PATH=str(binary.parent), HOME=str(home), TMPDIR=str(work),
               XDG_CONFIG_HOME=str(home / ".config"), XDG_DATA_HOME=str(home / ".local/share"),
               NAUTAZ_ARTIFACTS=str(work / "artifacts"), NAUTAZ_CONFIG_DIR=str(work / "config"),
               NAUTAZ_TEST_EXECUTOR=str(binary.parent / "nautaz-test-executor"))
    for key in ("NAUTAZ_PROFILE", "NAUTAZ_ENGINE", "NAUTAZ_CLIENT_ID", "NAUTAZ_CLIENT_NAME"):
        env.pop(key, None)
    server = fixtures()
    base = f"http://127.0.0.1:{server.server_address[1]}"
    r = Results()
    app = App(str(binary), work, env, window=True, monitor=options.monitor)
    wid = None

    def view(params=None):
        return app.stdin("ui.view", params or {})["result"]

    def panel(space):
        return wait_for(lambda: view()["panelEngines"].get(space), 10)

    def capture(name):
        if shots and wid:
            time.sleep(0.6)  # two frames of the window; the file is for people
            subprocess.run(["import", "-window", wid, str(shots / name)], check=False)
            print("shot:", shots / name, flush=True)

    def button(name):
        return {"role": "button", "name": name}

    try:
        r.check("the window opens", app.wait_ready())
        wid = own_window(app.process.pid)
        app.stdin("ui.settings", {"locale": "es", "theme": "light"})
        real = app.call("space.create", {"viewport": {"width": 800, "height": 600}})["space"]
        app.call("navigate", {"space": real, "url": base + "/checkout"})
        said = panel(real)
        r.check("a Chromium panel says nothing new", said == {"engine": "Chromium", "live": True, "note": None}, said)
        test = app.call("space.create", {"engine": "test", "viewport": {"width": 800, "height": 600}})["space"]
        app.call("navigate", {"space": test, "url": base + "/x"})
        app.call("wait", {"space": test, "condition": {"kind": "load"}})
        said = panel(test)
        r.check("without a capture the panel says it in words",
                said["live"] is False and said["note"].startswith("Test no muestra aquí la página"), said)
        capture("047-sin-captura-claro.png")
        app.call("screenshot", {"space": test})
        said = wait_for(lambda: (lambda p: p if "última captura" in p["note"] else None)(panel(test)), 10)
        r.check("with a capture the panel says it is not live", said is not None, panel(test))
        capture("047-captura-claro.png")
        error = app.raw("handoff", {"space": test, "reason": "x"}).get("error", {})
        r.check("nobody is asked to take over a page they cannot touch",
                error.get("code") == "ENGINE_CAPABILITY_UNSUPPORTED", error)
        app.stdin("ui.settings", {"locale": "en", "theme": "dark"})
        for tab in ("console", "details", "performance"):
            view({"select": test, "inspector": {"open": True, "tab": tab}})
            capture(f"047-inspector-{tab}-dark.png")
        view({"inspector": {"open": False}, "menu": {"space": test, "open": True}})
        capture("047-menu-dark.png")
        view({"menu": {"space": test, "open": False}})
        app.call("layout", {"action": "maximize", "space": test})
        r.check("an executor space can be focused", test in view()["panelEngines"])
        app.call("layout", {"action": "restore"})
        error = app.raw("click", {"space": test, "locator": button("Exit")}).get("error", {})
        r.check("a dead engine is an error of its command", error.get("code") == "ENGINE_WORKER_EXITED", error)
        capture("047-motor-terminado-dark.png")
        r.check("the window and the other space go on",
                app.raw("find", {"space": real, "locator": {"role": "heading"}}).get("ok") is True)
        app.call("space.close", {"space": test})
        r.check("closing it leaves one panel", wait_for(lambda: list(view()["panelEngines"]) == [real], 10))
    finally:
        app.stop()
        server.shutdown()
        r.check("no executor is left", wait_for(lambda: not executors(work), 5), executors(work))
        shutil.rmtree(work, ignore_errors=True)
    print(f"\n{r.passed} passed, {r.failed} failed", flush=True)
    return 0 if r.failed == 0 else 1


if __name__ == "__main__":
    raise SystemExit(main())
