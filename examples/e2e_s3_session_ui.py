#!/usr/bin/env python3
"""Spec 018: imported browser sessions in the desktop window, with real CEF and the real
window on the existing display (never Xephyr), its own socket and synthetic sources only.

Synthetic sources: a temporary `XDG_CONFIG_HOME` with a fake `google-chrome` user data dir
(two profiles, "Trabajo" = Default and "Personal" = Profile 1, last used), built with the
helpers of `e2e_s3_cookies.py` (Chromium v24 cookie DB, `v10` values). The user's real
browser profiles are never read. A local fixture on 127.0.0.1 reads the `Cookie` header the
page really sent (`app.localhost` resolves to loopback inside Chromium).

The `ui.session` stdin hook drives the same code the "Sesión" section of the panel menu
runs (fill the form, press "Conectar"/"Desconectar", pick the default profile); engine
actions run as cooperative tasks with `source:"ui"`.

Checked: picker from `cookies sources` (display names, default and last used marks),
Conectar disabled without domains, "Todos los dominios" and Google domains need an explicit
confirmation (warning flag), sensitive categories as unticked checkboxes (all of them for
"Todos los dominios"; skipped unless ticked, with a summary of what was left out), import/clear through the protocol (`cookieSessions`, the page
receives and stops receiving the cookies, activity `source:"ui"`), the panel chip (one
session, several), the `SOURCE_SIGNOUT_RISK` warning of a confirmed Google import, the
default profile in Preferences (`setDefault` / reset), window screenshots and (spec 042-C) the
section on a platform where importing is not verified (simulated by the debug build).

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  DISPLAY=:1 python3 examples/e2e_s3_session_ui.py $PWD/target/debug/nautaz [--monitor HDMI-1-0] [--shots DIR]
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
from e2e_s3_cookies import SECRET_MARK, cookie, echo, write_user_data_dir  # noqa: E402
from gate_common import Fixture  # noqa: E402

PERSONAL = [
    cookie(".app.localhost", "dom_p", f"{SECRET_MARK}P1"),
    cookie(".google.com", "SID", f"{SECRET_MARK}P2"),
    cookie("accounts.google.com", "LSID", f"{SECRET_MARK}P3", secure=True),
]
WORK = [cookie("app.localhost", "host_t", f"{SECRET_MARK}T1")]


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
    work = pathlib.Path(tempfile.mkdtemp(prefix="nautaz-e2e-session-ui-"))
    config_home = work / "xdg-config"
    write_user_data_dir(config_home / "google-chrome",
                        {"Default": ("Trabajo", WORK), "Profile 1": ("Personal", PERSONAL)},
                        last_used="Profile 1")
    env = dict(os.environ, LD_LIBRARY_PATH=str(pathlib.Path(binary).parent),
               NAUTAZ_ARTIFACTS=str(work / "artifacts"), NAUTAZ_CONFIG_DIR=str(work / "config"),
               XDG_CONFIG_HOME=str(config_home))
    for key in ("NAUTAZ_COOKIE_SOURCE", "NAUTAZ_COOKIE_SOURCE_DIR", "NAUTAZ_PROFILE"):
        env.pop(key, None)
    fx = Fixture({"/echo": echo})
    page = fx.base.replace("127.0.0.1", "app.localhost") + "/echo"
    r = Results()
    app = App(binary, work, env, window=True, monitor=options.monitor)
    wid = None

    def capture(name):
        if shots and wid:
            time.sleep(1.2)
            subprocess.run(["import", "-window", wid, str(shots / name)], check=False)
            print("shot:", shots / name, flush=True)

    def session(params):
        return app.stdin("ui.session", params)

    def section(space):
        return session({"space": space})["result"]

    def sent():
        hits = fx.hits("/echo")
        header = hits[-1]["headers"].get("Cookie", "") if hits else ""
        return {part.split("=", 1)[0].strip() for part in header.split(";") if part.strip()}

    def visit(space):
        before = len(fx.hits("/echo"))
        app.call("navigate", {"space": space, "url": page})
        wait_for(lambda: len(fx.hits("/echo")) > before and app.call("status", {"space": space})["phase"] == "loaded", 15)
        return sent()

    try:
        if not r.check("U0 window ready on its own socket", app.wait_ready()):
            return 1
        wid = own_window(app.process.pid) if shots else None
        space = app.call("space.create", {"viewport": {"width": 1100, "height": 700}})["space"]
        r.check("U0 page loads without cookies", visit(space) == set(), sent())

        # R01: picker from `cookies sources`, opened with the menu.
        opened = session({"space": space, "open": True})
        r.check("U1 ui.session open is accepted", opened.get("ok"), opened)
        report = wait_for(lambda: (lambda s: s if s["sources"]["loaded"] and s["open"] else None)(section(space)), 20)
        r.check("U1 the menu opens with the Sesión section and the sources load", report, report)
        report = report or section(space)
        labels = [o["label"] for o in report["sources"]["options"]]
        r.check("U1 picker: default first with the profile display name, then every profile",
                labels[:1] == ["Predeterminado · Google Chrome · Personal (Profile 1)"]
                and "Google Chrome · Trabajo (Default)" in labels
                and "Google Chrome · Personal (Profile 1) · predeterminado · último usado" in labels, labels)
        r.check("U1 the default source is preselected", report["form"]["source"] == 0, report["form"])
        r.check("U2 Conectar is disabled without domains", not report["connectEnabled"] and report["blocker"], report)
        capture("s018-session-menu.png")

        # R02: domains required; all domains and Google domains need the confirmation.
        e = session({"space": space, "connect": {"domains": ""}})
        r.check("U2 connect without domains -> CONNECT_DISABLED", (e.get("error") or {}).get("code") == "CONNECT_DISABLED", e)
        e = session({"space": space, "connect": {"domains": "gumroad.com, com"}})
        r.check("U2 an invalid domain (protocol rules) -> CONNECT_DISABLED naming it",
                (e.get("error") or {}).get("code") == "CONNECT_DISABLED" and "com" in e["error"]["message"], e)
        e = session({"space": space, "connect": {"allDomains": True}})
        sec = (e.get("error") or {}).get("section", {})
        warn = sec.get("warning")
        r.check("U2 all domains without confirmation -> CONNECT_DISABLED with the all-domains warning",
                (e.get("error") or {}).get("code") == "CONNECT_DISABLED" and warn and warn["allDomains"], e)
        cats = sec.get("sensitive") or []
        r.check("U2 all domains offers every sensitive category as an unticked checkbox with its warning",
                [c["category"] for c in cats] == ["google", "microsoft", "apple", "social", "email", "identity", "commerce", "banking"]
                and not any(c["allowed"] for c in cats) and all(c["warning"] for c in cats)
                and cats[3]["label"] == "Redes sociales", cats)
        capture("s018-session-sensitive-categories.png")
        e = session({"space": space, "connect": {"from": {"browser": "chrome", "profile": "Profile 1"}, "domains": ["google.com", "linkedin.com"],
                                                 "allowSensitive": ["google"]}})
        sec = (e.get("error") or {}).get("section", {})
        warn = sec.get("warning")
        r.check("U2 ticking Google without confirmation -> CONNECT_DISABLED with the sign-out warning; Social stays unticked",
                (e.get("error") or {}).get("code") == "CONNECT_DISABLED" and warn and warn["signout"] == ["google.com"]
                and warn["allowed"] == ["google"]
                and [(c["category"], c["allowed"]) for c in sec.get("sensitive", [])] == [("google", True), ("social", False)], e)
        capture("s018-session-google-warning.png")

        # R03: connect -> cookieSessions, page receives the cookies, chip.
        ok = session({"space": space, "connect": {"from": {"browser": "chrome", "profile": "Profile 1"}, "domains": ["app.localhost"]}})
        res = ok.get("result") or {}
        r.check("U3 Conectar imports through the protocol (one session, no values)",
                ok.get("ok") and res["cookies"]["imported"] == 1 and res["cookies"]["warnings"] == []
                and len(res["section"]["sessions"]) == 1 and SECRET_MARK not in json.dumps(ok), ok)
        r.check("U3 the panel chip names the source with its profile name",
                (res.get("section") or {}).get("chip", {}).get("label") == "Chrome · Personal", res.get("section", {}).get("chip"))
        status = app.call("status", {"space": space})
        r.check("U3 status.cookieSessions has the import", len(status.get("cookieSessions", [])) == 1
                and status["cookieSessions"][0]["profile"] == "Profile 1", status.get("cookieSessions"))
        r.check("U3 the page receives the imported cookie", "dom_p" in visit(space), sent())
        activity = app.call("activity", {"space": space, "kinds": ["command"], "limit": 200})["entries"]
        r.check("U3 activity records the import with source ui",
                any(a["method"] == "cookies" and a["source"] == "ui" for a in activity), [(a["method"], a["source"]) for a in activity][-5:])

        ok2 = session({"space": space, "connect": {"from": {"browser": "chrome", "profile": "Default"}, "domains": "app.localhost"}})
        r.check("U4 a second source adds a second session", ok2.get("ok") and len(ok2["result"]["section"]["sessions"]) == 2, ok2)
        view = wait_for(lambda: (lambda v: v if (v.get("sessions") or {}).get(space) else None)(app.stdin("ui.view")["result"]), 5)
        chip = ((view or {}).get("sessions") or {}).get(space) or {}
        r.check("U4 ui.view reports the chip with several sessions",
                chip.get("label") == "2 sesiones" and chip.get("count") == 2 and "Trabajo" in chip.get("tooltip", ""), chip)
        r.check("U4 the page receives both sources' cookies", {"dom_p", "host_t"} <= visit(space), sent())
        session({"space": space, "open": False})
        capture("s018-session-chip.png")

        # R03: disconnect.
        work_id = [s["id"] for s in ok2["result"]["section"]["sessions"] if s["profile"] == "Default"][0]
        off = session({"space": space, "disconnect": work_id})
        r.check("U5 Desconectar clears that import only", off.get("ok") and off["result"]["cookies"]["deleted"] == 1
                and [s["profile"] for s in off["result"]["section"]["sessions"]] == ["Profile 1"], off)
        got = visit(space)
        r.check("U5 the page stops receiving the disconnected cookies", "host_t" not in got and "dom_p" in got, got)

        # Google typed without ticking its category: connects, but its cookies are skipped.
        g = session({"space": space, "connect": {"from": {"browser": "chrome", "profile": "Profile 1"}, "domains": ["google.com"]}})
        res = g.get("result") or {}
        notice = ((res.get("section") or {}).get("notice") or {}).get("text", "")
        r.check("U6 Google domains without the tick: no confirmation, 0 imported, SENSITIVE_SKIPPED and the summary says why",
                g.get("ok") and res["cookies"]["imported"] == 0 and res["cookies"]["sensitiveSkipped"] == {"google": 2}
                and res["section"]["lastWarnings"][0]["code"] == "SENSITIVE_SKIPPED"
                and "Omitidas por ser sitios sensibles: Google 2" in notice, g)
        # Ticked and confirmed Google import: allowed, with the non-blocking warning.
        g = session({"space": space, "connect": {"from": {"browser": "chrome", "profile": "Profile 1"}, "domains": ["google.com"],
                                                 "allowSensitive": ["google"], "confirm": True}})
        warnings = ((g.get("result") or {}).get("cookies") or {}).get("warnings") or [{}]
        r.check("U6 a confirmed Google import runs and returns SOURCE_SIGNOUT_RISK",
                g.get("ok") and warnings[0].get("code") == "SOURCE_SIGNOUT_RISK" and warnings[0].get("domains") == ["google.com"]
                and g["result"]["section"]["lastWarnings"][0]["code"] == "SOURCE_SIGNOUT_RISK", g)
        r.check("U6 the confirmation resets after connecting", g.get("ok") and g["result"]["section"]["form"]["confirmed"] is False, g)
        for s in (g.get("result") or {}).get("section", {}).get("sessions", []):
            session({"space": space, "disconnect": s["id"]})
        final = section(space)
        r.check("U6 without sessions the chip is hidden", final["sessions"] == [] and final["chip"] is None, final)

        # R05: default profile in Preferences.
        d = session({"default": {"browser": "chrome", "profile": "Default"}})
        r.check("U7 Preferences: choosing a profile saves it (setDefault)",
                d.get("ok") and app.call("cookies", {"action": "default"})["saved"] == {"browser": "chrome", "profile": "Default"}, d)
        app.stdin("ui.view", {"prefs": {"open": True}})
        prefs = wait_for(lambda: app.stdin("ui.view")["result"]["prefs"]["open"] or None, 5)
        r.check("U7 the preferences panel opens", prefs, prefs)
        capture("s018-prefs-default-profile.png")
        app.stdin("ui.view", {"prefs": {"open": False}})
        d = session({"default": "auto"})
        r.check("U7 Automático resets the saved default", d.get("ok") and app.call("cookies", {"action": "default"})["saved"] is None, d)

        # Light theme review capture (the section with a connected session and the warning).
        if shots:
            app.stdin("ui.settings", {"theme": "light"})
            session({"space": space, "connect": {"domains": "app.localhost"}})
            session({"space": space, "connect": {"allDomains": True}})
            session({"space": space, "open": True})
            wait_for(lambda: section(space)["open"] or None, 5)
            capture("s018-session-menu-light.png")
            session({"space": space, "open": False})

        # R07: the window kept painting (no command blocks; checked by the task path).
        r.check("U8 the window is still responsive", app.raw("capabilities", timeout=10).get("ok"))
    finally:
        app.stop()

    # Spec 042-C: on a platform where importing is not verified (simulated by the debug
    # build), the section explains why and offers the QA profiles; no form is shown.
    env_off = dict(env, NAUTAZ_TEST_COOKIE_PLATFORM="windows")
    app = App(binary, work, env_off, window=True, monitor=options.monitor)
    try:
        if r.check("C06 window ready (simulated unverified platform)", app.wait_ready()):
            wid = own_window(app.process.pid) if shots else None
            space = app.call("space.create", {"viewport": {"width": 1100, "height": 700}})["space"]
            session({"space": space, "open": True})
            report = wait_for(lambda: (lambda s: s if s["sources"]["loaded"] and s["open"] else None)(section(space)), 20)
            report = report or section(space)
            r.check("C06 the section says import is not verified here and blocks Conectar with the alternative",
                    report["sources"]["importUnavailable"] == "unverified-platform" and not report["connectEnabled"]
                    and "perfil de QA" in (report["blocker"] or ""), report["sources"].get("importUnavailable"))
            e = session({"space": space, "connect": {"domains": "app.localhost"}})
            r.check("C06 connect -> CONNECT_DISABLED, nothing imported",
                    (e.get("error") or {}).get("code") == "CONNECT_DISABLED"
                    and app.call("status", {"space": space}).get("cookieSessions", []) == [], e)
            capture("042c-session-import-unverified-es.png")
            session({"space": space, "open": False})
    finally:
        app.stop()
        fx.close()
        if not options.keep:
            shutil.rmtree(work, ignore_errors=True)
    print(f"\n{r.passed} PASS / {r.failed} FAIL", flush=True)
    return 0 if r.failed == 0 else 1


if __name__ == "__main__":
    raise SystemExit(main())
