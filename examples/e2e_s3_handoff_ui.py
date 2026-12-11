#!/usr/bin/env python3
"""Spec 053 window E2E: handing control to the person (H07, H08, H10 with the window).

Opens the window briefly on the existing display (never Xephyr) with its own `--socket`, an
isolated HOME/XDG/config and a PRIVATE D-Bus session bus (its own `dbus-daemon` plus
`examples/fake_notifications.py` as `org.freedesktop.Notifications`, so no notification
reaches the user's desktop). Local fixtures only. Checks through the socket (the agent,
tagged as Claude Code), `ui.view`, `ui.handoff` and `ui.supervision` (same paths as the
buttons):
  - N01 a named space shows its name (report; header and side list in the screenshots).
  - H07 the strip: the agent's text after «El agente pide:», who asked (mark + name), the
        elapsed time, «Tomar el control» and «Devolver al agente».
  - H02 the agent's click is HANDOFF_PENDING; the agent's `wait handoff` is parked (the
        window keeps answering).
  - H08 one notification while unfocused (fake server), none while focused, none with the
        Settings switch off (saved in desktop.json).
  - H07 take → manual control on, glow off; the person types in a field and follows a
        link; return → manual control off, the wait ends with returnedBy ui, navigated true.
  - H05 the typed value appears nowhere in the exported evidence (timeline, report, files).
  - Activity rows of kind Handoff; withdrawn/cancelled notices that fade.
  - H10 a Gherkin «Cuando una persona "…"» run against the window waits for the person.
Screenshots (`--shots DIR`) in dark/light and es/en; look at them.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  DISPLAY=:1 python3 examples/e2e_s3_handoff_ui.py $PWD/target/debug/nautaz --monitor DP-0 --shots DIR
"""
import argparse
import http.server
import json
import os
import pathlib
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from e2e_s3_canopy import App, Results, own_window, wait_for  # noqa: E402

SECRET = "SECRETO-4821"
REASON = "Resuelve el CAPTCHA y pulsa «Devolver al agente»"
PAGE = """<!doctype html><html lang="es"><meta charset="utf-8"><title>{title}</title>
<body style="margin:0;font:16px sans-serif;background:#f6f7f9"><h1 style="margin:24px">{title}</h1>
<input id="code" aria-label="Código" placeholder="código" oninput="fetch('/typed?n='+this.value.length)" style="position:absolute;left:24px;top:90px;width:260px;height:34px;font-size:16px">
<a id="pay" href="/paid" style="position:absolute;left:24px;top:150px;font-size:20px;display:block;width:200px;height:30px">Ir al pago</a>
"""


TYPED = {"n": 0}


