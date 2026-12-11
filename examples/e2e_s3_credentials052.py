#!/usr/bin/env python3
"""Spec 052 phase B: `login` and `fill {credential, field}` with real CEF, a local fixture
only (`*.localhost` resolves to loopback in Chromium) and the debug-only test keyring
(`NAUTAZ_TEST_STATE_KEYRING`, isolated HOME/XDG). `NAUTAZ_E2E_REAL_KEYRING=1` uses the
user's Secret Service instead: the vault key is derived (HKDF) from the user's existing state
key, which is read (created if missing) but never changed or deleted; the vault file lives in
the isolated config folder.

- C02 `nautaz credentials add` (password and TOTP secret by stdin) and `list` (no value).
- C05 one-page form by detection and by recipe; two-step form by detection and recipe;
  LOGIN_FORM_AMBIGUOUS with candidates and nothing typed.
- C06 a foreign page and a foreign iframe inside an own page: CREDENTIAL_ORIGIN_MISMATCH,
  nothing typed (the fixture records every keystroke event).
- C07 the password is a tracked secret: the page echoes it (DOM, console, a beacon URL)
  and no output carries it (responses, status, console, resources, text, html, evidence
  export, report HTML and ZIP, Gherkin runner outputs; raw, URL, JSON, base64).
- C08 `{credential, origin, steps, verified, url}`; a wrong password is LOGIN_NOT_VERIFIED
  with the page's error, once (one submit only).
- C09 TOTP computed by Nautaz and validated by the fixture (RFC 6238).
- C10 policy off: POLICY_DENY; without the lease: LEASE_MISMATCH.
- C11 plan steps `login` and `fill {credential}`; MCP act login/fill, inspect credentials,
  policy credentials refused over MCP.
- C12 Gherkin steps EN/ES (`--allow-credentials`), dry-run, list-steps, suggest.
- C13 status.credentialSession, activity `login`, evidence entry with name/origin/result.
- C03 Ctrl+C at the no-echo prompt restores the terminal (pty).

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s3_credentials052.py $PWD/target/debug/nautaz
"""
import base64
from html import escape as html_escape
import hashlib
import hmac
import json
import os
import pathlib
import pty
import select
import struct
import subprocess
import sys
import termios
import time
import urllib.parse
import zipfile

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from gate_common import Daemon, Fixture, Mcp, run_gate, wait_until  # noqa: E402
from e2e_s3_report044 import leaks  # noqa: E402

USER = "ana.qa-7731@example.test"
PASSWORD = 'Pa$$ w0rd"ñ/&?Z9'
WRONG = "Wr0ng-Pass-5521"
TOTP_SECRET = "JBSWY3DPEHPK3PXPJBSWY3DP"
SECRETS = [PASSWORD, WRONG, TOTP_SECRET]


