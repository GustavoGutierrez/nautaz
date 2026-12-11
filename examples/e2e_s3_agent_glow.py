#!/usr/bin/env python3
"""Spec 054 window E2E: the agent activity glow, per space (real CEF, desktop build).

Opens the window briefly on the existing display (never Xephyr) with its own `--socket` and an
isolated HOME/XDG/config, a local fixture only, and checks through `ui.view`/`ui.glow`:
  - G1 an agent command (socket) lights only that space; the other space stays dark; it fades
       out 8 s after the agent stops acting.
  - G2 the glow rect is the page area of the panel (inside the panel, below its title and URL
       rows, above its footer) in the mosaic and when the panel is focused (maximized).
  - G3 the person takes the manual control: off at once even while the agent acts.
  - G4 `screenshot` (and, with `ffmpeg`, a `record` frame) is identical with the glow on and off.
  - G5 window pixels: with the glow on, the controlled page changes; the other page and the
       rows around the controlled page do not.
  - G6 runtime config: `ui.glow set` (saved to desktop.json), invalid values fall back with a
       warning, an outside edit of desktop.json applies in ≤ 2 s, disabled = nothing drawn,
       reduced motion = still, organic off = linear.
  - G7 «Ajustes › Actividad del agente» opens.
Screenshots (`--shots DIR`) of the window in dark/light, mosaic and focused; look at them.
`--perf` adds a NAUTAZ_PERF=1 run: glow off vs on (UI-thread cost per frame).

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  DISPLAY=:1 python3 examples/e2e_s3_agent_glow.py $PWD/target/debug/nautaz --shots DIR
"""
import argparse
import hashlib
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

PAGE = """<!doctype html><html lang="en"><meta charset="utf-8"><title>{title}</title>
<body style="margin:0;font:16px sans-serif;background:{bg};color:{fg}">
<h1 style="margin:24px">{title}</h1>
<p style="margin:24px;max-width:640px;line-height:1.5">Nautaz agent glow fixture. The text near
the edges must stay readable while the halo flows around the page. Lorem ipsum dolor sit amet,
consectetur adipiscing elit, sed do eiusmod tempor incididunt ut labore et dolore magna aliqua.</p>
<ul style="margin:24px">{items}</ul>
"""