def fixtures():
    class Handler(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            if self.path.startswith("/typed?n="):
                # Only the length leaves the page: the value must never reach the evidence.
                TYPED["n"] = int(self.path.split("=", 1)[1])
                self.send_response(204)
                self.end_headers()
                return
            title = self.path.strip("/").split("?")[0] or "home"
            title = "Checkout" if title == "checkout" else title
            body = PAGE.format(title=title).encode()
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


def tagged(sock, method, params, client, timeout=60):
    request = {"id": "t", "method": method, "params": params, "client": client}
    with socket.socket(socket.AF_UNIX) as s:
        s.settimeout(timeout)
        s.connect(str(sock))
        s.sendall((json.dumps(request) + "\n").encode())
        data = b""
        while not data.endswith(b"\n"):
            chunk = s.recv(65536)
            if not chunk:
                break
            data += chunk
    return json.loads(data)


def background(fn):
    box = {}

    def run():
        try:
            box["value"] = fn()
        except Exception as e:  # noqa: BLE001
            box["value"] = {"error": {"code": "E2E", "message": str(e)}}
        box["at"] = time.time()

    thread = threading.Thread(target=run, daemon=True)
    thread.start()
    return thread, box


def private_bus(work):
    """A private session bus and the fake notification server on it."""
    config = work / "bus.conf"
    config.write_text(
        "<!DOCTYPE busconfig PUBLIC '-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN'"
        " 'http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd'>\n"
        f"<busconfig><type>session</type><listen>unix:dir={work}</listen>"
        "<auth>EXTERNAL</auth><policy context='default'><allow send_destination='*' eavesdrop='true'/>"
        "<allow eavesdrop='true'/><allow own='*'/></policy></busconfig>\n")
    bus = subprocess.Popen(["dbus-daemon", "--config-file", str(config), "--nofork", "--print-address=1"],
                           stdout=subprocess.PIPE, text=True)
    address = bus.stdout.readline().strip()
    log = work / "notifications.jsonl"
    log.touch()
    server = subprocess.Popen([sys.executable, str(pathlib.Path(__file__).resolve().parent / "fake_notifications.py"),
                               str(log)], env=dict(os.environ, DBUS_SESSION_BUS_ADDRESS=address),
                              stdout=subprocess.PIPE, text=True)
    server.stdout.readline()  # "ready"
    return bus, server, address, log


def notified(log):
    return [json.loads(line) for line in log.read_text().splitlines() if line.strip()]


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
    binary = str(pathlib.Path(options.binary).resolve())
    work = pathlib.Path(tempfile.mkdtemp(prefix="nautaz-e2e-053-ui-"))
    home = work / "home"
    home.mkdir()
    bus, notifier, address, log = private_bus(work)
    env = dict(os.environ, LD_LIBRARY_PATH=str(pathlib.Path(binary).parent), HOME=str(home),
               XDG_CONFIG_HOME=str(home / ".config"), XDG_DATA_HOME=str(home / ".local/share"),
               NAUTAZ_ARTIFACTS=str(work / "artifacts"), NAUTAZ_CONFIG_DIR=str(work / "config"),
               DBUS_SESSION_BUS_ADDRESS=address)
    for key in ("NAUTAZ_PROFILE", "NAUTAZ_CLIENT_ID", "NAUTAZ_CLIENT_NAME", "NAUTAZ_QA_PROFILES_DIR"):
        env.pop(key, None)
    server = fixtures()
    base = f"http://127.0.0.1:{server.server_address[1]}"
    r = Results()
    app = App(binary, work, env, window=True, monitor=options.monitor)
    wid = None
    A = {"id": "mcp-a1", "kind": "mcp", "name": "claude-code", "version": "2.1"}

    def capture(name):
        if shots and wid:
            time.sleep(1.2)
            subprocess.run(["import", "-window", wid, str(shots / name)], check=False)
            print("shot:", shots / name, flush=True)

    def view(params=None):
        return app.stdin("ui.view", params or {})["result"]

    def hand(params=None):
        return app.stdin("ui.handoff", params or {})

    def sup(params=None):
        return app.stdin("ui.supervision", params or {})

    def panel(space):
        return (hand()["result"]["panels"] or {}).get(space) or {}

    def settings(theme, locale):
        app.stdin("ui.settings", {"theme": theme, "locale": locale})

    def agent(method, params, timeout=60):
        return tagged(app.sock, method, params, A, timeout)

    try:
        if not r.check("W0 window ready on its own socket", app.wait_ready()):
            return 1
        wid = own_window(app.process.pid) if shots else None
        settings("dark", "es")
        hand({"focus": False})

        # N01: a named space, created by the agent.
        created = agent("space.create", {"name": "checkout-qa", "viewport": {"width": 900, "height": 560}})
        space = (created.get("result") or {}).get("space")
        r.check("N01 the agent creates a named space", created.get("ok") and created["result"].get("name") == "checkout-qa",
                created)
        lease = agent("space.claim", {"space": space, "owner": "agent", "ttlMs": 300000})["result"]["lease"]
        agent("navigate", {"space": space, "url": base + "/checkout", "lease": lease})
        agent("wait", {"space": space, "condition": {"kind": "load"}, "timeoutMs": 10000})
        ev = agent("evidence", {"space": space, "action": "start", "lease": lease})
        r.check("H05 evidence starts on the space", ev.get("ok"), ev)
        named = wait_for(lambda: panel(space).get("name") == "checkout-qa", 8)
        r.check("N01 the window knows the space's name (header and side list)", named, panel(space))

        # H01 + H07 strip
        req = agent("handoff", {"space": space, "reason": REASON, "lease": lease})
        r.check("H01 the agent asks for a person", req.get("ok") and req["result"]["handoff"]["state"] == "requested", req)
        strip = wait_for(lambda: (lambda p: p if (p.get("banner") or {}).get("kind") == "strip" else None)(panel(space)), 8) or {}
        banner = strip.get("banner") or {}
        r.check("H07 the strip shows the agent's text, who asked and both buttons",
                banner.get("reason") == REASON and banner.get("who") == "Claude Code" and banner.get("mark") == "claude"
                and banner.get("canTake") and banner.get("canReturn") and banner.get("state") == "requested", banner)
        v = view()
        prect = next((p["rect"] for p in v["panels"] if p["id"] == space), None)
        srect = (v["handoff"].get(space) or {}).get("banner", {}).get("rect")
        r.check("H07 the strip is drawn inside the panel, below its header",
                prect and srect and srect[0] >= prect[0] and srect[1] > prect[1] + 40
                and srect[0] + srect[2] <= prect[0] + prect[2] + 0.5, (prect, srect))
        capture("053-strip-dark-es.png")

        # H02: the agent cannot act; its wait is parked (the window keeps answering).
        click = agent("click", {"space": space, "x": 60, "y": 160, "lease": lease})
        r.check("H02 the agent's click is HANDOFF_PENDING with the reason",
                (click.get("error") or {}).get("code") == "HANDOFF_PENDING" and "CAPTCHA" in json.dumps(click), click)
        waiter, box = background(lambda: agent("wait", {"space": space, "condition": {"kind": "handoff"},
                                                        "timeoutMs": 600000}, timeout=700))
        time.sleep(0.8)
        t0 = time.time()
        quick = agent("status", {"space": space})
        r.check("H04 the window keeps answering while the agent waits (status < 2 s)",
                quick.get("ok") and time.time() - t0 < 2 and waiter.is_alive(), time.time() - t0)

        # H08 one notification (unfocused), through the fake server on the private bus.
        sent = wait_for(lambda: notified(log), 8) or []
        r.check("H08 one system notification while unfocused, with the name and the reason",
                len(sent) == 1 and sent[0]["app"] == "Nautaz" and "checkout-qa" in sent[0]["body"]
                and "CAPTCHA" in sent[0]["body"] and sent[0]["summary"] == "Un agente pide tu ayuda en Nautaz", sent)
        report = hand()["result"]["notifications"]
        r.check("H08 the window got the server's id back (never blocking the UI)",
                report["sent"] and report["sent"][-1]["result"] == {"ok": 1}, report)

        # H07 take: manual control on, glow off.
        taken = hand({"take": space})
        res = taken.get("result") or {}
        r.check("H07 «Tomar el control» takes it and turns on the manual control",
                taken.get("ok") and res.get("control") == space
                and (res["panels"][space]["banner"] or {}).get("state") == "taken", taken)
        glow_off = wait_for(lambda: (lambda x: x if not x["glow"].get(space, {}).get("controlled") else None)(view()), 4)
        r.check("Spec 054: the glow is off while the person has control",
                glow_off is not None and glow_off["handoff"][space]["glowPaused"], (glow_off or view())["glow"].get(space))
        status = agent("status", {"space": space})["result"]
        r.check("H07 status.handoff says taken by the window",
                status["handoff"]["state"] == "taken" and status["handoff"]["takenBy"]["via"] == "ui", status["handoff"])

        # H05: the person types a value and follows a link, under the agent's lease.
        typed = sup({"input": {"space": space, "click": [150, 107]}})
        time.sleep(0.6)
        sup({"input": {"space": space, "text": SECRET}})
        filled = wait_for(lambda: TYPED["n"] == len(SECRET), 6)
        r.check("H07 the person's input reaches the page under the agent's lease",
                typed.get("ok") and filled and not (sup()["result"].get("controlError")), sup()["result"].get("controlError"))
        capture("053-taken-dark-es.png")
        sup({"input": {"space": space, "click": [60, 160]}})
        moved = wait_for(lambda: agent("status", {"space": space})["result"].get("url", "").endswith("/paid"), 8)
        r.check("H07 the person navigates (link)", moved, agent("status", {"space": space})["result"].get("url"))

        # Return → the wait ends with returnedBy ui and navigated true.
        returned_at = time.time()
        gave = hand({"return": space})
        r.check("H07 «Devolver al agente» returns it and leaves the manual control",
                gave.get("ok") and gave["result"].get("control") is None, gave)
        waiter.join(15)
        waited = box.get("value") or {}
        wres = waited.get("result") or {}
        r.check("H04 the agent's wait ends: returnedBy ui, navigated true, url /paid",
                waited.get("ok") and wres.get("returnedBy", {}).get("via") == "ui" and wres.get("navigated") is True
                and str(wres.get("url", "")).endswith("/paid") and wres.get("durationMs", 0) > 0, waited)
        r.check("H04 promptly after the return", box.get("at", 1e18) - returned_at < 3, box.get("at", 0) - returned_at)
        notice = (panel(space).get("banner") or {})
        r.check("H07 a short notice says control went back", notice.get("kind") == "notice"
                and notice.get("text") == "Control devuelto al agente", notice)
        after = agent("click", {"space": space, "x": 150, "y": 107, "lease": lease})
        r.check("H02 the agent acts again after the return", after.get("ok"), after)

        # Activity rows of kind Handoff.
        view({"select": space, "inspector": {"open": True, "tab": "activity"}})
        rows = wait_for(lambda: [x for x in view()["inspector"]["activityRows"] if x["kind"] == "Handoff"] or None, 8) or []
        r.check("Activity: the inspector draws handoff rows of their own kind, with who, reason and duration",
                any(x["summary"] == "Control devuelto al agente" and "duró" in (x.get("detail") or "")
                    and REASON in (x.get("detail") or "") for x in rows), rows)
        logged = agent("activity", {"space": space, "kinds": ["handoff"]})["result"]["entries"]
        r.check("Activity: requested (agent), taken and returned (window) are logged",
                [e.get("state") for e in logged][-3:] == ["requested", "taken", "returned"]
                and logged[-1].get("via") == "ui" and logged[-3].get("client") == "claude-code", logged[-3:])
        user_rows = [x for x in view()["inspector"]["activityRows"] if x["summary"] in ("type", "click")]
        capture("053-activity-dark-es.png")

        # H05: the typed value is nowhere in the exported evidence.
        exported = agent("evidence", {"space": space, "action": "export", "lease": lease}, timeout=120)
        out = exported.get("result") or {}
        folder = pathlib.Path(out.get("path", "/nonexistent"))
        if not folder.is_dir():
            folder = pathlib.Path(env["NAUTAZ_ARTIFACTS"]) / "evidence"
        leaked = [str(p) for p in folder.rglob("*") if p.is_file() and SECRET.encode() in p.read_bytes()]
        timeline = next(folder.rglob("timeline.json"), None)
        entries = json.loads(timeline.read_text()).get("entries", []) if timeline else []
        ops = [e.get("op") or e.get("kind") for e in entries]
        r.check("H05 the person's actions are in the evidence (type/click) and the handoff events too",
                exported.get("ok") and "type" in ops and "handoff" in ops, (ops[-12:], user_rows))
        r.check("H05 the typed value appears in no exported file", exported.get("ok") and not leaked, leaked)

        # Notices: the agent withdraws; light/en screenshots.
        settings("light", "en")
        agent("handoff", {"space": space, "reason": "Approve the payment of 12 EUR", "lease": lease})
        wait_for(lambda: (panel(space).get("banner") or {}).get("kind") == "strip", 5)
        capture("053-strip-light-en.png")
        r.check("H08 a second request while unfocused notifies once more", wait_for(lambda: len(notified(log)) == 2, 6),
                notified(log))
        agent("handoff", {"space": space, "action": "cancel", "lease": lease})
        notice = wait_for(lambda: (lambda b: b if b.get("kind") == "notice" else None)(panel(space).get("banner") or {}), 4) or {}
        r.check("H06 cancelled: a notice that the agent withdrew", notice.get("text") == "The agent withdrew its request", notice)
        capture("053-notice-light-en.png")
        gone = wait_for(lambda: panel(space).get("banner") is None, 9)
        r.check("H07 the notice fades away", gone, panel(space))

        # H08: focused → no notification; switch off → none (and saved).
        hand({"focus": True})
        agent("handoff", {"space": space, "reason": "Focused", "lease": lease})
        time.sleep(1.5)
        r.check("H08 no notification while the window has the focus", len(notified(log)) == 2, notified(log))
        agent("handoff", {"space": space, "action": "cancel", "lease": lease})
        hand({"focus": False, "notifications": False})
        hand({"notifications": False})
        desktop_json = work / "config" / "desktop.json"
        saved = wait_for(lambda: (lambda d: d if d.get("handoffNotifications") is False else None)(
            json.loads(desktop_json.read_text()) if desktop_json.is_file() else {}), 5)
        r.check("H08 the Settings switch is saved in desktop.json", saved, desktop_json.read_text())
        agent("handoff", {"space": space, "reason": "Switched off", "lease": lease})
        time.sleep(1.5)
        r.check("H08 no notification with the switch off", len(notified(log)) == 2, notified(log))
        agent("handoff", {"space": space, "action": "cancel", "lease": lease})
        hand({"notifications": True, "focus": False})
        view({"prefs": {"open": True, "section": "agents"}})
        time.sleep(0.5)
        found = view({"prefs": {"open": True, "search": "notification"}})["prefs"]["sections"]
        r.check("H08 Settings search finds the switch in «Agentes»", found == ["agents"], found)
        view({"prefs": {"open": True, "search": "", "section": "agents", "reveal": "handoff"}})
        capture("053-settings-light-en.png")
        view({"prefs": {"open": False}})

        # H10: a Gherkin person step against the window waits for the person.
        settings("light", "es")
        feature = work / "persona.feature"
        feature.write_text(
            "# language: es\nCaracterística: pago\n  Escenario: código\n"
            f"    Dado un espacio limpio de 800 por 600\n    Cuando navego a \"{base}/checkout\"\n"
            "    Cuando una persona \"escribe el código del SMS\"\n    Entonces aparece \"Checkout\"\n")
        gh = subprocess.Popen([binary, "gherkin", str(feature), "--socket", str(app.sock),
                               "--json-report", str(work / "g.json")],
                              stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, env=env)

        def gherkin_space():
            for sid, p in hand()["result"]["panels"].items():
                if sid != space and (p.get("banner") or {}).get("kind") == "strip":
                    return sid
            return None

        gspace = wait_for(gherkin_space, 30)
        r.check("H10 the Gherkin person step shows the strip in the window", gspace is not None, hand()["result"]["panels"])
        if gspace:
            gb = panel(gspace)["banner"]
            r.check("H10 the strip names the Gherkin runner and its text",
                    gb.get("reason") == "escribe el código del SMS", gb)
            capture("053-gherkin-light-es.png")
            hand({"take": gspace})
            time.sleep(0.5)
            hand({"return": gspace})
        try:
            out, err = gh.communicate(timeout=60)
        except subprocess.TimeoutExpired:
            gh.kill()
            out, err = gh.communicate()
        r.check("H10 the scenario continues after the person returns control (exit 0)",
                gh.returncode == 0, (gh.returncode, out[-400:], err[-400:]))
    finally:
        app.stop()
        server.shutdown()
        notifier.terminate()
        bus.terminate()
        shutil.rmtree(work, ignore_errors=True)
    print(f"\n{r.passed} passed, {r.failed} failed", flush=True)
    return 0 if r.failed == 0 else 1


if __name__ == "__main__":
    raise SystemExit(main())
