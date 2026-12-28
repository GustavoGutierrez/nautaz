#!/usr/bin/env python3
"""Spec 047 window E2E, phase 2: Firefox in Settings › «Motores web» of the light Nautaz.

Opens the window on the existing DISPLAY (never Xephyr) with an isolated HOME and a release of
a local HTTPS server that also stands for Mozilla's. Driven by the `ui.engines` hook, the same
paths as the buttons: review, download with cancel, install, a page, default, in use, verify,
remove, and next to Chromium.

    DISPLAY=:1 python3 examples/e2e_s3_engines_firefox_ui.py PACKAGES --firefox-archive FILE \\
        --monitor DP-0 [--shots DIR]

PACKAGES is a debug build, as for e2e_s3_engines_firefox047.py.
"""
import argparse
import os
import pathlib
import sys
import tempfile
import time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from e2e_s3_engines_firefox047 import PAGE, World  # noqa: E402
from e2e_s3_engines_ui import Window, own_window, resize  # noqa: E402
from gate_common import Fixture, Results, wait_until  # noqa: E402
from updates_common import remove  # noqa: E402


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("old", type=pathlib.Path)
    parser.add_argument("--firefox-archive", type=pathlib.Path, required=True)
    parser.add_argument("--monitor")
    parser.add_argument("--shots", type=pathlib.Path)
    options = parser.parse_args()
    options.new = None
    if not os.environ.get("DISPLAY"):
        raise SystemExit("needs DISPLAY (the window opens on the existing display)")
    if options.shots:
        options.shots.mkdir(parents=True, exist_ok=True)
    work = pathlib.Path(tempfile.mkdtemp(prefix="nautaz-e2e-firefox-ui-"))
    results, windows = Results("S3-engines-firefox-ui-047"), []
    try:
        world = World(options, work, results)
        world.fresh_home()
        body(options, world, results.check, windows)
    except Exception as error:  # noqa: BLE001 - recorded as a FAIL, never hidden
        import traceback

        traceback.print_exc()
        results.check(f"script completed ({type(error).__name__})", False, str(error))
    finally:
        for window in windows:
            window.stop()
        remove(work)
    return 1 if results.summary()["FAIL"] else 0


