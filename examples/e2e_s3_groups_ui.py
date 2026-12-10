#!/usr/bin/env python3
"""Spec 043-A window E2E: review groups in the desktop window (real CEF, local fixture).

  U1  `ui.group {}` reports no groups and the «Grupo responsive» button enabled.
  U2  one press of the button (`ui.group {create:true}`) opens three spaces with the saved
      presets (source ui in their activity) and the mosaic puts the members together even
      with another space opened first.
  U3  the bar toggles: scroll, URL, mode Sincronizado / Independiente (icon + text state),
      checked through the protocol (`group status`).
  U4  «Viewports» settings section: an invalid row is refused, a valid one is saved and the
      next group uses it; «Restablecer» restores the defaults.
  U5  with too many spaces the button is disabled and says how many to close.
  U6  «Desagrupar» dissolves the group and keeps the spaces.
  U7  input on the leader while scroll and URL sync are on: `scrollBy`, `touch` swipe and
      `click` run in the side lane and wait for their probe while the window ticks the group
      sync on the same space; 0 PROBE_FAILED in 60 commands.
  Screenshots (--shots DIR): mosaic with the group and the Viewports section, light ES and
  dark EN.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  DISPLAY=:1 python3 examples/e2e_s3_groups_ui.py $PWD/target/debug/nautaz --shots DIR
"""
import argparse
import http.server
import json
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile
import threading
import time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from e2e_s3_canopy import App, Results, own_window, wait_for  # noqa: E402
from e2e_s3_groups043 import input_while_synced  # noqa: E402

PAGE = """<!doctype html><html lang=es><meta charset=utf-8>
<meta name=viewport content='width=device-width'><title>Catálogo</title>
<style>body{margin:0;font:16px/1.5 sans-serif;color:#172a30}
header{background:#103e48;color:#fff;padding:16px 24px;font-size:22px}
.grid{display:grid;grid-template-columns:repeat(auto-fill,minmax(160px,1fr));gap:16px;padding:24px}
.card{background:#e7eef0;border-radius:8px;height:180px;padding:12px}</style>
<header id=top>Tienda de ejemplo</header>
<section class=grid id=list>__CARDS__</section>"""