def totp(secret, at=None, digits=6, period=30):
    key = base64.b32decode(secret)
    counter = int((at or time.time()) // period)
    digest = hmac.new(key, struct.pack(">Q", counter), hashlib.sha1).digest()
    offset = digest[-1] & 0x0F
    code = (struct.unpack(">I", digest[offset:offset + 4])[0] & 0x7FFFFFFF) % (10 ** digits)
    return str(code).zfill(digits)


def totp_ok(code):
    now = time.time()
    return code in {totp(TOTP_SECRET, now + d) for d in (-30, 0, 30)}


# Every page reports each typed character count (never the value) so "nothing typed" is
# checked by the fixture, not by Nautaz.
SPY = """<script>
document.addEventListener('input', (e) => {
  new Image().src = '/report?tag=typed&value=' + encodeURIComponent(location.host + ':' + (e.target.name || e.target.id));
}, true);
</script>"""

LOGIN = """<!doctype html><meta charset="utf-8"><title>Sign in</title>%s
<h1>Sign in</h1>%%s
<form method="post" action="/session">
  <label>Email <input type="email" name="email" autocomplete="username"></label>
  <label>Password <input type="password" name="password" autocomplete="current-password"></label>
  <button type="submit">Sign in</button>
</form>""" % SPY

HOME = """<!doctype html><meta charset="utf-8"><title>Home</title><h1>Welcome back</h1><p>Signed in.</p>"""

# One page, the app reads the password and echoes it everywhere a careless app could.
ECHO = """<!doctype html><meta charset="utf-8"><title>Echo sign in</title>%s
<form id="f"><input type="email" name="email" autocomplete="username">
<input type="password" name="password"><button>Sign in</button></form>
<p id="echo"></p>
<script>
document.getElementById('f').addEventListener('submit', (e) => {
  e.preventDefault();
  const pw = e.target.password.value;
  console.log('typed password: ' + pw);
  console.log(JSON.stringify({password: pw}));
  new Image().src = '/report?tag=echo&value=' + encodeURIComponent(pw);
  history.replaceState(null, '', '/echo?leak=' + encodeURIComponent(pw));
  document.getElementById('echo').textContent = 'You typed ' + pw;
  e.target.style.display = 'none';
  document.title = 'Echoed';
});
</script>""" % SPY

STEP1 = """<!doctype html><meta charset="utf-8"><title>Step 1</title>%s
<form method="get" action="/two/password"><label>Email <input type="email" name="email" autocomplete="username"></label>
<button type="submit" id="next">Next</button></form>""" % SPY

STEP2 = """<!doctype html><meta charset="utf-8"><title>Step 2</title>%s
<form method="post" action="/session"><input type="hidden" name="email" value="%%s">
<label>Password <input type="password" name="password" autocomplete="current-password"></label>
<button type="submit" id="go">Sign in</button></form>""" % SPY

MFA = """<!doctype html><meta charset="utf-8"><title>Verify</title>%s%%s
<form method="post" action="/mfa-verify"><label>Code <input name="otp" autocomplete="one-time-code" inputmode="numeric"></label>
<button type="submit">Verify</button></form>""" % SPY

AMBIGUOUS = """<!doctype html><meta charset="utf-8"><title>Sign up</title>%s
<form><input type="email" name="email"><input type="password" name="pw1"><input type="password" name="pw2">
<button>Create</button></form>""" % SPY

FRAMED = """<!doctype html><meta charset="utf-8"><title>Framed</title><h1>Partner</h1>
<iframe src="http://evil.localhost:%d/login" width="600" height="300"></iframe>"""


def make_pages(port_box):
    def body(handler):
        length = int(handler.headers.get("Content-Length") or 0)
        return dict(urllib.parse.parse_qsl(handler.rfile.read(length).decode(), keep_blank_values=True))

    def html(text, status=200, headers=None):
        return status, {"Content-Type": "text/html; charset=utf-8", **(headers or {})}, text

    def login(_h, q):
        return html(LOGIN % "")

    def session(h, _q):
        form = body(h)
        if form.get("email") == USER and form.get("password") == PASSWORD:
            if form.get("mfa") == "1" or h.headers.get("Referer", "").endswith("/mfa-login"):
                return html("", 303, {"Location": "/mfa"})
            return html("", 303, {"Location": "/home"})
        return html(LOGIN % '<div role="alert" class="error">Wrong email or password.</div>')

    def mfa_login(_h, _q):
        return html(LOGIN % "")

    def mfa_verify(h, _q):
        form = body(h)
        if totp_ok(form.get("otp", "")):
            return html("", 303, {"Location": "/home"})
        return html(MFA % '<div role="alert">Invalid code.</div>')

    def step2(_h, q):
        return html(STEP2 % html_escape(q.get("email", "")))

    return {
        "/login": login,
        "/session": session,
        "/home": HOME,
        "/echo": ECHO,
        "/two/start": STEP1,
        "/two/password": step2,
        "/mfa-login": mfa_login,
        "/mfa": MFA % "",
        "/mfa-verify": mfa_verify,
        "/ambiguous": AMBIGUOUS,
        "/framed": lambda _h, _q: html(FRAMED % port_box[0]),
    }


def body(session, r):
    headless = ("--headless",) if not os.environ.get("DISPLAY") else ()
    real = os.environ.get("NAUTAZ_E2E_REAL_KEYRING") == "1"
    keyring = {} if real else {"NAUTAZ_TEST_STATE_KEYRING": str(session.root / "test-keyring")}
    port_box = [0]
    fixture = Fixture(make_pages(port_box))
    port = fixture.server.server_port
    port_box[0] = port
    app = f"http://app.localhost:{port}"
    evil = f"http://evil.localhost:{port}"
    env = {**session.env(display=False), **keyring}
    outputs = []

    def cred(*args, stdin=""):
        done = subprocess.run([str(session.binary), "credentials", *args], input=stdin, capture_output=True,
                              text=True, env=env, timeout=60)
        outputs.append(done.stdout + done.stderr)
        return done

    # ---------- C02 the vault by CLI ----------
    added = cred("add", "staging-admin", "--origin", app, "--username", USER, "--password-stdin", "--json",
                 stdin=PASSWORD + "\n")
    r.check("C02 credentials add (password by stdin)", added.returncode == 0, added.stderr)
    cred("add", "wrong-admin", "--origin", app, "--username", USER, "--password-stdin", stdin=WRONG + "\n")
    cred("add", "mfa-admin", "--origin", app, "--username", USER, "--password-stdin", "--totp-stdin",
         stdin=PASSWORD + "\n" + TOTP_SECRET + "\n")
    cred("add", "recipe-admin", "--origin", app, "--username", USER, "--password-stdin",
         "--username-field", "input[name=email]", "--password-field", "input[name=password]",
         "--submit-button", "button[type=submit]", "--success-url", "/home", stdin=PASSWORD + "\n")
    cred("add", "two-recipe", "--origin", app, "--username", USER, "--password-stdin",
         "--username-field", "input[name=email]", "--next-button", "#next",
         "--password-field", "input[name=password]", "--submit-button", "#go",
         "--success-text", "Welcome back", stdin=PASSWORD + "\n")
    listed = cred("list", "--json")
    names = sorted(c["name"] for c in json.loads(listed.stdout or "{}").get("result", {}).get("credentials", []))
    r.check("C04 credentials list: five names, no value",
            names == ["mfa-admin", "recipe-admin", "staging-admin", "two-recipe", "wrong-admin"]
            and not leaks(listed.stdout.encode(), SECRETS), (names, listed.stdout[:300]))

    d = Daemon(session, name="a", extra_args=headless, extra_env=keyring)
    try:
        r.check("daemon ready", d.ready())

        def call(method, params=None):
            reply = d.raw(method, params, timeout=90)
            outputs.append(json.dumps(reply, ensure_ascii=False))
            return reply

        caps = call("capabilities")["result"]
        r.check("C08 capabilities: login command and credentials.login",
                "login" in caps.get("commands", []) and caps.get("credentials", {}).get("login") is True,
                caps.get("credentials"))

        def goto(space, url, lease=None):
            call("navigate", {"space": space, "url": url, **({"lease": lease} if lease else {})})
            st = wait_until(lambda: (lambda s: s if s["phase"] in ("loaded", "failed")
                                     and s.get("url", "").startswith(url.split("?")[0]) else None)(d.status(space)), 15)
            time.sleep(0.3)
            return st

        def fresh(url, allow=True, claim=True):
            space = d.create_space(900, 700)
            lease = None
            if claim:
                lease = call("space.claim", {"space": space, "owner": "e2e-052"})["result"]["lease"]
            if allow:
                call("policy", {"space": space, "credentials": "allow", **({"lease": lease} if lease else {})})
            goto(space, url, lease)
            return space, lease

        def find_ref(space, selector):
            found = call("find", {"space": space, "locator": {"selector": selector}}).get("result", {})
            matches = found.get("matches", [])
            return matches[0]["ref"] if matches else None

        def mcp_tool(name, arguments):
            reply = mcp.rpc("tools/call", {"name": name, "arguments": arguments})
            outputs.append(json.dumps(reply, ensure_ascii=False))
            if "error" in reply:
                return True, reply["error"]
            result = reply["result"]
            return bool(result.get("isError")), json.loads(result["content"][0]["text"])

        def typed():
            return fixture.events("typed")

        # ---------- C10 policy ----------
        space, lease = fresh(f"{app}/login", allow=False)
        denied = call("login", {"space": space, "credential": "staging-admin", "lease": lease})
        r.check("C10 policy off: POLICY_DENY, nothing typed",
                denied.get("error", {}).get("code") == "POLICY_DENY" and not typed(), denied)
        missing = call("login", {"space": space, "credential": "no-such", "lease": lease})
        r.check("C10 the policy comes before the lookup (no CREDENTIAL_NOT_FOUND)",
                missing.get("error", {}).get("code") == "POLICY_DENY", missing)
        call("policy", {"space": space, "credentials": "allow", "lease": lease})
        nolease = call("login", {"space": space, "credential": "staging-admin"})
        r.check("C10 login needs the lease when one is held",
                nolease.get("error", {}).get("code", "").startswith("LEASE_"), nolease)
        nf = call("login", {"space": space, "credential": "no-such", "lease": lease})
        r.check("C04 unknown name: CREDENTIAL_NOT_FOUND",
                nf.get("error", {}).get("code") == "CREDENTIAL_NOT_FOUND", nf)

        # ---------- C05/C08 one-page by detection ----------
        call("evidence", {"space": space, "action": "start", "lease": lease, "captureFrames": True})
        ok = call("login", {"space": space, "credential": "staging-admin", "lease": lease})
        res = ok.get("result", {})
        r.check("C08 login by detection: verified, origin, steps, final url",
                ok.get("ok") and res.get("verified") is True and res.get("origin") == app
                and res.get("url", "").endswith("/home")
                and [s.get("action") for s in res.get("steps", [])] == ["fill", "fill", "press"]
                and [s.get("field") for s in res.get("steps", [])][:2] == ["username", "password"], ok)
        status = call("status", {"space": space})["result"]
        session_marker = status.get("credentialSession", {})
        r.check("C13 status.credentialSession: name, origin, verified (no value)",
                session_marker.get("credential") == "staging-admin" and session_marker.get("origin") == app
                and session_marker.get("verified") is True and set(session_marker) == {"credential", "origin", "verified", "atMs"},
                session_marker)
        activity = call("activity", {"space": space, "kinds": ["login"]})["result"]
        entries = activity.get("entries", [])
        r.check("C13 activity records the login (name, origin, result); refusals stay command rows",
                entries and entries[-1].get("origin") == app and entries[-1].get("credential") == "staging-admin"
                and entries[-1].get("verified") is True
                and not any(e.get("code") in ("POLICY_DENY", "LEASE_REQUIRED", "LEASE_MISMATCH") for e in entries),
                activity)

        # ---------- C08 wrong password ----------
        goto(space, f"{app}/login", lease)
        before = len(fixture.hits("/session"))
        wrong = call("login", {"space": space, "credential": "wrong-admin", "lease": lease})
        err = wrong.get("error", {})
        r.check("C08 wrong password: LOGIN_NOT_VERIFIED with the page error and URL",
                err.get("code") == "LOGIN_NOT_VERIFIED"
                and "Wrong email or password" in (err.get("pageError") or "")
                and err.get("url", "").endswith("/session"), err)
        r.check("C08 not retried: one submit", len(fixture.hits("/session")) - before == 1,
                len(fixture.hits("/session")) - before)
        session_marker = call("status", {"space": space})["result"].get("credentialSession", {})
        r.check("C13 the marker follows the latest login (verified:false)",
                session_marker.get("credential") == "wrong-admin" and session_marker.get("verified") is False, session_marker)

        # ---------- C07 echo + redaction ----------
        goto(space, f"{app}/echo", lease)
        echoed = call("login", {"space": space, "credential": "staging-admin", "lease": lease})
        r.check("C07 echo page: login verified (form gone)", echoed.get("result", {}).get("verified") is True, echoed)
        wait_until(lambda: fixture.events("echo"), 5)
        r.check("C07 the page really received and echoed the password (fixture side)",
                PASSWORD in fixture.events("echo"), fixture.events("echo"))
        reads = {
            "text": call("text", {"space": space}),
            "html": call("html", {"space": space, "selector": "body"}),
            "console": call("console", {"space": space}),
            "resources": call("resources", {"space": space}),
            "status": call("status", {"space": space}),
            "snapshot": call("snapshot", {"space": space, "includeValues": True}),
        }
        r.check("C07 the echo is redacted in text/html/console/resources/status/snapshot",
                "[redacted]" in json.dumps(reads["text"]) and "[redacted]" in json.dumps(reads["console"])
                and not leaks(json.dumps(reads, ensure_ascii=False).encode(), SECRETS),
                {k: leaks(json.dumps(v, ensure_ascii=False).encode(), SECRETS) for k, v in reads.items()})
        call("evidence", {"space": space, "action": "stop", "lease": lease})
        exported = call("evidence", {"space": space, "action": "export", "lease": lease})["result"]
        timeline = json.loads(pathlib.Path(exported["timeline"]).read_text())
        logins = [e for e in timeline["entries"] if e.get("op") == "login"]
        r.check("C13 evidence: login entries with name/origin/result, never a value",
                len(logins) >= 3 and logins[0].get("args", {}).get("credential") == "staging-admin"
                and logins[0].get("data", {}).get("origin") == app and logins[0].get("data", {}).get("verified") is True,
                logins[:1])
        reexec = json.dumps(timeline.get("reexecution", {}))
        r.check("C11 re-execution plan replays the login by name", '"op": "login"' in reexec and "staging-admin" in reexec,
                reexec[:400])
        zipped = call("evidence", {"space": space, "action": "export", "format": "zip", "lease": lease}).get("result", {})
        blobs = {"timeline": pathlib.Path(exported["timeline"]).read_bytes()}
        if exported.get("report", {}).get("path"):
            blobs["report.html"] = pathlib.Path(exported["report"]["path"]).read_bytes()
        for p in pathlib.Path(exported["timeline"]).parent.glob("*.json"):
            blobs[p.name] = p.read_bytes()
        zpath = zipped.get("report", {}).get("path")
        if zpath:
            with zipfile.ZipFile(zpath) as z:
                for n in z.namelist():
                    if not n.endswith(".png"):
                        blobs["zip:" + n] = z.read(n)
        leaked = {k: leaks(v, SECRETS) for k, v in blobs.items()}
        r.check("C07 evidence export, report HTML and ZIP carry no value (raw/URL/JSON/base64)",
                "report.html" in blobs and zpath and not any(leaked.values()),
                {"files": list(blobs), "leaks": {k: v for k, v in leaked.items() if v}})

        # ---------- C05 recipe one-page, recipe two-step, detection two-step ----------
        s2, l2 = fresh(f"{app}/login")
        rec = call("login", {"space": s2, "credential": "recipe-admin", "lease": l2})
        r.check("C05 recipe one-page: verified by success.url, submit by button",
                rec.get("result", {}).get("verified") is True
                and [s.get("action") for s in rec["result"]["steps"]] == ["fill", "fill", "click"], rec)
        goto(s2, f"{app}/two/start", l2)
        two = call("login", {"space": s2, "credential": "staging-admin", "lease": l2})
        r.check("C05 two-step by detection: username, Enter, then password",
                two.get("result", {}).get("verified") is True
                and [s.get("field") or s.get("action") for s in two["result"]["steps"]]
                == ["username", "press", "password", "press"], two)
        goto(s2, f"{app}/two/start", l2)
        tworec = call("login", {"space": s2, "credential": "two-recipe", "lease": l2})
        r.check("C05 two-step by recipe (next button, success text)",
                tworec.get("result", {}).get("verified") is True
                and [s.get("action") for s in tworec["result"]["steps"]] == ["fill", "click", "fill", "click"], tworec)

        # ---------- C09 TOTP ----------
        goto(s2, f"{app}/mfa-login", l2)
        before_verify = len(fixture.hits("/mfa-verify"))
        mfa = call("login", {"space": s2, "credential": "mfa-admin", "lease": l2})
        r.check("C09 login with TOTP: the fixture accepted the code, verified",
                mfa.get("result", {}).get("verified") is True and mfa["result"]["url"].endswith("/home")
                and "totp" in [s.get("field") for s in mfa["result"]["steps"]]
                and len(fixture.hits("/mfa-verify")) - before_verify == 1, mfa)
        goto(s2, f"{app}/mfa", l2)
        code_ref = find_ref(s2, "input[name=otp]")
        filled = call("fill", {"space": s2, "ref": code_ref, "credential": "mfa-admin", "field": "totp", "lease": l2})
        r.check("C09 fill {credential, field:totp}: answer names credential/field/origin, no code",
                filled.get("ok") and filled["result"].get("field") == "totp" and filled["result"].get("origin") == app,
                filled)
        nototp = call("fill", {"space": s2, "ref": code_ref, "credential": "staging-admin", "field": "totp", "lease": l2})
        r.check("C09 a credential without TOTP: CREDENTIAL_NO_TOTP",
                nototp.get("error", {}).get("code") == "CREDENTIAL_NO_TOTP", nototp)

        # ---------- C05 ambiguous, C06 foreign page and foreign frame ----------
        fixture.reports.clear()
        goto(s2, f"{app}/ambiguous", l2)
        amb = call("login", {"space": s2, "credential": "staging-admin", "lease": l2})
        r.check("C05 two password fields: LOGIN_FORM_AMBIGUOUS with candidates, nothing typed",
                amb.get("error", {}).get("code") == "LOGIN_FORM_AMBIGUOUS"
                and len(amb["error"].get("candidates", [])) == 2 and not typed(), (amb, typed()))
        goto(s2, f"{evil}/login", l2)
        foreign = call("login", {"space": s2, "credential": "staging-admin", "lease": l2})
        r.check("C06 a foreign page: CREDENTIAL_ORIGIN_MISMATCH, nothing typed",
                foreign.get("error", {}).get("code") == "CREDENTIAL_ORIGIN_MISMATCH" and not typed(), (foreign, typed()))
        pw_ref = find_ref(s2, "input[type=password]")
        ffill = call("fill", {"space": s2, "ref": pw_ref, "credential": "staging-admin", "field": "password", "lease": l2})
        r.check("C06 fill {credential} on a foreign page: CREDENTIAL_ORIGIN_MISMATCH, nothing typed",
                ffill.get("error", {}).get("code") == "CREDENTIAL_ORIGIN_MISMATCH" and not typed(), (ffill, typed()))
        goto(s2, f"{app}/framed", l2)
        time.sleep(1.0)
        framed = call("login", {"space": s2, "credential": "staging-admin", "lease": l2})
        r.check("C06 a foreign iframe in an own page: CREDENTIAL_ORIGIN_MISMATCH, nothing typed",
                framed.get("error", {}).get("code") == "CREDENTIAL_ORIGIN_MISMATCH" and not typed(), (framed, typed()))
        xsnap = call("snapshot", {"space": s2, "crossOriginFrames": True})["result"]
        frame_inputs = [n["ref"] for n in xsnap.get("nodes", []) if n.get("tag") == "input" and ":" in n.get("ref", "")]
        fref = frame_inputs[-1] if frame_inputs else None
        if fref:
            xfill = call("fill", {"space": s2, "ref": fref, "credential": "staging-admin", "field": "password", "lease": l2})
            r.check("C06 fill {credential} into a foreign frame ref: CREDENTIAL_ORIGIN_MISMATCH, nothing typed",
                    xfill.get("error", {}).get("code") == "CREDENTIAL_ORIGIN_MISMATCH" and not typed(), (xfill, typed()))
        else:
            r.check("C06 the foreign frame's password field has an f<n>:r<m> ref", False, xsnap.get("nodes", [])[:5])

        # ---------- C11 plan ----------
        s3, l3 = fresh(f"{app}/login")
        plan = call("plan", {"space": s3, "lease": l3, "steps": [
            {"op": "login", "credential": "staging-admin", "as": "who"},
            {"op": "navigate", "url": f"{app}/login"},
            {"op": "wait", "condition": {"kind": "load"}},
        ]})
        r.check("C11 plan step login", plan.get("result", {}).get("completed") is True
                and plan["result"]["steps"][0].get("result", {}).get("verified") is True, plan)
        refs = {"email": find_ref(s3, "input[name=email]"), "password": find_ref(s3, "input[name=password]")}
        plan2 = call("plan", {"space": s3, "lease": l3, "steps": [
            {"op": "fill", "ref": refs.get("email"), "credential": "staging-admin", "field": "username"},
            {"op": "fill", "ref": refs.get("password"), "credential": "staging-admin", "field": "password"},
            {"op": "press", "key": "Enter"},
            {"op": "wait", "condition": {"kind": "url", "url": "/home"}},
        ]})
        r.check("C11 plan steps fill {credential, field} sign in", plan2.get("result", {}).get("completed") is True, plan2)
        both = call("plan", {"space": s3, "lease": l3, "steps": [
            {"op": "fill", "ref": "r1", "credential": "staging-admin", "field": "password", "text": "x"}]})
        r.check("C11 a fill step takes text or a credential, never both", both.get("ok") is False
                or both.get("result", {}).get("completed") is False, both)

        # ---------- C11/D1 MCP ----------
        mcp = Mcp(d)
        try:
            s4, l4 = fresh(f"{app}/login")
            is_err, listed = mcp_tool("inspect", {"action": "credentials"})
            outputs.append(json.dumps(listed))
            r.check("C11 MCP inspect credentials: names only",
                    not is_err and "staging-admin" in json.dumps(listed) and not leaks(json.dumps(listed).encode(), SECRETS), listed)
            is_err, pol = mcp_tool("act", {"action": "policy", "space": s4, "lease": l4, "policy": {"credentials": "allow"}})
            r.check("D1 MCP cannot set policy credentials", is_err, pol)
            is_err, logged = mcp_tool("act", {"action": "login", "space": s4, "lease": l4, "credential": "staging-admin"})
            outputs.append(json.dumps(logged))
            r.check("C11 MCP act login (policy set by the user)", not is_err and logged.get("verified") is True, logged)
            s5 = d.create_space(900, 700)
            d.goto(s5, f"{app}/login")
            is_err, refused = mcp_tool("act", {"action": "login", "space": s5, "credential": "staging-admin"})
            r.check("D1 MCP login without the user's policy: POLICY_DENY", is_err and "POLICY_DENY" in json.dumps(refused), refused)
        finally:
            mcp.close()

        # ---------- C12 Gherkin ----------
        feature = session.root / "login.feature"
        feature.write_text(f"""Feature: Sign in by name
  Scenario: EN login
    Given a clean space of 900 by 700
    And I navigate to "{app}/login"
    And I am logged in as "staging-admin"
    Then I see "Welcome back"

  Scenario: EN fill
    Given a clean space of 900 by 700
    And I navigate to "{app}/login"
    When I fill "Email" with the username of credential "staging-admin"
    And I fill "Password" with the password of credential "staging-admin"
    And I click the button "Sign in"
    Then I see "Welcome back"
""")
        feature_es = session.root / "login_es.feature"
        feature_es.write_text(f"""# language: es
Característica: Inicio de sesión por nombre
  Escenario: ES
    Dado un espacio limpio de 900 por 700
    Y navego a "{app}/mfa-login"
    Y que inicié sesión como "mfa-admin"
    Entonces aparece "Welcome back"
""")
        reports = session.root / "gherkin"
        reports.mkdir()

        def gherkin(*args):
            done = subprocess.run([str(session.binary), "gherkin", *args], capture_output=True, text=True,
                                  env=env, timeout=240)
            outputs.append(done.stdout + done.stderr)
            return done

        dry = gherkin(str(feature), "--dry-run")
        r.check("C12 --dry-run resolves the credential steps", dry.returncode == 0 and '"login"' in dry.stdout
                and "fill.credential.password" in dry.stdout, dry.stdout[-600:] + dry.stderr[-300:])
        lst = gherkin("--list-steps")
        r.check("C12 --list-steps lists the EN/ES credential phrases",
                "que inicié sesión como {string}" in lst.stdout and "I am logged in as {string}" in lst.stdout,
                lst.stdout[-300:])
        sug = gherkin("suggest", 'I am loged in as "staging-admin"')
        r.check("C12 suggest proposes the login step", "I am logged in as" in sug.stdout, sug.stdout[-300:])
        noflag = gherkin(str(feature), "--socket", str(d.socket_path))
        r.check("C12 without --allow-credentials the login step fails with the hint",
                noflag.returncode != 0 and "--allow-credentials" in (noflag.stdout + noflag.stderr),
                noflag.stdout[-500:] + noflag.stderr[-300:])
        run = gherkin(str(feature), "--socket", str(d.socket_path), "--allow-credentials",
                      "--json-report", str(reports / "r.json"), "--junit", str(reports / "r.xml"),
                      "--ctrf", str(reports / "r.ctrf.json"), "--messages", str(reports / "r.ndjson"))
        r.check("C12 Gherkin EN: login and fill-by-credential scenarios pass", run.returncode == 0,
                run.stdout[-800:] + run.stderr[-300:])
        run_es = gherkin(str(feature_es), "--socket", str(d.socket_path), "--allow-credentials")
        r.check("C12 Gherkin ES with TOTP passes", run_es.returncode == 0, run_es.stdout[-800:] + run_es.stderr[-300:])
        runner_blobs = {p.name: p.read_bytes() for p in reports.glob("*")}
        runner_blobs["stdout"] = (run.stdout + run.stderr + run_es.stdout + run_es.stderr).encode()
        leaked = {k: leaks(v, SECRETS) for k, v in runner_blobs.items()}
        r.check("C07 Gherkin runner outputs carry no value", not any(leaked.values()),
                {k: v for k, v in leaked.items() if v})

        # ---------- C07 every response of the run ----------
        all_out = "\n".join(outputs).encode()
        r.check("C07 no password/TOTP secret in any response (raw/URL/JSON/base64)",
                not leaks(all_out, SECRETS), leaks(all_out, SECRETS))
        r.check("C07 the TOTP secret never reached the fixture or a page", not any(
            TOTP_SECRET in json.dumps(req) for req in fixture.requests))
    finally:
        d.shutdown()
        fixture.close()
    logs = "".join(p.read_text(errors="replace") for p in session.root.glob("serve-*.std*"))
    r.check("C07 no value in the daemon logs", not leaks(logs.encode(), SECRETS), leaks(logs.encode(), SECRETS))

    # ---------- C03 Ctrl+C at the no-echo prompt ----------
    pid, master = pty.fork()
    if pid == 0:
        os.execve(str(session.binary), [str(session.binary), "credentials", "add", "ctrl-c", "--origin", app,
                                        "--username", USER], env)
    seen = b""
    end = time.monotonic() + 20
    while time.monotonic() < end and b"assword" not in seen:
        ready, _, _ = select.select([master], [], [], 0.5)
        if ready:
            try:
                seen += os.read(master, 1024)
            except OSError:
                break
    echo_off = not (termios.tcgetattr(master)[3] & termios.ECHO)
    os.write(master, b"\x03")
    _, status = os.waitpid(pid, 0)
    echo_back = bool(termios.tcgetattr(master)[3] & termios.ECHO)
    os.close(master)
    r.check("C03 Ctrl+C at the password prompt: echo was off, the process ended, echo is back on",
            b"assword" in seen and echo_off and echo_back and os.WIFSIGNALED(status), (seen[-200:], echo_off, echo_back, status))


if __name__ == "__main__":
    run_gate("e2e-s3-credentials052", body)
