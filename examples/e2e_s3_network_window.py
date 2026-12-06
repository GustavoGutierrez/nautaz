#!/usr/bin/env python3
"""Spec 026 R5 in the desktop window: the «Red simulada» badge of a panel header appears
while the space has active `route` rules and disappears when they are cleared or
`policy.routes` goes back to `deny`. Read through the `ui.view` stdin hook (`network`).
Spec 032 R7: the badge reports its own glyph; `--theme light|dark` takes the screenshots
of both themes.

Opens the window briefly on the existing display (binary with `desktop`); never --xephyr.

Usage:
  DISPLAY=:1 python3 examples/e2e_s3_network_window.py $PWD/target/debug/nautaz [--shots DIR] [--theme light|dark]
"""
import argparse
import os
import pathlib
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from e2e_s3_canopy import App, Results, own_window, wait_for  # noqa: E402
from gate_common import Fixture  # noqa: E402


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    parser.add_argument("--monitor")
    parser.add_argument("--shots")
    parser.add_argument("--theme", choices=["light", "dark"], help="spec 032 R7: NAUTAZ_THEME for the screenshots")
    options = parser.parse_args()
    if not os.environ.get("DISPLAY"):
        raise SystemExit("needs DISPLAY (the window opens briefly on the existing display)")
    shots = pathlib.Path(options.shots) if options.shots else None
    if shots:
        shots.mkdir(parents=True, exist_ok=True)
    binary = str(pathlib.Path(options.binary).resolve())
    work = pathlib.Path(tempfile.mkdtemp(prefix="nautaz-e2e-network-ui-"))
    env = dict(os.environ, LD_LIBRARY_PATH=str(pathlib.Path(binary).parent),
               NAUTAZ_ARTIFACTS=str(work / "artifacts"), NAUTAZ_CONFIG_DIR=str(work / "config"))
    if options.theme:
        env["NAUTAZ_THEME"] = options.theme
    fx = Fixture({"/": "<!doctype html><title>net</title><p>hola"})
    r = Results()
    app = App(binary, work, env, window=True, monitor=options.monitor)
    try:
        if not r.check("W0 window ready on its own socket", app.wait_ready()):
            return 1
        wid = own_window(app.process.pid) if shots else None
        space = app.call("space.create", {"viewport": {"width": 1000, "height": 640}})["space"]
        app.call("navigate", {"space": space, "url": fx.base + "/"})
        wait_for(lambda: app.call("status", {"space": space})["phase"] == "loaded", 15)

        def badge():
            view = app.stdin("ui.view", {})
            return (view.get("result") or {}).get("network", {}).get(space, "missing")

        r.check("W1 no badge by default (routes deny)", wait_for(lambda: badge() is None, 5), badge())
        app.call("policy", {"space": space, "routes": "allow"})
        r.check("W1 no badge with allow but no rules", badge() is None, badge())
        app.call("route", {"space": space, "action": "add", "rule": {"url": "*/api/*", "abort": "failed"}})
        shown = wait_for(lambda: (lambda b: b if b else None)(badge()), 5)
        r.check("W2 «Red simulada» badge while a rule is active, tooltip counts rules",
                shown and shown["label"] == "Red simulada" and "1 reglas" in shown["tooltip"], shown)
        r.check("032 R7 the badge has its own glyph (not the Canopy chip)",
                shown and shown.get("icon") == "simulated-network", shown)
        if shots and wid:
            time.sleep(1.2)
            subprocess.run(["import", "-window", wid, str(shots / f"s032-red-simulada-{options.theme or 'system'}.png")], check=False)
        app.call("route", {"space": space, "action": "clear"})
        r.check("W3 cleared rules hide the badge", wait_for(lambda: badge() is None, 5), badge())
        app.call("route", {"space": space, "action": "add", "rule": {"url": "*/api/*", "abort": "failed"}})
        app.call("policy", {"space": space, "routes": "deny"})
        r.check("W3 routes deny hides the badge (rules dropped)", wait_for(lambda: badge() is None, 5), badge())
    finally:
        app.stop()
        fx.close()
    print(f"{r.passed}/{r.passed + r.failed} checks passed", flush=True)
    return 1 if r.failed else 0


if __name__ == "__main__":
    sys.exit(main())