def serve():
    class Handler(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            cards = "".join(f"<div class=card id=c{i}>Producto {i}</div>" for i in range(1, 25))
            data = PAGE.replace("__CARDS__", cards).encode()
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        def log_message(self, *_):
            pass

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server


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
    work = pathlib.Path(tempfile.mkdtemp(prefix="nautaz-e2e-043ui-"))
    home = work / "home"
    home.mkdir()
    env = dict(os.environ, LD_LIBRARY_PATH=str(pathlib.Path(binary).parent), HOME=str(home),
               XDG_CONFIG_HOME=str(home / ".config"), XDG_DATA_HOME=str(home / ".local/share"),
               NAUTAZ_ARTIFACTS=str(work / "artifacts"), NAUTAZ_CONFIG_DIR=str(work / "config"),
               NAUTAZ_PROFILE=str(work / "profile"))
    xauth = pathlib.Path(os.environ.get("XAUTHORITY") or pathlib.Path.home() / ".Xauthority")
    if xauth.exists():
        env["XAUTHORITY"] = str(xauth)
    env.pop("NAUTAZ_THEME", None)
    server = serve()
    base = f"http://127.0.0.1:{server.server_address[1]}"
    r = Results()
    app = App(binary, work, env, window=True, monitor=options.monitor)
    wid = None

    def capture(name):
        if shots and wid:
            time.sleep(1.5)
            subprocess.run(["import", "-window", wid, str(shots / name)], check=False)
            print("shot:", shots / name, flush=True)

    def hook(params=None):
        return app.stdin("ui.group", params or {}, timeout=90)

    def section():
        return hook()["result"]["section"]

    try:
        if not r.check("U0 window ready on its own socket", app.wait_ready()):
            print((work / "nautaz.err").read_text()[-3000:])
            return 1
        wid = own_window(app.process.pid) if shots else None
        app.stdin("ui.settings", {"locale": "es", "theme": "light"})
        sec = section()
        r.check("U1 no groups, «Grupo responsive» enabled",
                sec["groups"] == [] and sec["create"]["enabled"] is True, sec)
        loose = app.call("space.create", {"viewport": {"width": 1024, "height": 700}})["space"]
        app.call("navigate", {"space": loose, "url": f"{base}/loose"})
        reply = hook({"create": True})
        res = reply.get("result") or {}
        r.check("U2 one press creates the group from the three presets",
                reply.get("ok") and len(res.get("group", {}).get("members", [])) == 3, reply)
        sec = res.get("section") or section()
        group = sec["groups"][0] if sec["groups"] else {}
        members = [m["space"] for m in group.get("members", [])]
        r.check("U2 labels Móvil · Tableta · Escritorio, leader marked, viewports from the presets",
                [m["label"] for m in group.get("members", [])] == ["Móvil", "Tableta", "Escritorio"]
                and group["members"][0]["leader"] and group["members"][0]["viewport"] == [390, 844]
                and group["members"][2]["viewport"] == [1440, 900], group)
        sources = {(e["method"], e["source"]) for e in app.call(
            "activity", {"space": members[0], "kinds": ["command"], "limit": 50})["entries"]}
        r.check("U2 the members were created by the window (activity source ui)",
                ("space.create", "ui") in sources and ("emulation", "ui") in sources, sources)
        app.call("group", {"action": "navigate", "group": group["id"], "url": f"{base}/shop"})
        for space in members:
            app.call("wait", {"space": space, "condition": {"kind": "load"}, "timeoutMs": 30000}, timeout=40)
        panels = wait_for(lambda: (lambda v: v if len(v) == 4 else None)(
            [p["id"] for p in app.stdin("ui.view")["result"].get("panels", [])]), 10) or []
        # The base order is the engine's (by id); the members must be contiguous, in order.
        start = panels.index(members[0]) if members and members[0] in panels else -1
        r.check("U2 the mosaic keeps the group together, in member order, with the loose space outside",
                start >= 0 and panels[start:start + 3] == members and loose in panels,
                {"panels": panels, "members": members})
        capture("groups-mosaic-light-es.png")

        reply = hook({"sync": {"group": group["id"], "scroll": True}})
        st = app.call("group", {"action": "status", "group": group["id"]})["group"]["sync"]
        r.check("U3 the scroll toggle turns scroll sync on (protocol agrees)",
                reply.get("ok") and st["scroll"] is True and st["navigation"] is False
                and reply["result"]["section"]["groups"][0]["mode"] == "mixed", (reply, st))
        reply = hook({"mode": {"group": group["id"], "synced": True}})
        st = app.call("group", {"action": "status", "group": group["id"]})["group"]["sync"]
        r.check("U3 «Sincronizado» turns both syncs on", st == {"scroll": True, "navigation": True, "mode": "synced"}, st)
        capture("groups-synced-light-es.png")
        reply = hook({"mode": {"group": group["id"], "synced": False}})
        st = app.call("group", {"action": "status", "group": group["id"]})["group"]["sync"]
        r.check("U3 «Independiente» turns both off", st["mode"] == "independent" and not st["scroll"], st)

        # U4: Viewports section.
        app.stdin("ui.view", {"prefs": {"open": True, "section": "viewports"}})
        view = wait_for(lambda: (lambda v: v if v["prefs"]["open"] and v["prefs"]["section"] == "viewports" else None)(
            app.stdin("ui.view")["result"]), 5)
        r.check("U4 the settings modal opens on «Viewports»", view, view and view.get("prefs"))
        capture("groups-viewports-light-es.png")
        bad = hook({"preset": {"id": "mobile", "width": "100", "height": "844", "dpr": "3", "touch": True}})
        r.check("U4 an out-of-range row is refused (INVALID_ARGUMENT, nothing saved)",
                (bad.get("error") or {}).get("code") == "INVALID_ARGUMENT"
                and not (work / "config" / "viewports.json").exists(), bad)
        good = hook({"preset": {"id": "mobile", "width": "412", "height": "915", "dpr": "2,625", "touch": True}})
        presets = {p["id"]: p for p in (good.get("result") or {}).get("presets", [])}
        r.check("U4 a valid row (decimal comma) is saved through the protocol",
                good.get("ok") and presets.get("mobile", {}).get("saved") is True
                and presets["mobile"]["preset"]["dpr"] == 2.625
                and (work / "config" / "viewports.json").exists(), good)
        capture("groups-viewports-saved-light-es.png")
        app.stdin("ui.view", {"prefs": {"open": False}})
        app.call("group", {"action": "dissolve", "group": group["id"], "close": True})
        time.sleep(0.5)
        reply = hook({"create": True})
        group = reply["result"]["section"]["groups"][0]
        r.check("U4 the next group uses the saved mobile preset",
                group["members"][0]["viewport"] == [412, 915], group)
        reset = hook({"resetPresets": True})
        r.check("U4 «Restablecer» restores the defaults and removes the file",
                reset.get("ok") and not (work / "config" / "viewports.json").exists()
                and reset["result"]["presets"][0]["preset"]["width"] == 390, reset)

        # U5: no room.
        extra = [app.call("space.create", {"viewport": {"width": 800, "height": 600}})["space"] for _ in range(2)]
        reply = hook({"create": True})
        sec = section()
        r.check("U5 with 6 spaces open the button is disabled and says to close 1",
                (reply.get("error") or {}).get("code") == "GROUP_NO_ROOM" and sec["create"]["enabled"] is False
                and sec["create"]["closeToFit"] == 1 and "cierra 1" in reply["error"]["message"], reply)
        for space in extra:
            app.call("space.close", {"space": space})

        # Dark EN screenshots.
        app.stdin("ui.settings", {"locale": "en", "theme": "dark"})
        members = [m["space"] for m in group["members"]]
        app.call("group", {"action": "navigate", "group": group["id"], "url": f"{base}/shop"})
        for space in members:
            app.call("wait", {"space": space, "condition": {"kind": "load"}, "timeoutMs": 30000}, timeout=40)
        app.call("group", {"action": "sync", "group": group["id"], "scroll": True})
        sec = section()
        r.check("U3 English labels: Mobile · Tablet · Desktop",
                [m["label"] for m in sec["groups"][0]["members"]] == ["Mobile", "Tablet", "Desktop"], sec["groups"])
        capture("groups-mosaic-dark-en.png")
        app.stdin("ui.view", {"prefs": {"open": True, "section": "viewports"}})
        time.sleep(0.5)
        capture("groups-viewports-dark-en.png")
        app.stdin("ui.view", {"prefs": {"open": False}})

        # U7: side-lane input on the leader while the window syncs the group.
        app.call("group", {"action": "sync", "group": group["id"], "scroll": True, "navigation": True})
        failures = input_while_synced(app, members[0], 60)
        r.check("U7 60 scrollBy/touch/click on the synced leader: 0 PROBE_FAILED", not failures, failures[:5])
        app.call("group", {"action": "sync", "group": group["id"], "scroll": False, "navigation": False})

        # U6: ungroup.
        reply = hook({"dissolve": group["id"]})
        sec = reply.get("result", {}).get("section", {})
        r.check("U6 «Desagrupar» dissolves the group and keeps the spaces",
                reply.get("ok") and sec.get("groups") == [] and len(app.call("space.list")) == 4, reply)
    finally:
        app.stop()
        server.shutdown()
        shutil.rmtree(work, ignore_errors=True)
    print(f"\n{r.passed} PASS / {r.failed} FAIL")
    return 0 if r.failed == 0 else 1


if __name__ == "__main__":
    sys.exit(main())