def body(options, world, check, windows):
    shelf, url = world.shelf, Fixture({"/": PAGE}).base + "/"
    display = {key: os.environ[key] for key in ("DISPLAY", "XAUTHORITY") if key in os.environ}
    folder = world.work / "window"
    folder.mkdir(mode=0o700)
    env = {**world.env(**display), "NAUTAZ_NO_UPDATE_CHECK": "1", "NAUTAZ_ARTIFACTS": str(folder / "artifacts")}
    app = Window(world.nautaz, folder, env, options.monitor, options.shots)
    windows.append(app)
    if not check("the window opens without an engine", app.wait_ready()):
        return

    def pictures(name, *looks, firefox=False):
        for theme, locale in looks or (("light", "es"), ("dark", "en")):
            app.look(theme, locale)
            if firefox:
                app.stdin("ui.view", {"prefs": {"open": True, "reveal": "firefox"}})
            app.shot(f"{name}-{theme}-{locale}")

    def actions():
        return app.state()["firefox"]["actions"]

    resize(own_window(app.process.pid), 1200, 860)
    app.settle()
    app.engines(open=True)
    app.settle()
    check("M15 Firefox can be installed, and nothing else yet", actions()["install"] == "enabled"
          and not actions()["verify"] and not actions()["remove"], actions())
    pictures("01-available")
    pictures("01-firefox", firefox=True)

    # --- review ----------------------------------------------------------------------------
    state = app.do(published=True, engine="firefox")
    lines = dict(state["form"]["preview"]["lines"]) if state.get("form") else {}
    said = str(lines)
    check("M15 before installing: version, server, licence, sizes and key", world.pin["version"] in said and "localhost" in said
          and "MPL" in said and state["form"]["preview"]["downloadBytes"] > 90_000_000
          and state["form"]["preview"]["freeBytes"] > 0, state)
    check("A04 the review downloads nothing", shelf.downloaded() == [], shelf.downloaded())
    pictures("02-review")

    # --- download, cancel, install ---------------------------------------------------------
    shelf.slow = 0.03
    app.engines(install=True)
    moving = wait_until(lambda: (app.state()["work"] or {}).get("percent"), 20)
    check("M15 the download shows its progress", moving, app.state())
    pictures("03-downloading", ("dark", "es"))
    app.engines(cancelDownload=True)
    started = time.monotonic()
    state, _ = app.settle()
    check("M15 it can be cancelled", time.monotonic() - started < 5 and state["firefox"]["active"] is None, state)
    shelf.slow = 0
    app.look("light", "es")
    state = app.do(published=True, engine="firefox")
    reply = app.engines(install=True)
    check("M15 the install starts", reply["ok"], reply)
    slowest, phases = 0.0, []
    while (state := app.state())["work"]:
        begun = time.monotonic()
        app.call("capabilities")
        slowest = max(slowest, time.monotonic() - begun)
        if state["work"]["phase"] not in phases:
            phases.append(state["work"]["phase"])
            check(f"the phase {state['work']['phase']} names no other engine", "Chromium" not in state["work"]["text"]
                  and "{" not in state["work"]["text"], state["work"])
    check(f"M18 the window answers while it installs (worst {slowest * 1000:.0f} ms)", slowest < 0.5)
    state, _ = app.settle()
    check("M09 Firefox is installed and healthy", (state["firefox"]["active"] or {}).get("state") == "ready"
          and "Firefox" in (state["notice"] or ""), state)
    check("M15 no restart is needed", state["restart"] is None, state["restart"])
    pictures("04-installed")
    pictures("04-firefox", ("light", "en"), ("dark", "es"), firefox=True)
    if options.shots:
        resize(own_window(app.process.pid), 720, 560)
        pictures("05-narrow", ("light", "es"))
        resize(own_window(app.process.pid), 1200, 860)

    # --- default ---------------------------------------------------------------------------
    check("M12 it can be the default of headless and never of the window", "firefox" in state["choices"]["headless"]
          and "firefox" not in state["choices"]["desktop"], state["choices"])
    state = app.do(default={"mode": "headless", "engine": "firefox"})
    check("M12 chosen for headless", state["defaults"] == {"headless": "firefox", "desktop": None}, state)
    reply = app.engines(default={"mode": "desktop", "engine": "firefox"})
    check("M12 refused for the window", not reply["ok"] or app.settle()[0]["defaults"]["desktop"] is None, reply)

    # --- a page, in the same window ----------------------------------------------------------
    app.stdin("ui.view", {"prefs": {"open": False}})
    space = app.call("space.create", {"engine": "firefox", "viewport": {"width": 900, "height": 560}})["space"]
    app.call("navigate", {"space": space, "url": url})
    app.call("wait", {"space": space, "condition": {"kind": "text", "text": "Pages open"}, "timeoutMs": 15000})
    app.call("screenshot", {"space": space})
    check("M15 a page opens at once with the installed Firefox", "Firefox/" in app.call("text", {"space": space})["text"]
          and any(exe.startswith(str(world.engines)) for exe in world.firefoxes().values()), world.firefoxes())
    pictures("06-page")
    app.engines(open=True)
    app.do(refresh=True)
    reply = app.engines(remove=True, engine="firefox")
    check("M12 in use: it cannot be removed and says why", not reply["ok"] and "Chromium" not in reply["error"]["message"], reply)
    pictures("07-in-use", ("light", "es"), firefox=True)
    app.call("space.close", {"space": space})
    check("M12 closing the space frees it", wait_until(lambda: not app.do(refresh=True)["firefox"]["active"]["inUse"], 15))
    state = app.do(verify=True, engine="firefox")
    check("M12 verify", state["failure"] is None and "coinciden" in (state["notice"] or ""), state)

    # --- with Chromium -----------------------------------------------------------------------
    app.do(published=True)
    state = app.do(install=True)
    check("M12 both installed; only Chromium asks for a restart", state["active"] and state["firefox"]["active"]
          and state["restart"] == "first", state)
    pictures("08-both", ("dark", "es"), ("light", "en"))

    # --- remove -----------------------------------------------------------------------------
    app.look("light", "es")
    app.engines(remove=True, engine="firefox")
    app.shot("09-remove-light-es")
    state = app.do(confirm=True)
    check("M12 removed, with its default; Chromium stays", state["firefox"]["active"] is None and state["active"]
          and state["defaults"]["headless"] is None and state["failure"] is None, state)
    check("M14 nothing of this is reachable from the socket", not app.raw("ui.engines", {"published": True, "engine": "firefox"})["ok"]
          and not app.raw("engines.install", {"engine": "firefox"})["ok"])
    app.stop()
    check("it closes cleanly", app.process.returncode == 0, app.process.returncode)
    world.nothing_left("the window")


if __name__ == "__main__":
    sys.exit(main())
