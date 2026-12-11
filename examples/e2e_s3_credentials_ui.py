#!/usr/bin/env python3
"""Spec 052 phase C window E2E: the «Credenciales» settings section, the space menu's
credentials toggle, the panel chip «Sesión: <name>» and the sign-in row of «Actividad»
(real CEF, desktop build).

Opens the window briefly on the existing display (never Xephyr) with its own `--socket`,
an isolated HOME/XDG/config and the debug-only test keyring (`NAUTAZ_TEST_STATE_KEYRING`;
the user's Secret Service is never touched), a local fixture only, and checks through
`ui.view` and the `ui.credentials` hook (same paths as the buttons):
  - U1 empty section; U2 add (masked password and TOTP, sealed file without values, the
       CLI sees it); U3 invalid input explained, nothing saved;
  - U4 edit: secrets start empty, the stored password stays (the later login proves it),
       remove the TOTP, add an origin;
  - U5 delete asks first, then removes;
  - U6 the space menu allows credentials (`policy` as the person, `source:"ui"`);
  - U7 `login` over the socket: chip «Sesión: staging-admin» and a «Inicio de sesión» row
       in Actividad;
  - U8 vault key gone: CREDENTIALS_UNAVAILABLE with its reason;
  - U9 no password, TOTP secret nor username in any hook/view reply or the window log.
Screenshots (`--shots DIR`) in dark/es and light/en; look at them.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  DISPLAY=:1 python3 examples/e2e_s3_credentials_ui.py $PWD/target/debug/nautaz --monitor DP-0 --shots DIR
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
import urllib.parse

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from e2e_s3_canopy import App, Results, own_window, wait_for  # noqa: E402

USER = "ana.qa-7731@example.test"
PASSWORD = "Ui-Pa55w0rd-8842"
TOTP_SECRET = "JBSWY3DPEHPK3PXPJBSWY3DP"
SECRETS = [PASSWORD, TOTP_SECRET, USER]

LOGIN = """<!doctype html><html lang="en"><meta charset="utf-8"><title>Sign in</title>
<body style="margin:0;font:16px sans-serif;background:#f6f7f9"><h1 style="margin:24px">Staging</h1>%s
<form method="post" action="/session" style="margin:24px;display:grid;gap:8px;width:280px">
<label>Email <input type="email" name="email" autocomplete="username"></label>
<label>Password <input type="password" name="password" autocomplete="current-password"></label>
<button type="submit">Sign in</button></form>"""
HOME = """<!doctype html><html lang="en"><meta charset="utf-8"><title>Dashboard</title>
<body style="margin:0;font:16px sans-serif;background:#f6f7f9"><h1 style="margin:24px">Welcome back</h1>"""


def fixtures():
    class Handler(http.server.BaseHTTPRequestHandler):
        def send(self, status, body, location=None):
            data = body.encode()
            self.send_response(status)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            if location:
                self.send_header("Location", location)
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        def do_GET(self):
            self.send(200, HOME if self.path.startswith("/home") else LOGIN % "")

        def do_POST(self):
            length = int(self.headers.get("Content-Length") or 0)
            form = dict(urllib.parse.parse_qsl(self.rfile.read(length).decode()))
            if form.get("email") == USER and form.get("password") == PASSWORD:
                self.send(303, "", "/home")
            else:
                self.send(200, LOGIN % '<div role="alert" style="margin:24px">Wrong email or password.</div>')

        def log_message(self, *_):
            pass

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server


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
    work = pathlib.Path(tempfile.mkdtemp(prefix="nautaz-e2e-052-ui-"))
    home = work / "home"
    home.mkdir()
    config = work / "config"
    keyring = work / "test-keyring"
    env = dict(os.environ, LD_LIBRARY_PATH=str(pathlib.Path(binary).parent), HOME=str(home),
               XDG_CONFIG_HOME=str(home / ".config"), XDG_DATA_HOME=str(home / ".local/share"),
               NAUTAZ_ARTIFACTS=str(work / "artifacts"), NAUTAZ_CONFIG_DIR=str(config),
               NAUTAZ_TEST_STATE_KEYRING=str(keyring))
    for key in ("NAUTAZ_PROFILE", "NAUTAZ_CLIENT_ID", "NAUTAZ_CLIENT_NAME", "NAUTAZ_QA_PROFILES_DIR",
                "NAUTAZ_E2E_REAL_KEYRING"):
        env.pop(key, None)
    server = fixtures()
    base = f"http://127.0.0.1:{server.server_address[1]}"
    r = Results()
    app = App(binary, work, env, window=True, monitor=options.monitor)
    wid = None
    replies = []

    def capture(name):
        if shots and wid:
            time.sleep(1.2)
            subprocess.run(["import", "-window", wid, str(shots / name)], check=False)
            print("shot:", shots / name, flush=True)

    def view(params=None):
        reply = app.stdin("ui.view", params or {})
        replies.append(json.dumps(reply))
        return reply["result"]

    def cred(params=None):
        reply = app.stdin("ui.credentials", params or {})
        replies.append(json.dumps(reply))
        return reply

    def settled():
        done = wait_for(lambda: (lambda x: x if x["result"]["busy"] is None else None)(cred()), 20)
        return (done or cred())["result"]

    def cli(*args, stdin=None):
        done = subprocess.run([binary, *args], capture_output=True, text=True, env=env, timeout=60,
                              input=stdin)
        replies.append(done.stdout + done.stderr)
        return done

    def call(method, params):
        out = cli("cli", method, json.dumps(params), "--socket", str(app.sock)).stdout
        return json.loads(out.strip().splitlines()[-1])

    def settings(theme, locale):
        app.stdin("ui.settings", {"theme": theme, "locale": locale})

    try:
        if not r.check("U0 window ready on its own socket", app.wait_ready()):
            return 1
        wid = own_window(app.process.pid) if shots else None
        settings("dark", "es")
        space = call("space.create", {"viewport": {"width": 900, "height": 560}})["result"]["space"]
        call("navigate", {"space": space, "url": base + "/login"})

        # ---------- U1 empty section ----------
        cred({"open": True})
        state = settled()
        v = view()
        r.check("U1 Settings opens on «Credenciales»", v["prefs"]["open"] and v["prefs"]["section"] == "credentials",
                v["prefs"])
        r.check("U1 empty vault: no rows, no error", state["rows"] == [] and not state["unavailable"]
                and not state["error"], state)
        capture("052-credentials-empty-dark-es.png")

        # ---------- U2 add ----------
        cred({"add": True})
        cred({"set": {"name": "staging-admin", "origins": [base], "username": USER, "password": PASSWORD,
                      "totp": TOTP_SECRET, "note": "Cuenta de QA de staging"}})
        form = cred()["result"]["form"]
        r.check("U2 form reports only which fields hold something",
                form["mode"] == "add" and form["passwordSet"] and form["totpSet"] and form["usernameSet"]
                and form["ready"], form)
        capture("052-credentials-add-dark-es.png")
        cred({"save": True})
        state = settled()
        rows = state["rows"]
        r.check("U2 saved: one row with origin, TOTP yes, recipe no, never used",
                len(rows) == 1 and rows[0]["name"] == "staging-admin" and rows[0]["origins"] == [base]
                and rows[0]["totp"] is True and rows[0]["recipe"] is False and rows[0]["lastUsedMs"] is None, state)
        r.check("U2 form closed with a notice", state["form"] is None and "staging-admin" in (state["notice"] or ""),
                state)
        sealed = (config / "credentials.json").read_bytes()
        r.check("U2 sealed file 0600 without any value",
                oct((config / "credentials.json").stat().st_mode & 0o777) == "0o600"
                and not any(s.encode() in sealed for s in SECRETS) and b"staging-admin" not in sealed)
        listed = cli("credentials", "list", "--json")
        r.check("U2 the CLI reads what the window wrote", listed.returncode == 0
                and json.loads(listed.stdout)["result"]["credentials"][0]["name"] == "staging-admin", listed.stdout)
        capture("052-credentials-list-dark-es.png")

        # ---------- U3 invalid input ----------
        cred({"add": True})
        cred({"set": {"name": "Bad Name", "origins": "*", "username": "x", "password": "abcdefgh"}})
        cred({"save": True})
        state = settled()
        error = (state["form"] or {}).get("error") or ""
        r.check("U3 invalid name explained, nothing saved", "minúsculas" in error and len(state["rows"]) == 1,
                state)
        cred({"set": {"name": "bad-origin"}})
        cred({"save": True})
        state = settled()
        error = (state["form"] or {}).get("error") or ""
        r.check("U3 invalid origin explained", "Origen no válido: *" in error, state)
        capture("052-credentials-invalid-dark-es.png")
        cred({"cancel": True})
        r.check("U3 cancel closes the form", cred()["result"]["form"] is None)

        # ---------- U4 edit ----------
        cred({"edit": "staging-admin"})
        state = settled()
        form = state["form"] or {}
        r.check("U4 edit form without secrets, TOTP and no recipe known",
                form.get("mode") == "edit" and not form.get("passwordSet") and not form.get("totpSet")
                and form.get("hasTotp") is True and form.get("hasRecipe") is False and form.get("noteSet"), form)
        capture("052-credentials-edit-dark-es.png")
        cred({"set": {"origins": [base, "https://*.staging.example.com"], "removeTotp": True}})
        cred({"save": True})
        state = settled()
        rows = state["rows"]
        r.check("U4 edit saved: two origins, TOTP removed",
                len(rows) == 1 and rows[0]["origins"] == [base, "https://*.staging.example.com"]
                and rows[0]["totp"] is False, state)

        # ---------- U5 delete with confirmation ----------
        cred({"add": True})
        cred({"set": {"name": "temp-cred", "origins": [base], "username": "tmp", "password": "temp-pass-1"}})
        cred({"save": True})
        state = settled()
        r.check("U5 second credential added", [x["name"] for x in state["rows"]] == ["staging-admin", "temp-cred"],
                state)
        early = cred({"confirmDelete": "temp-cred"})
        r.check("U5 no delete without the confirmation", early["ok"] is False
                and len(settled()["rows"]) == 2, early)
        state = cred({"delete": "temp-cred"})["result"]
        r.check("U5 «Eliminar» asks first", state["confirmDelete"] == "temp-cred", state)
        capture("052-credentials-delete-confirm-dark-es.png")
        cred({"confirmDelete": "temp-cred"})
        state = settled()
        r.check("U5 confirmed delete removes it", [x["name"] for x in state["rows"]] == ["staging-admin"]
                and state["confirmDelete"] is None, state)
        view({"prefs": {"open": False}})

        # ---------- U6 policy from the space menu ----------
        denied = call("login", {"space": space, "credential": "staging-admin"})
        r.check("U6 policy off by default: POLICY_DENY", (denied.get("error") or {}).get("code") == "POLICY_DENY", denied)
        before = view()["credentials"].get(space) or {}
        r.check("U6 menu reports the policy off", before.get("allowed") is False, before)
        cred({"policy": {"space": space, "allow": True}})
        allowed = wait_for(lambda: (view()["credentials"].get(space) or {}).get("allowed"), 10)
        r.check("U6 the menu toggle allows credentials", allowed is True, view()["credentials"])
        status = call("status", {"space": space})["result"]
        r.check("U6 status shows policy credentials allow",
                status.get("policies", {}).get("credentials") == "allow", status.get("policies"))
        activity = call("activity", {"space": space})["result"]
        policy_rows = [e for e in activity.get("entries", []) if e.get("kind") == "command"
                       and "policy" in (e.get("method") or "")]
        r.check("U6 the toggle is the person's action (source ui)",
                any(e.get("source") == "ui" for e in policy_rows), policy_rows)
        view({"select": space, "menu": {"space": space, "open": True}})
        capture("052-menu-credentials-dark-es.png")
        view({"menu": {"space": space, "open": False}})

        # ---------- U7 login: chip and activity ----------
        ok = call("login", {"space": space, "credential": "staging-admin"})
        r.check("U7 login verified (the edit kept the password)",
                ok.get("ok") and ok["result"].get("verified") is True, ok)
        chip = wait_for(lambda: (view()["credentials"].get(space) or {}).get("chip"), 10) or {}
        r.check("U7 panel chip «Sesión: staging-admin»", chip.get("label") == "Sesión: staging-admin"
                and chip.get("verified") is True and base in chip.get("tooltip", ""), chip)
        view({"select": space, "inspector": {"open": True, "tab": "activity"}})
        logins = wait_for(lambda: [x for x in view()["inspector"]["activityRows"] if x["kind"] == "Login"], 10) or []
        r.check("U7 Actividad has the sign-in row (name · origin, verified)",
                any(x["summary"] == f"staging-admin · {base}" and x["detail"] == "verificado"
                    and x["outcome"] == "Ok" for x in logins), logins)
        capture("052-chip-activity-dark-es.png")
        state = settled() if cred({"refresh": True})["ok"] else cred()["result"]
        r.check("U7 the section shows the last use", (state["rows"] or [{}])[0].get("lastUsedMs") is not None,
                state)

        # ---------- light / en ----------
        settings("light", "en")
        chip = wait_for(lambda: (view()["credentials"].get(space) or {}).get("chip"), 5) or {}
        r.check("U7 chip in English", chip.get("label") == "Session: staging-admin", chip)
        logins = wait_for(lambda: [x for x in view()["inspector"]["activityRows"]
                                   if x["kind"] == "Login" and x["detail"] == "verified"], 5)
        r.check("U7 activity row in English", logins, view()["inspector"]["activityRows"])
        capture("052-chip-activity-light-en.png")
        view({"inspector": {"open": False}})
        cred({"open": True})
        settled()
        capture("052-credentials-list-light-en.png")
        cred({"edit": "staging-admin"})
        settled()
        capture("052-credentials-edit-light-en.png")
        cred({"cancel": True})
        cred({"delete": "staging-admin"})
        capture("052-credentials-delete-confirm-light-en.png")
        cred({"cancelDelete": True})
        view({"prefs": {"open": False}})
        view({"select": space, "menu": {"space": space, "open": True}})
        capture("052-menu-credentials-light-en.png")
        view({"menu": {"space": space, "open": False}})

        # ---------- U8 unavailable ----------
        hidden = work / "keyring-moved"
        keyring.rename(hidden)
        cred({"open": True})
        cred({"refresh": True})
        state = settled()
        r.check("U8 vault key gone: unavailable with a reason, no rows",
                state["unavailable"] and "key" in state["unavailable"] and state["rows"] == [], state)
        capture("052-credentials-unavailable-light-en.png")
        hidden.rename(keyring)
        cred({"refresh": True})
        r.check("U8 key back: rows again", len(settled()["rows"]) == 1)
        view({"prefs": {"open": False}})

        # ---------- U9 no values anywhere ----------
        log = (work / "nautaz.err").read_text(errors="replace")
        blob = "\n".join(replies) + log
        leaked = [s for s in (PASSWORD, TOTP_SECRET) if s in blob]
        r.check("U9 no password nor TOTP secret in any reply or the window log", not leaked, leaked)
        r.check("U9 no username in hook/view replies",
                not any(USER in x for x in replies if '"ui.' in x or '"credentials"' in x or '"rows"' in x))
    finally:
        app.stop()
        server.shutdown()
        if r.failed == 0:
            shutil.rmtree(work, ignore_errors=True)
        else:
            print("kept:", work)
    print(f"{r.passed} passed, {r.failed} failed")
    return 1 if r.failed else 0


if __name__ == "__main__":
    sys.exit(main())
