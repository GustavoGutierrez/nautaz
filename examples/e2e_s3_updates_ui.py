#!/usr/bin/env python3
"""Spec 059 window E2E: the card of a new version, from the first look to the restart.

The window of a real older light Nautaz, with its Chromium installed, on the existing DISPLAY
(never Xephyr), with an isolated HOME and a release published by a local HTTPS server. It is
driven by the `ui.updates` hook, the same paths as the buttons. OLD and NEW as in
e2e_s3_updates059.py.

    python3 examples/e2e_s3_updates_ui.py OLD NEW --monitor DP-0 [--shots SHOTS]
"""
import argparse
import json
import os
import pathlib
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from e2e_s3_canopy import own_window  # noqa: E402
from e2e_s3_engines_ui import Window, resize  # noqa: E402
from e2e_s3_updates059 import PAGE, World, version_of  # noqa: E402
from gate_common import Fixture, Results, wait_until  # noqa: E402
from updates_common import remove  # noqa: E402


class UpdateWindow(Window):
    def updates(self, **params):
        return self.stdin("ui.updates", params)["result"]

    def until(self, state, timeout=60):
        """The report once the card is in `state`, and the steps seen meanwhile."""
        steps, end = [], time.monotonic() + timeout
        while time.monotonic() < end:
            report = self.updates()
            if report["step"] and report["step"] not in steps:
                steps.append(report["step"])
            if report["state"] == state and not report["checking"]:
                return report, steps
            time.sleep(0.03)
        raise TimeoutError((state, report, steps))

    def size(self, width, height):
        resize(own_window(self.process.pid), width, height)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("old", type=pathlib.Path)
    parser.add_argument("new", type=pathlib.Path)
    parser.add_argument("--monitor")
    parser.add_argument("--shots", type=pathlib.Path)
    options = parser.parse_args()
    if not os.environ.get("DISPLAY"):
        raise SystemExit("needs DISPLAY (the window opens on the existing display)")
    if options.shots:
        options.shots.mkdir(parents=True, exist_ok=True)
    work = pathlib.Path(tempfile.mkdtemp(prefix="nautaz-e2e-updates-ui-"))
    results, windows = Results("S3-updates-059-window"), []
    try:
        body(options, World(options, work, results), results.check, windows)
    except Exception as error:  # noqa: BLE001 - recorded as a FAIL, never hidden
        import traceback

        traceback.print_exc()
        results.check(f"script completed ({type(error).__name__})", False, str(error))
    finally:
        for window in windows:
            window.stop()
        if results.items and any(status == "FAIL" for status, *_ in results.items):
            for log in work.rglob("nautaz.err"):
                print(log.read_text(errors="replace")[-2000:], file=sys.stderr)
        remove(work)
    return 1 if results.summary()["FAIL"] else 0


