#!/usr/bin/env python3
"""Spec 033 (R1): a `state load` seen in the desktop window, with real CEF and the real window
on the existing display (never Xephyr), its own socket and a local fixture only.

The window serves the socket (spec 009); `state save`/`state load` go over it like an agent
would. The `ui.view` hook reports the panel chips (`sessions`) and `ui.session` the "Sesión"
section of the panel menu; both must show the state file session ("archivo de estado ·
<file>"), `Desconectar` must remove it (the page stops receiving the cookie) and nothing of
the state (cookie or storage values) may reach the hooks' output. One encrypted file (spec
033 R2, debug-only test keyring) and one plain file by absolute path.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  DISPLAY=:1 python3 examples/e2e_s3_state_ui.py $PWD/target/debug/nautaz [--shots DIR] [--keep]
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
from e2e_s3_storage027 import JWT, SESSION_SECRET, account, login  # noqa: E402
from gate_common import Fixture  # noqa: E402

SECRETS = [SESSION_SECRET, JWT]


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    parser.add_argument("--monitor")
    parser.add_argument("--shots")
    parser.add_argument("--keep", action="store_true")
    options = parser.parse_args()
    if not os.environ.get("DISPLAY"):
        raise SystemExit("needs DISPLAY (the window opens briefly on the existing display)")
    shots = pathlib.Path(options.shots) if options.shots else None
    if shots:
        shots.mkdir(parents=True, exist_ok=True)
    binary = str(pathlib.Path(options.binary).resolve())
    work = pathlib.Path(tempfile.mkdtemp(prefix="nautaz-e2e-state-ui-"))
    auth = work / "auth"
    auth.mkdir(mode=0o700)
    env = dict(os.environ, LD_LIBRARY_PATH=str(pathlib.Path(binary).parent),
               NAUTAZ_ARTIFACTS=str(work / "artifacts"), NAUTAZ_CONFIG_DIR=str(work / "config"),
               XDG_CONFIG_HOME=str(work / "xdg-config"),
               NAUTAZ_TEST_STATE_KEYRING=str(work / "test-keyring"))
    for key in ("NAUTAZ_COOKIE_SOURCE", "NAUTAZ_COOKIE_SOURCE_DIR", "NAUTAZ_PROFILE", "NAUTAZ_STATE_DIR"):
        env.pop(key, None)
    fx = Fixture({"/login": login, "/account": account})
    origin = fx.base.replace("127.0.0.1", "tienda.localhost")
    r = Results()
    app = App(binary, work, env, window=True, monitor=options.monitor)
    outputs = []
    wid = None

    def capture(name):
        if shots and wid:
            time.sleep(1.2)
            subprocess.run(["import", "-window", wid, str(shots / name)], check=False)
            print("shot:", shots / name, flush=True)

    def call(method, params=None):
        reply = app.raw(method, params)
        outputs.append(json.dumps(reply))
        return reply

    def title(space, prefix, timeout=10):
        status = wait_for(lambda: (lambda s: s if s.get("title", "").startswith(prefix) else None)(
            app.call("status", {"space": space})), timeout)
        return (status or {}).get("title", "")

    def logged(space):
        """Whether the page request of a fresh navigation carried the session cookie."""
        before = len(fx.hits("/account"))
        app.call("navigate", {"space": space, "url": f"{origin}/account?t={time.monotonic()}"})
        if not wait_for(lambda: len(fx.hits("/account")) > before or None, 15):
            return None
        return SESSION_SECRET in fx.hits("/account")[-1]["headers"].get("Cookie", "")

    def chips():
        view = app.stdin("ui.view")["result"]
        outputs.append(json.dumps(view))
        return view.get("sessions") or {}

    def section(space):
        reply = app.stdin("ui.session", {"space": space})
        outputs.append(json.dumps(reply))
        return reply.get("result") or {}

    try:
        if not r.check("W0 window ready on its own socket", app.wait_ready()):
            return 1
        wid = own_window(app.process.pid) if shots else None
        source = app.call("space.create", {"viewport": {"width": 1000, "height": 640}})["space"]
        app.call("navigate", {"space": source, "url": f"{origin}/login"})
        r.check("W0 fixture login ready in the window", title(source, "ready") == "ready")

        saved = call("state", {"space": source, "action": "save", "name": "tienda.json",
                               "domains": ["tienda.localhost"], "encrypt": True})
        r.check("W1 encrypted state save by name over the window's socket",
                saved.get("ok") and saved["result"].get("encrypted") is True and saved["result"].get("cookies") == 1, saved)
        plain_path = auth / "plano.json"
        plain = call("state", {"space": source, "action": "save", "path": str(plain_path), "domains": ["tienda.localhost"]})
        r.check("W1 plain state save by absolute path", plain.get("ok") and plain_path.is_file(), plain)
        app.call("space.close", {"space": source})

        target = app.call("space.create", {"viewport": {"width": 1000, "height": 640}})["space"]
        loaded = call("state", {"space": target, "action": "load", "name": "tienda.json", "domains": ["tienda.localhost"]})
        r.check("W2 state load (encrypted, by name) into a fresh space of the window",
                loaded.get("ok") and loaded["result"].get("encrypted") is True and loaded["result"].get("cookieSession"), loaded)
        fresh = app.call("status", {"space": target})
        r.check("W2 the seeding page is not left as the panel URL (status url/title/events)",
                "__nautaz_state__" not in json.dumps(fresh) and not fresh.get("url"), [fresh.get("url"), fresh.get("title")])
        capture("s033-state-loaded-fresh.png")
        r.check("W2 the page in the window gets the session", logged(target) is True)
        chip = wait_for(lambda: chips().get(target), 5) or {}
        r.check("W3 ui.view sessions: the panel chip names the state file",
                chip.get("label") == "archivo de estado · tienda.json", chip)
        r.check("W3 the chip tooltip lists the session domains", "tienda.localhost" in chip.get("tooltip", ""), chip)
        session_open = app.stdin("ui.session", {"space": target, "open": True})
        report = wait_for(lambda: (lambda s: s if s.get("open") else None)(section(target)), 10) or {}
        rows = report.get("sessions") or []
        r.check("W4 ui.session: the Sesión section lists the state file session",
                session_open.get("ok") and len(rows) == 1 and rows[0].get("profile") == "tienda.json"
                and rows[0].get("id") == loaded["result"]["cookieSession"], rows)
        r.check("W4 the section chip matches the panel chip",
                (report.get("chip") or {}).get("label") == "archivo de estado · tienda.json", report.get("chip"))
        capture("s033-state-session-menu.png")
        app.stdin("ui.session", {"space": target, "open": False})
        capture("s033-state-session-chip.png")

        # A second session from a plain file by path in another space: two chips.
        other = app.call("space.create", {"viewport": {"width": 1000, "height": 640}})["space"]
        loaded2 = call("state", {"space": other, "action": "load", "path": str(plain_path), "domains": ["tienda.localhost"]})
        r.check("W5 a plain state load by path into another space", loaded2.get("ok") and loaded2["result"].get("encrypted") is False, loaded2)
        both = wait_for(lambda: (lambda c: c if c.get(other) and c.get(target) else None)(chips()), 5) or {}
        r.check("W5 each panel shows its own state file chip",
                (both.get(other) or {}).get("label") == "archivo de estado · plano.json"
                and (both.get(target) or {}).get("label") == "archivo de estado · tienda.json", both)
        capture("s033-state-two-panels.png")

        off = app.stdin("ui.session", {"space": target, "disconnect": loaded["result"]["cookieSession"]})
        outputs.append(json.dumps(off))
        r.check("W6 Desconectar removes the state file session", off.get("ok")
                and not (off.get("result") or {}).get("section", {}).get("sessions"), off)
        r.check("W6 the page stops receiving the session", logged(target) is False)
        gone = wait_for(lambda: None if chips().get(target) else True, 5)
        r.check("W6 the chip of that panel is hidden", gone is True, chips())
        r.check("W6 status.cookieSessions is empty", not app.call("status", {"space": target}).get("cookieSessions"))

        all_out = "\n".join(outputs)
        r.check("W7 no state value in any socket reply or hook output",
                not any(secret in all_out for secret in SECRETS))
        r.check("W7 the window is still responsive", app.raw("capabilities", timeout=10).get("ok"))
    finally:
        app.stop()
        fx.close()
        if not options.keep:
            shutil.rmtree(work, ignore_errors=True)
    print(f"\n{r.passed} PASS / {r.failed} FAIL", flush=True)
    return 0 if r.failed == 0 else 1


if __name__ == "__main__":
    raise SystemExit(main())
