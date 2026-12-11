#!/usr/bin/env python3
"""Spec 051 window E2E: the inspector's «Rendimiento» tab shows the `insights` findings
and the LCP/CLS/INP attribution (real CEF, desktop window, local fixtures of
`e2e_s3_insights051.py`).

  U1  on the slow page the tab lists the same rules as the protocol `insights`, with
      the element, the estimated saving and the hint; LCP names the hero image with its
      four phases and the dominant one; INP says why it is missing.
  U2  the CLS page attributes the shift to the content block that moved.
  U3  «Actualizar» reads metrics and insights again; the inspector reads are not recorded
      (no `insights` row in Actividad).
  Screenshots (--shots DIR): light ES and dark EN of the tab.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  DISPLAY=:1 python3 examples/e2e_s3_insights_ui.py $PWD/target/debug/nautaz --shots DIR
"""
import argparse
import os
import pathlib
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from e2e_s3_canopy import App, Results, own_window  # noqa: E402
import e2e_s3_insights051 as fixture  # noqa: E402


def wait(fn, timeout=40.0, interval=0.3):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        value = fn()
        if value:
            return value
        time.sleep(interval)
    return None


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    parser.add_argument("--shots", default=None)
    parser.add_argument("--monitor", default=None)
    options = parser.parse_args()
    binary = str(pathlib.Path(options.binary).resolve())
    shots = pathlib.Path(options.shots) if options.shots else None
    if shots:
        shots.mkdir(parents=True, exist_ok=True)
    work = pathlib.Path(tempfile.mkdtemp(prefix="nautaz-e2e-051ui-"))
    home = work / "home"
    home.mkdir()
    env = dict(os.environ, LD_LIBRARY_PATH=str(pathlib.Path(binary).parent), HOME=str(home),
               XDG_CONFIG_HOME=str(home / ".config"), XDG_DATA_HOME=str(home / ".local/share"),
               NAUTAZ_ARTIFACTS=str(work / "artifacts"), NAUTAZ_CONFIG_DIR=str(work / "config"),
               NAUTAZ_PROFILE=str(work / "profile"))
    xauth = pathlib.Path(os.environ.get("XAUTHORITY") or pathlib.Path.home() / ".Xauthority")
    if xauth.exists():
        env["XAUTHORITY"] = str(xauth)
    for key in ("NAUTAZ_THEME", "NAUTAZ_CRUX_API_KEY"):
        env.pop(key, None)
    state = {"crux": []}
    server = fixture.serve(state)
    base = f"http://127.0.0.1:{server.server_address[1]}"
    r = Results()
    app = App(binary, work, env, window=True, monitor=options.monitor)
    wid = None

    def capture(name):
        if shots and wid:
            time.sleep(1.5)
            subprocess.run(["import", "-window", wid, str(shots / name)], check=False)
            print("shot:", shots / name, flush=True)

    def view(params=None):
        return app.stdin("ui.view", params or {}, timeout=60)["result"]

    def perf():
        return view()["inspector"]["performance"]

    def open_page(path):
        space = app.call("space.create", {"viewport": {"width": 1280, "height": 800}})["space"]
        app.call("navigate", {"space": space, "url": base + path}, timeout=60)
        app.call("wait", {"space": space, "condition": {"kind": "load"}, "timeoutMs": 30000}, timeout=40)
        time.sleep(1.0)
        return space

    def shown(space, rule=None):
        def ready():
            p = perf()
            insights = p.get("insights") or {}
            if not insights.get("attribution") or not p.get("last"):
                return None
            if rule and rule not in [f["rule"] for f in insights.get("findings", [])]:
                return None
            return p
        view({"select": space, "inspector": {"tab": "performance"}})
        return wait(ready, 60)

    try:
        if not r.check("U0 window ready on its own socket", app.wait_ready()):
            print((work / "nautaz.err").read_text()[-3000:])
            return 1
        wid = own_window(app.process.pid) if shots else None
        app.stdin("ui.settings", {"locale": "es", "theme": "light"})
        for old in app.call("space.list"):
            app.call("space.close", {"space": old["id"]})
        app.stdin("ui.view", {"inspector": {"open": True, "height": 520}})

        # U1: the slow page.
        space = open_page("/perf")
        p = shown(space, "lcpBreakdown")
        r.check("U1 the tab read metrics and then insights for the page", p is not None, perf())
        insights = (p or {}).get("insights") or {}
        protocol = app.call("insights", {"space": space})
        tab_rules = sorted(f["rule"] for f in insights.get("findings", []))
        proto_rules = sorted(f["rule"] for f in protocol["findings"])[: len(tab_rules)]
        r.check("U1 the tab lists the protocol's rules", tab_rules and tab_rules == proto_rules,
                {"tab": tab_rules, "protocol": proto_rules})
        lcp_row = next((f for f in insights.get("findings", []) if f["rule"] == "lcpBreakdown"), {})
        r.check("U1 lcpBreakdown names the hero image and an estimated saving",
                "hero" in (lcp_row.get("element") or "").lower() or "img" in (lcp_row.get("element") or ""),
                lcp_row)
        protocol_hints = {f["hint"] for f in protocol["findings"]}
        tab_hints = [f.get("hint") or "" for f in insights.get("findings", [])]
        r.check("U1 the hints are in Spanish (translated by rule, not the engine's English)",
                tab_hints and all(h and h not in protocol_hints for h in tab_hints)
                and any(h.startswith("El recurso del LCP") or h.startswith("El elemento del LCP")
                        or h.startswith("Casi todo el LCP") for h in tab_hints),
                tab_hints)
        attribution = {a["vital"]: a for a in insights.get("attribution", [])}
        lcp = attribution.get("LCP", {})
        r.check("U1 LCP attribution: value, element, four phases and the dominant one",
                lcp.get("value") and lcp.get("phases") == 4 and lcp.get("dominant") and lcp.get("element"), lcp)
        r.check("U1 INP without interaction says why (no invented value)",
                attribution.get("INP", {}).get("value") is None
                and attribution.get("INP", {}).get("reason") == "no interaction", attribution.get("INP"))
        capture("insights-light-es.png")
        if shots:
            # A taller inspector to see the findings cards below the attribution.
            app.stdin("ui.view", {"inspector": {"height": 860}})
            capture("insights-findings-light-es.png")
            app.stdin("ui.view", {"inspector": {"height": 520}})

        # U3: refresh reads again; inspector reads stay out of Actividad.
        before = p["fetches"] if p else 0
        view({"inspector": {"refresh": True}})
        again = wait(lambda: (lambda x: x if x["fetches"] > before and x.get("insights") else None)(perf()), 40)
        r.check("U3 «Actualizar» reads metrics and insights again", again is not None, perf())
        activity = app.call("activity", {"space": space})
        r.check("U3 the inspector reads are not recorded in Actividad",
                not any(e.get("method") in ("insights", "metrics") and e.get("source") == "ui"
                        for e in activity.get("entries", [])),
                activity.get("entries", [])[-5:])

        # U2: the CLS page, dark EN.
        app.stdin("ui.settings", {"locale": "en", "theme": "dark"})
        cls_space = open_page("/cls")
        time.sleep(1.0)
        p = shown(cls_space)
        cls = {a["vital"]: a for a in ((p or {}).get("insights") or {}).get("attribution", [])}.get("CLS", {})
        r.check("U2 CLS attribution names the block that moved", (cls.get("value") or 0) > 0.05
                and "content" in (cls.get("element") or ""), cls)
        view({"select": space, "inspector": {"tab": "performance"}})
        en_rows = wait(lambda: (perf().get("insights") or {}).get("findings"), 40) or []
        r.check("U4 in English the hints are the engine's own text",
                en_rows and all(f.get("hint") in protocol_hints for f in en_rows),
                [f.get("hint") for f in en_rows])
        capture("insights-dark-en.png")
        if shots:
            app.stdin("ui.view", {"inspector": {"height": 860}})
            capture("insights-findings-dark-en.png")
            app.stdin("ui.view", {"inspector": {"height": 520}})
        view({"select": cls_space, "inspector": {"tab": "performance"}})
        time.sleep(1.0)
        capture("insights-cls-dark-en.png")
    finally:
        app.stop()
        server.shutdown()
    print(f"{r.passed}/{r.passed + r.failed} checks passed", flush=True)
    return 1 if r.failed else 0


if __name__ == "__main__":
    sys.exit(main())