def fixtures():
    class Handler(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            title = self.path.strip("/").split("?")[0] or "home"
            items = "".join(f"<li>Row {i}: static content for pixel checks</li>" for i in range(14))
            dark = "dark" in self.path
            body = PAGE.format(title=title, items=items, bg="#0f2a30" if dark else "#ffffff",
                               fg="#e7eef0" if dark else "#172a30").encode()
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def log_message(self, *_):
            pass

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server


def window_pixels(wid, path):
    """RGB array of the window (ImageMagick `import`)."""
    import numpy as np
    subprocess.run(["import", "-window", wid, str(path)], check=True)
    raw = subprocess.run(["convert", str(path), "-depth", "8", "rgb:-"], capture_output=True, check=True).stdout
    size = subprocess.run(["identify", "-format", "%w %h", str(path)], capture_output=True, text=True, check=True).stdout
    w, h = map(int, size.split())
    return np.frombuffer(raw, dtype=np.uint8).reshape(h, w, 3)


def png_pixels(path):
    import numpy as np
    raw = subprocess.run(["convert", str(path), "-depth", "8", "rgba:-"], capture_output=True, check=True).stdout
    size = subprocess.run(["identify", "-format", "%w %h", str(path)], capture_output=True, text=True, check=True).stdout
    w, h = map(int, size.split())
    return np.frombuffer(raw, dtype=np.uint8).reshape(h, w, 4)


def changed(a, b, rect):
    """Pixels that differ by more than 8 levels inside rect [x, y, w, h] (window px)."""
    import numpy as np
    x, y, w, h = (int(round(v)) for v in rect)
    x0, y0 = max(x, 0), max(y, 0)
    x1, y1 = min(x + w, a.shape[1]), min(y + h, a.shape[0])
    if x1 <= x0 or y1 <= y0:
        return 0
    da = a[y0:y1, x0:x1].astype(int)
    db = b[y0:y1, x0:x1].astype(int)
    return int((np.abs(da - db).max(axis=2) > 8).sum())


def inside(inner, outer, slack=1.0):
    return (inner[0] >= outer[0] - slack and inner[1] >= outer[1] - slack
            and inner[0] + inner[2] <= outer[0] + outer[2] + slack
            and inner[1] + inner[3] <= outer[1] + outer[3] + slack)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    parser.add_argument("--monitor")
    parser.add_argument("--shots")
    parser.add_argument("--perf", action="store_true")
    options = parser.parse_args()
    if not os.environ.get("DISPLAY"):
        raise SystemExit("needs DISPLAY (the window opens briefly on the existing display)")
    shots = pathlib.Path(options.shots) if options.shots else None
    if shots:
        shots.mkdir(parents=True, exist_ok=True)
    binary = str(pathlib.Path(options.binary).resolve())
    work = pathlib.Path(tempfile.mkdtemp(prefix="nautaz-e2e-054-"))
    home = work / "home"
    home.mkdir()
    config_dir = work / "config"
    env = dict(os.environ, LD_LIBRARY_PATH=str(pathlib.Path(binary).parent), HOME=str(home),
               XDG_CONFIG_HOME=str(home / ".config"), XDG_DATA_HOME=str(home / ".local/share"),
               NAUTAZ_ARTIFACTS=str(work / "artifacts"), NAUTAZ_CONFIG_DIR=str(config_dir),
               NAUTAZ_REDUCED_MOTION="0")
    for key in ("NAUTAZ_PROFILE", "NAUTAZ_CLIENT_ID", "NAUTAZ_CLIENT_NAME", "NAUTAZ_THEME"):
        env.pop(key, None)
    if options.perf:
        env["NAUTAZ_PERF"] = "1"
        env["NAUTAZ_PERF_WINDOW_MS"] = "3000"
    server = fixtures()
    base = f"http://127.0.0.1:{server.server_address[1]}"
    r = Results()
    app = App(binary, work, env, window=True, monitor=options.monitor)
    wid = None

    def capture(name):
        if shots and wid:
            time.sleep(0.6)
            subprocess.run(["import", "-window", wid, str(shots / name)], check=False)
            print("shot:", shots / name, flush=True)

    def view(params=None):
        return app.stdin("ui.view", params or {})["result"]

    def glow(params=None):
        reply = app.stdin("ui.glow", params or {})
        assert reply.get("ok"), reply
        return reply["result"]

    def poke(space):
        """A harmless agent mutation (the default dialog policy) over the socket."""
        app.call("policy", {"space": space, "dialogs": "manual"})

    def panel_rect(v, space):
        return next((p["rect"] for p in v["panels"] if p["id"] == space), None)

    try:
        if not r.check("W0 window ready on its own socket", app.wait_ready()):
            return 1
        wid = own_window(app.process.pid)
        app.stdin("ui.settings", {"theme": "dark", "locale": "es"})
        report = glow()
        r.check("W0 renderer is the wgpu callback", report["renderer"] == "wgpu", report["renderer"])
        r.check("W0 default config is the documented schema",
                report["config"]["colors"]["primary"] == "#236F7A" and report["config"]["glow"]["spread"] == 100
                and report["config"]["dot_matrix"]["spacing"] == 6 and report["config"]["animation"]["fade_out_ms"] == 700,
                report["config"])
        s1 = app.call("space.create", {"viewport": {"width": 1000, "height": 640}})["space"]
        s2 = app.call("space.create", {"viewport": {"width": 1000, "height": 640}})["space"]
        app.call("navigate", {"space": s1, "url": base + "/agente"})
        app.call("navigate", {"space": s2, "url": base + "/otro"})
        app.call("wait", {"space": s1, "condition": {"kind": "load"}, "timeoutMs": 10000})
        app.call("wait", {"space": s2, "condition": {"kind": "load"}, "timeoutMs": 10000})

        # G1: both were just changed by the agent; then both let go (8 s) and fade out.
        v = wait_for(lambda: (lambda x: x if x["glow"].get(s1, {}).get("level", 0) >= 0.999 else None)(view()), 5) or view()
        r.check("G1 a space the agent just changed glows (level 1 after the fade in)",
                v["glow"][s1]["controlled"] and v["glow"][s1]["drawn"], v["glow"].get(s1))
        fading = wait_for(lambda: (lambda x: x if not x["glow"][s1]["controlled"] else None)(view()), 12)
        r.check("G1 it lets go ~8 s after the agent's last change", fading is not None, view()["glow"].get(s1))
        lvl = fading["glow"][s1]["level"] if fading else None
        r.check("G1 and fades out instead of vanishing", lvl is not None and 0 < lvl < 1, lvl)
        off = wait_for(lambda: (lambda x: x if x["glow"][s1]["level"] == 0 and x["glow"][s2]["level"] == 0 else None)(view()), 3)
        r.check("G1 after the fade nothing is drawn", off is not None and not off["glow"][s1]["drawn"], (off or view())["glow"])
        frames_idle = glow()["framesDrawn"]
        time.sleep(1.0)
        r.check("G9 no glow work while no agent acts (framesDrawn constant)", glow()["framesDrawn"] == frames_idle)

        # Only the space the agent acts on.
        poke(s1)
        v = wait_for(lambda: (lambda x: x if x["glow"][s1]["level"] >= 0.999 else None)(view()), 5) or view()
        r.check("G1 only the space the agent acts on glows", v["glow"][s1]["drawn"] and not v["glow"][s2]["controlled"]
                and not v["glow"][s2]["drawn"], v["glow"])
        # G2: geometry in the mosaic.
        g, p = v["glow"][s1]["rect"], panel_rect(v, s1)
        r.check("G2 the glow is inside its panel", g and p and inside(g, p), (g, p))
        r.check("G2 below the title and URL rows, above the footer (page area only)",
                g and p and g[1] >= p[1] + 50 and g[1] + g[3] <= p[1] + p[3] - 20, (g, p))
        capture("054-mosaic-dark.png")
        # G15: the white page under the glowing space is measured as light.
        tone = wait_for(lambda: (lambda x: x["glow"][s1] if x["glow"][s1].get("pageLuma") is not None
                                 else None)(view()), 3) or {}
        r.check("G15 a white page is measured as light (dots and crests switch to the darker colors)",
                tone.get("pageLight") is True and tone.get("pageLuma", 0) > 0.8, tone)
        r.check("G15 a space that does not glow is not measured", view()["glow"][s2].get("pageLuma") is None,
                view()["glow"][s2])

        # G5: window pixels with the glow on vs off (forced, same page).
        if wid:
            glow({"force": {"space": s1, "on": True}})
            time.sleep(1.2)
            v = view()
            g, g2, p1 = v["glow"][s1]["rect"], panel_rect(v, s2), panel_rect(v, s1)
            on = window_pixels(wid, work / "on.png")
            glow({"force": {"space": s1, "on": False}})
            time.sleep(1.5)
            off = window_pixels(wid, work / "off.png")
            page2 = [g2[0] + 4, g2[1] + 60, g2[2] - 8, g2[3] - 90]
            in_page = changed(on, off, g)
            r.check("G5 the controlled page shows the glow (many changed pixels)", in_page > 2000, in_page)
            r.check("G5 the other space's page is untouched", changed(on, off, page2) == 0, changed(on, off, page2))
            # A band in the URL row just above the page and the panel sides just outside it.
            above = [g[0], g[1] - 12, g[2], 8]
            left = [p1[0] - 6, g[1], 5, g[3]]
            r.check("G5 nothing over the panel's own rows or outside the panel",
                    changed(on, off, above) == 0 and changed(on, off, left) == 0,
                    (changed(on, off, above), changed(on, off, left)))
            edge = [g[0], g[1], g[2], 6]
            center = [g[0] + g[2] / 2 - 40, g[1] + g[3] / 2 - 40, 80, 80]
            import numpy as np
            def mean_delta(rect):
                x, y, w, h = (int(round(v)) for v in rect)
                return float(np.abs(on[y:y + h, x:x + w].astype(int) - off[y:y + h, x:x + w].astype(int)).mean())
            r.check("G5 perimetral: the edge changes much more than the center (web stays readable)",
                    mean_delta(edge) > 4 * max(mean_delta(center), 0.5), (mean_delta(edge), mean_delta(center)))
            glow({"force": {"space": s1, "on": None}})

        # G4: screenshot identical with the glow on and off.
        glow({"force": {"space": s1, "on": True}})
        time.sleep(1.0)
        shot_on = app.call("screenshot", {"space": s1})["path"]
        r.check("G4 glow drawn while the screenshot is taken", view()["glow"][s1]["drawn"])
        glow({"force": {"space": s1, "on": False}})
        time.sleep(1.2)
        shot_off = app.call("screenshot", {"space": s1})["path"]
        same = (png_pixels(shot_on) == png_pixels(shot_off)).all()
        r.check("G4 `screenshot` is pixel-identical with the glow on and off", bool(same),
                (hashlib.sha256(pathlib.Path(shot_on).read_bytes()).hexdigest()[:12],
                 hashlib.sha256(pathlib.Path(shot_off).read_bytes()).hexdigest()[:12]))
        if shutil.which("ffmpeg"):
            frames = []
            for state in (True, False):
                glow({"force": {"space": s1, "on": state}})
                time.sleep(1.0)
                app.call("record", {"space": s1, "action": "start", "fps": 10, "cursor": False, "actions": False})
                time.sleep(1.5)
                stop = app.call("record", {"space": s1, "action": "stop", "tailMs": 0})["recording"]
                png = work / f"rec-{state}.png"
                subprocess.run(["ffmpeg", "-loglevel", "error", "-y", "-i", stop["path"], "-frames:v", "1", str(png)], check=True)
                frames.append(png_pixels(png).astype(int))
            import numpy as np
            delta = float(np.abs(frames[0] - frames[1]).mean())
            r.check("G4 a `record` frame is the same with the glow on and off (codec noise only)", delta < 1.0, delta)
        else:
            print("GAP G4 record: ffmpeg not installed")
        glow({"force": {"space": s1, "on": None}})

        # G3: manual control takes it back at once, even while the agent acts.
        poke(s1)
        app.stdin("ui.supervision", {"control": {"space": s1, "on": True}})
        poke(s1)
        v = view()
        r.check("G3 the manual control turns it off at once", not v["glow"][s1]["controlled"], v["glow"][s1])
        app.stdin("ui.supervision", {"control": {"space": s1, "on": False}})

        # G2: focused panel (maximized) — the glow takes the bigger page area; s2 hidden.
        poke(s1)
        mosaic = wait_for(lambda: (lambda x: x if x["glow"].get(s1, {}).get("drawn") else None)(view()), 5) or view()
        g_mosaic = mosaic["glow"][s1]["rect"]
        app.call("layout", {"action": "maximize", "space": s1})
        v = wait_for(lambda: (lambda x: x if x["glow"].get(s1, {}).get("level", 0) >= 0.999
                              else None)(view()), 5) or view()
        g, p, scale = v["glow"][s1]["rect"], panel_rect(v, s1), v["scales"].get(s1)
        r.check("G2 focused: the glow is the page area at the panel's scale (letterboxed page, not the panel)",
                g and p and scale and inside(g, p) and abs(g[2] - 1000 * scale) <= 2 and abs(g[3] - 640 * scale) <= 2,
                (g, p, scale))
        r.check("G2 focused: it grows with the page (bigger than in the mosaic)",
                g and g_mosaic and g[2] > g_mosaic[2], (g, g_mosaic))
        r.check("G2 focused: the other space draws nothing", not v["glow"].get(s2, {}).get("drawn"), v["glow"].get(s2))
        capture("054-focused-dark.png")
        app.stdin("ui.settings", {"theme": "light"})
        poke(s1)
        capture("054-focused-light.png")
        app.call("layout", {"action": "restore"})
        poke(s1)
        capture("054-mosaic-light.png")
        app.stdin("ui.settings", {"theme": "dark"})
        # A dark page, like the reference: the dot matrix and the halo over a dark surface.
        app.call("layout", {"action": "maximize", "space": s1})
        app.call("navigate", {"space": s1, "url": base + "/agente-dark"})
        app.call("wait", {"space": s1, "condition": {"kind": "load"}, "timeoutMs": 10000})
        poke(s1)
        tone = wait_for(lambda: (lambda x: x["glow"][s1] if x["glow"][s1].get("pageLight") is False
                                 else None)(view()), 3) or view()["glow"][s1]
        r.check("G15 a dark page is measured as dark (the light dots and crests stay)",
                tone.get("pageLight") is False and (tone.get("pageLuma") or 1) < 0.3, tone)
        capture("054-focused-dark-page.png")
        # Back to the white page, focused: the darker dots must show on white.
        app.call("navigate", {"space": s1, "url": base + "/agente"})
        app.call("wait", {"space": s1, "condition": {"kind": "load"}, "timeoutMs": 10000})
        poke(s1)
        # Fully faded in and measured as light (`capture` is a no-op without --shots).
        wait_for(lambda: (lambda p: p.get("pageLight") is True and p.get("level", 0) >= 0.999)(view()["glow"][s1]), 5)
        time.sleep(0.3)
        capture("054-focused-white-page.png")
        if wid:
            # The dot grid shows on white: inside the page, away from the halo, many pixels
            # are no longer pure white (the dots), yet the center stays mostly white.
            g = view()["glow"][s1]["rect"]
            img = window_pixels(wid, work / "white.png")
            cx, cy = int(g[0] + g[2] * 0.6), int(g[1] + g[3] * 0.75)
            patch_px = img[cy - 20:cy + 20, cx - 40:cx + 40].reshape(-1, 3).astype(int)
            tinted = int(((255 - patch_px).max(axis=1) > 12).sum())
            r.check("G15 on a white page the dots are visible (darker dots in a clean area)",
                    tinted >= 0.02 * len(patch_px) and tinted <= 0.5 * len(patch_px),
                    (tinted, len(patch_px)))
        app.call("layout", {"action": "restore"})

        # G6: runtime configuration.
        res = glow({"set": {"glow": {"intensity": 0.4}, "colors": {"secondary": "#A0D8E0"}}})
        def saved_glow():
            try:
                return json.loads((config_dir / "desktop.json").read_text()).get("agent_activity_glow")
            except (OSError, ValueError):
                return None
        saved = {"agent_activity_glow": wait_for(saved_glow, 3) or {"glow": {}, "colors": {}}}
        r.check("G6 `ui.glow set` applies and is saved to desktop.json",
                res["config"]["glow"]["intensity"] == 0.4
                and saved["agent_activity_glow"]["glow"]["intensity"] == 0.4
                and saved["agent_activity_glow"]["colors"]["secondary"] == "#A0D8E0", saved.get("agent_activity_glow"))
        res = glow({"set": {"glow": {"spread": 9999}, "colors": {"dots": "blue"}}})
        r.check("G6 invalid values fall back to the default with a warning",
                res["config"]["glow"]["spread"] == 100 and res["config"]["colors"]["dots"] == "#E7EEF0"
                and len(res["applyWarnings"]) == 2, res["applyWarnings"])
        res = glow({"set": {"animation": {"organic_motion": False}}})
        poke(s1)
        r.check("G6 organic_motion false = linear flow", wait_for(lambda: glow()["motion"] == "linear", 3), glow()["motion"])
        glow({"reducedMotion": True})
        poke(s1)
        r.check("G6 reduced motion = still halo", wait_for(lambda: glow()["motion"] == "still", 3), glow()["motion"])
        glow({"reducedMotion": None, "reset": True})
        # Outside edit of the file (as a person would): disable it.
        text = json.loads((config_dir / "desktop.json").read_text())
        text["agent_activity_glow"] = {"enabled": False}
        time.sleep(1.6)
        (config_dir / "desktop.json").write_text(json.dumps(text))
        edited = wait_for(lambda: (lambda x: x if x["config"]["enabled"] is False else None)(glow()), 4)
        r.check("G6 an edit of desktop.json applies without restarting (≤ 2 s)", edited is not None, glow()["config"])
        poke(s1)
        time.sleep(0.5)
        v = view()
        r.check("G6 disabled: nothing is drawn even while the agent acts",
                not v["glow"][s1]["drawn"] and not v["glow"][s1]["controlled"], v["glow"][s1])
        glow({"reset": True})

        # G7: the settings section.
        v = view({"prefs": {"open": True, "section": "agentActivity"}})
        r.check("G7 «Ajustes › Actividad del agente» opens", view()["prefs"]["section"] == "agentActivity", view()["prefs"])
        capture("054-settings-dark-es.png")
        app.stdin("ui.settings", {"theme": "light", "locale": "en"})
        capture("054-settings-light-en.png")
        view({"prefs": {"open": False}})

        if options.perf:
            # Off: no agent activity for > 9 s; on: glow forced on both spaces.
            glow({"force": {"space": s1, "on": None}})
            time.sleep(10)
            mark = (work / "nautaz.err").stat().st_size
            time.sleep(7)
            idle = (work / "nautaz.err").read_bytes()[mark:]
            glow({"force": {"space": s1, "on": True}})
            glow({"force": {"space": s2, "on": True}})
            time.sleep(1.5)
            mark = (work / "nautaz.err").stat().st_size
            time.sleep(7)
            busy = (work / "nautaz.err").read_bytes()[mark:]

            def lines(blob):
                out = []
                for line in blob.decode(errors="replace").splitlines():
                    if line.startswith("{") and '"perf":"desktop"' in line.replace(" ", ""):
                        out.append(json.loads(line))
                return out
            for name, blob in (("off", idle), ("on (2 spaces)", busy)):
                for p in lines(blob):
                    print(f"PERF {name}: fps={p['fps']} updateMs={p['updateMs']} glowMs={p['glowMs']} "
                          f"glowFrames={p['glowFrames']} cpuPct={p['cpuPct']} intervalMs={p['intervalMs']}", flush=True)
    finally:
        app.stop()
        server.shutdown()
    print(f"\n{r.passed} passed, {r.failed} failed")
    return 0 if r.failed == 0 else 1


if __name__ == "__main__":
    sys.exit(main())