def body(options, world, check, windows):
    shelf, home = world.shelf, world.home
    page = Fixture({"/": PAGE}).base + "/"
    world.publish(world.v_old)
    world.run(world.packages / "bin/nautaz", "update", "setup", "--yes")
    nautaz = home / ".local/bin/nautaz"
    status, answer, err = world.run(nautaz, "engines", "install", "chromium", "--yes")
    check("setup: the older light Nautaz with its Chromium", status == 0, (answer, err[-400:]))
    display = {key: os.environ[key] for key in ("DISPLAY", "XAUTHORITY") if key in os.environ}

    def open_window(name, **extra):
        folder = world.work / name
        folder.mkdir(mode=0o700)
        env = {**world.env(**display), "NAUTAZ_ARTIFACTS": str(folder / "artifacts"), **extra}
        window = UpdateWindow(nautaz, folder, env, options.monitor, options.shots)
        windows.append(window)
        assert window.wait_ready(), "the window did not answer"
        return window

    def pictures(window, name, sizes=((1200, 800),), looks=(("dark", "es"), ("light", "en"))):
        """Also checks that the whole card is in sight: a report of its buttons is not enough."""
        time.sleep(0.3)
        report = window.updates()
        if report["card"]:
            check(f"A05 the whole card is in sight: {name}", report["clipped"] is False, report)
        if not options.shots:
            return
        for width, height in sizes:
            window.size(width, height)
            for theme, locale in looks:
                window.look(theme, locale)
                window.shot(f"{name}-{theme}-{locale}-{width}")
        window.size(1200, 800)
        window.look("dark", "es")

    # --- an automatic check that fails says nothing ------------------------------------------
    good = world.signed[world.v_new]
    shelf.release = b"not a release"
    window = open_window("w1")
    window.look("dark", "es")
    wait_until(lambda: shelf.requests, 20)
    report, _ = window.until("idle")
    check("A02 a failed automatic check shows nothing", report["card"] is None and report["failure"] is None, report)
    window.updates(check=True)
    report, _ = window.until("checkFailed")
    check("A05 a check asked by the person says why it failed", report["failure"]["text"], report)
    window.updates(open=True)
    pictures(window, "check-failed", sizes=((1200, 800), (640, 720)))
    window.stdin("ui.view", {"prefs": {"open": False}})

    # --- a new version --------------------------------------------------------------------
    shelf.release = good
    shelf.requests.clear()
    window.updates(check=True)
    report, _ = window.until("available")
    check("A05 the card: versions, size and what it includes", report["latest"] == world.v_new
          and any("MB" in line for line in report["lines"]) and any("Chromium" in line for line in report["lines"]), report)
    check("A04 it waits for the person", report["buttons"][0] == "Instalar" and shelf.downloaded() == [], report["buttons"])
    space = window.call("space.create", {"viewport": {"width": 800, "height": 600}})["space"]
    window.call("navigate", {"space": space, "url": page})
    pictures(window, "available", sizes=((1200, 800), (640, 720)))

    # --- an agent ---------------------------------------------------------------------------
    for method in ("ui.updates", "update.install"):
        reply = window.raw(method, {"install": True})
        check(f"A04 {method} by the socket is refused", not reply["ok"], reply)
    check("A04 and nothing was downloaded", shelf.downloaded() == [] and window.updates()["state"] == "available")

    # --- cancel -----------------------------------------------------------------------------
    shelf.slow = 0.3  # The base must not be complete when it is cancelled: a verified file is kept.
    window.updates(install=True)
    report = wait_until(lambda: (lambda r: r if (r["fraction"] or 0) > 0.1 else None)(window.updates()), 30)
    check("A05 the download shows its progress", report and report["step"].startswith("Descargando"), report)
    pictures(window, "downloading")
    shelf.slow = 0.5
    window.updates(cancel=True)
    report, _ = window.until("available", 5)
    check("A05 cancel is immediate and offers it again", report["failure"] is None, report)
    check("A05 and nothing changed", version_of(world, nautaz) == world.v_old)

    # --- a download that is not the signed one ------------------------------------------------
    shelf.slow = None
    shelf.altered = world.one(world.new, "nautaz-base-*").name
    window.updates(install=True)
    report, _ = window.until("failed")
    check("A09 an altered file is explained and can be tried again", report["failure"]["code"] == "ARTIFACT_HASH_MISMATCH", report)
    pictures(window, "failed")
    shelf.altered = None

    # --- skip ---------------------------------------------------------------------------------
    window.updates(check=True)
    window.until("available")
    report = window.updates(skip=True)
    check("A05 skipping closes the card", wait_until(lambda: window.updates()["card"] is None, 5), report)
    window.stop()
    shelf.requests.clear()
    window = open_window("w2")
    wait_until(lambda: shelf.requests and not window.updates()["checking"], 20)
    time.sleep(0.5)  # An absence: nothing announces that no card will come.
    check("A05 a skipped version does not come back by itself", window.updates()["card"] is None, window.updates())
    window.look("dark", "es")
    window.updates(check=True)
    report, _ = window.until("available")
    check("A05 but a manual check shows it", report["card"] is not None, report)

    # --- the setting ----------------------------------------------------------------------------
    window.updates(later=True)
    window.updates(open=True)
    window.updates(auto=False)
    off = wait_until(lambda: window.updates()["settings"].get("autoCheck") is False, 10)
    saved = json.loads((home / ".config/nautaz/updates.json").read_text())
    check("A02 the switch in Ajustes is saved", off and saved["autoCheck"] is False, saved)
    pictures(window, "settings", sizes=((1200, 800), (640, 720)))
    window.updates(auto=True)
    wait_until(lambda: window.updates()["settings"].get("autoCheck") is True, 10)

    # --- install and restart ----------------------------------------------------------------------
    window.stdin("ui.view", {"prefs": {"open": False}})
    space = window.call("space.create", {"viewport": {"width": 800, "height": 600}})["space"]
    window.call("navigate", {"space": space, "url": page})
    window.updates(check=True)
    window.until("available")
    window.updates(install=True)
    report, steps = window.until("ready", 120)
    check("A05 the steps are shown", len(steps) >= 2, steps)
    check("A06 it is installed and the window goes on", version_of(world, nautaz) == world.v_new
          and window.call("status", {"space": space})["title"] == "Page of the test" and report["restart"] is True, report)
    pictures(window, "ready", sizes=((1200, 800), (640, 720)))
    window.updates(restart=True)
    restarted = wait_until(lambda: window.wait_ready(5) and window.updates()["state"] == "idle", 40)
    if not check("A06 «Reiniciar» opens the new version", restarted):
        return
    known = window.call("capabilities")
    running = os.readlink(f"/proc/{window.process.pid}/exe")
    adapter = json.loads(next(world.new.glob("nautaz-engine-chromium-*.engine.json")).read_text())["components"][-1]
    check("A08 with its own Chromium", known["engine"] == "cef" and f"adapter-{adapter['contentSha256'][:32]}" in running, running)
    window.updates(check=True)
    report = wait_until(lambda: (lambda r: None if r["checking"] else r)(window.updates()), 20)
    check("A05 a manual check with nothing new says so", report["state"] == "upToDate" and report["card"] is None, report)
    window.updates(open=True)
    pictures(window, "up-to-date")


if __name__ == "__main__":
    sys.exit(main())
