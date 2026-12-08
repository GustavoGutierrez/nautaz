#!/usr/bin/env python3
"""Spec 017 `cookies`: import cookies from a Chromium-based browser profile into a space,
with real CEF, synthetic user data dirs and local fixtures only.

Synthetic sources: user data dirs built here (`Local State` + `<profile>/Cookies` SQLite in
the Chromium v24 schema, values encrypted with `v10` = PBKDF2("peanuts")), passed as
`from.userDataDir` or as the default source (`NAUTAZ_COOKIE_SOURCE_DIR`, `setDefault`). A
local HTTP fixture on 127.0.0.1 echoes nothing back: the script reads the `Cookie` header
the browser really sent (hosts `app.localhost` / `sub.app.localhost` resolve to loopback
inside Chromium).

Checked: import filters (domains, expired, partitioned, hash mismatch, session), cookies
really sent (host-only vs domain, path, secure/`__Host-` on localhost), `list` without
values, `status.cookieSessions`, sensitive sites skipped unless `allowSensitive` (synthetic
`.google.com`/`.linkedin.com`, `SENSITIVE_SKIPPED`/`SOURCE_SIGNOUT_RISK`/`SENSITIVE_IMPORTED`),
`cf_clearance`/`__cf_bm` never imported (`deviceBound`), two sources in one space, clear by session/domain/all,
re-import replaces, lease gating, space isolation, default-source precedence (env, flag,
saved config, explicit override, `COOKIE_NO_SOURCE`), evidence without values, CLI, MCP,
no temporary copies left.

Real source (the user's own browser, keyring `v11`): prints counts only, never values.
  python3 examples/e2e_s3_cookies.py $PWD/target/debug/nautaz \\
      --real-source chrome --profile "Profile 1" --domain gumroad.com [--check-url https://gumroad.com/library]

Usage (synthetic, headless, no window):
  export LD_LIBRARY_PATH=$PWD/target/debug
  env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s3_cookies.py $PWD/target/debug/nautaz
"""
import argparse
import hashlib
import json
import os
import pathlib
import sqlite3
import stat
import subprocess
import sys
import time

from gate_common import Daemon, Fixture, Mcp, Results, Session, wait_until

WINDOWS_EPOCH_OFFSET_US = 11_644_473_600_000_000
IV = b" " * 16
V10_KEY = hashlib.pbkdf2_hmac("sha1", b"peanuts", b"saltysalt", 1, 16)
SECRET_MARK = "SYNTHVAL"  # every synthetic value contains it; it must never leave the jar


def now_chromium():
    return int(time.time() * 1_000_000) + WINDOWS_EPOCH_OFFSET_US


def aes_cbc_encrypt(key, data):
    pad = 16 - len(data) % 16
    data += bytes([pad]) * pad
    try:
        from cryptography.hazmat.primitives.ciphers import Cipher, algorithms, modes

        encryptor = Cipher(algorithms.AES(key), modes.CBC(IV)).encryptor()
        return encryptor.update(data) + encryptor.finalize()
    except ImportError:
        out = subprocess.run(
            ["openssl", "enc", "-aes-128-cbc", "-nopad", "-K", key.hex(), "-iv", IV.hex()],
            input=data, capture_output=True, check=True,
        )
        return out.stdout


def encrypt_v10(value, host_key, hash_host=None):
    """v24 value: SHA-256(host_key) + plaintext, AES-128-CBC, prefixed `v10`."""
    digest = hashlib.sha256((hash_host or host_key).encode()).digest()
    return b"v10" + aes_cbc_encrypt(V10_KEY, digest + value.encode())


SCHEMA = """
CREATE TABLE meta(key LONGVARCHAR NOT NULL UNIQUE PRIMARY KEY, value LONGVARCHAR);
CREATE TABLE cookies(creation_utc INTEGER NOT NULL, host_key TEXT NOT NULL,
  top_frame_site_key TEXT NOT NULL, name TEXT NOT NULL, value TEXT NOT NULL,
  encrypted_value BLOB NOT NULL, path TEXT NOT NULL, expires_utc INTEGER NOT NULL,
  is_secure INTEGER NOT NULL, is_httponly INTEGER NOT NULL, last_access_utc INTEGER NOT NULL,
  has_expires INTEGER NOT NULL, is_persistent INTEGER NOT NULL, priority INTEGER NOT NULL,
  samesite INTEGER NOT NULL, source_scheme INTEGER NOT NULL, source_port INTEGER NOT NULL,
  last_update_utc INTEGER NOT NULL, source_type INTEGER NOT NULL,
  has_cross_site_ancestor INTEGER NOT NULL,
  UNIQUE (host_key, top_frame_site_key, has_cross_site_ancestor, name, path, source_scheme, source_port));
"""


def cookie(host, name, value, path="/", secure=False, httponly=False, samesite=1, session=False,
           expired=False, top_frame="", plain=False, hash_host=None):
    return dict(host=host, name=name, value=value, path=path, secure=secure, httponly=httponly,
                samesite=samesite, session=session, expired=expired, top_frame=top_frame,
                plain=plain, hash_host=hash_host)


def write_cookie_db(path, rows):
    path.parent.mkdir(parents=True, exist_ok=True)
    db = sqlite3.connect(path)
    db.executescript(SCHEMA)
    db.execute("INSERT INTO meta VALUES('version','24')")
    now = now_chromium()
    for row in rows:
        expires = 0 if row["session"] else (now - 60_000_000 if row["expired"] else now + 86_400_000_000)
        encrypted = b"" if row["plain"] else encrypt_v10(row["value"], row["host"], row["hash_host"])
        db.execute(
            "INSERT INTO cookies VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
            (now, row["host"], row["top_frame"], row["name"], row["value"] if row["plain"] else "",
             encrypted, row["path"], expires, int(row["secure"]), int(row["httponly"]), now,
             int(not row["session"]), int(not row["session"]), 1, row["samesite"],
             2 if row["secure"] else 1, 443 if row["secure"] else 80, now, 0, 0),
        )
    db.commit()
    db.close()


def write_user_data_dir(root, profiles, last_used=None):
    """profiles: {dir: (display name, rows)}"""
    cache = {}
    for directory, (name, rows) in profiles.items():
        write_cookie_db(root / directory / "Cookies", rows)
        (root / directory / "Preferences").write_text("{}")
        cache[directory] = {"name": name}
    state = {"profile": {"info_cache": cache}}
    if last_used:
        state["profile"]["last_used"] = last_used
    (root / "Local State").write_text(json.dumps(state))


SOURCE_A = [
    cookie(".app.localhost", "dom_a", f"{SECRET_MARK}A1"),
    cookie("app.localhost", "host_a", f"{SECRET_MARK}A2", httponly=True),
    cookie("sub.app.localhost", "sub_only", f"{SECRET_MARK}A3"),
    cookie(".app.localhost", "expired_a", f"{SECRET_MARK}A4", expired=True),
    cookie(".app.localhost", "part_a", f"{SECRET_MARK}A5", top_frame="http://other.localhost"),
    cookie(".app.localhost", "sess_a", f"{SECRET_MARK}A6", session=True),
    cookie("app.localhost", "__Host-hp", f"{SECRET_MARK}A7", secure=True),
    cookie("app.localhost", "sec_a", f"{SECRET_MARK}A8", secure=True, samesite=2),
    cookie(".other.localhost", "other_a", f"{SECRET_MARK}A9"),
    cookie(".app.localhost", "bad_hash", f"{SECRET_MARK}AA", hash_host=".evil.localhost"),
    cookie("app.localhost", "plain_a", f"{SECRET_MARK}AB", plain=True),
    cookie("app.localhost", "path_a", f"{SECRET_MARK}AC", path="/private"),
    cookie("127.0.0.1", "ip_a", f"{SECRET_MARK}AD"),
]
SOURCE_B_DEFAULT = [cookie(".app.localhost", "dom_bd", f"{SECRET_MARK}B0")]
SOURCE_B_P1 = [
    cookie(".app.localhost", "dom_b", f"{SECRET_MARK}B1"),
    cookie("app.localhost", "host_b", f"{SECRET_MARK}B2"),
]


def echo(handler, _query):
    return 200, {"Content-Type": "text/html; charset=utf-8", "Cache-Control": "no-store"}, "<!doctype html><title>echo</title><p>echo</p>"


class EnvSession(Session):
    """Session whose daemons get extra environment (per daemon)."""

    extra = {}
    real_home = False

    def env(self, display=True):
        value = super().env(display)
        if self.real_home:
            for key in ("HOME", "XDG_CONFIG_HOME"):
                if key in os.environ:
                    value[key] = os.environ[key]
                else:
                    value.pop(key, None)
        value.update(self.extra)
        return value


def daemon(session, name, env=None, args=()):
    session.extra = dict(env or {})
    headless = () if os.environ.get("DISPLAY") else ("--headless",)
    d = Daemon(session, name=name, extra_args=headless + tuple(args))
    session.extra = {}
    return d


def sent(fx, path):
    """Cookie names and raw header the browser sent on the last request to `path`."""
    hits = fx.hits(path)
    if not hits:
        return None, ""
    header = hits[-1]["headers"].get("Cookie", "")
    names = {part.split("=", 1)[0].strip() for part in header.split(";") if part.strip()}
    return names, header


LEASES = {}


def visit(d, fx, space, host, path="/echo"):
    url = fx.base.replace("127.0.0.1", host) + path
    before = len(fx.hits(path))
    params = {"space": space, "url": url}
    if space in LEASES:
        params["lease"] = LEASES[space]
    d.call("navigate", params)
    loaded = wait_until(lambda: len(fx.hits(path)) > before and d.status(space)["phase"] in ("loaded", "failed"), 15)
    assert loaded and d.status(space)["phase"] == "loaded", ("load failed", url, d.status(space)["phase"])
    names, header = sent(fx, path)
    return names or set(), header


def no_values(value):
    return SECRET_MARK not in json.dumps(value)


def synthetic(session, r):
    fx = Fixture({"/echo": echo, "/private/echo": echo})
    a_dir = session.root / "sources" / "a"
    b_dir = session.root / "sources" / "b"
    write_user_data_dir(a_dir, {"Default": ("Synthetic A", SOURCE_A)})
    write_user_data_dir(b_dir, {"Default": ("B Default", SOURCE_B_DEFAULT), "Profile 1": ("B Work", SOURCE_B_P1)},
                        last_used="Profile 1")
    from_a = {"userDataDir": str(a_dir)}
    from_b = {"userDataDir": str(b_dir)}
    d = daemon(session, "a")
    assert d.ready(), d.stderr_path.read_text()
    try:
        caps = d.call("capabilities")
        cc = caps.get("cookies", {})
        r.check("capabilities lists cookies with actions, platforms, sessions and defaultSource",
                "cookies" in caps["commands"] and cc.get("import") is True and cc.get("platforms") == ["linux"]
                and set(cc.get("actions", [])) == {"sources", "default", "setDefault", "import", "list", "clear"}
                and cc.get("values") == "never-returned" and cc["sessions"]["max"] == 16
                and cc["defaultSource"]["precedence"] == ["explicit", "flag", "env", "config", "auto"]
                and cc["defaultSource"]["configured"]["via"] == "auto", cc)

        sources = d.call("cookies", {"action": "sources"})
        r.check("sources with an empty HOME: no browser installed, default null + COOKIE_NO_SOURCE",
                all(b["installed"] is False for b in sources["browsers"]) and sources["default"] is None
                and sources["defaultError"]["code"] == "COOKIE_NO_SOURCE", sources)

        space = d.create_space(900, 600)
        e = d.call("cookies", {"action": "import", "space": space, "from": from_a}, ok=False)
        r.check("import without domains/allDomains -> INVALID_ARGUMENT", e["code"] == "INVALID_ARGUMENT", e)
        e = d.call("cookies", {"action": "import", "space": space, "from": from_a, "domains": ["app.localhost"], "allDomains": True}, ok=False)
        r.check("import with domains and allDomains -> INVALID_ARGUMENT", e["code"] == "INVALID_ARGUMENT", e)
        e = d.call("cookies", {"action": "import", "space": space, "from": {**from_a, "cookies": 1}, "domains": ["app.localhost"]}, ok=False)
        r.check("from rejects unknown fields", e["code"] in ("INVALID_ARGUMENT", "COMMAND_ERROR") or "unknown" in e["message"], e)
        e = d.call("cookies", {"action": "import", "space": space, "domains": ["app.localhost"]}, ok=False)
        r.check("import without from and no default/browser -> COOKIE_NO_SOURCE with details",
                e["code"] == "COOKIE_NO_SOURCE" and e.get("detected") == [], e)
        e = d.call("cookies", {"action": "import", "space": space, "from": {**from_a, "profile": "Profile 9"}, "domains": ["app.localhost"]}, ok=False)
        r.check("unknown profile -> COOKIE_PROFILE_NOT_FOUND listing profiles",
                e["code"] == "COOKIE_PROFILE_NOT_FOUND" and e.get("profiles") == ["Default"], e)
        e = d.call("cookies", {"action": "import", "space": space, "from": {"userDataDir": str(session.root / "nope")}, "domains": ["app.localhost"]}, ok=False)
        r.check("missing user data dir -> COOKIE_SOURCE_NOT_FOUND", e["code"] == "COOKIE_SOURCE_NOT_FOUND", e)
        e = d.call("cookies", {"action": "import", "space": space, "from": {"browser": "brave"}, "domains": ["app.localhost"]}, ok=False)
        r.check("browser not installed -> COOKIE_SOURCE_NOT_FOUND", e["code"] == "COOKIE_SOURCE_NOT_FOUND", e)

        # --- import A ---------------------------------------------------------------------------
        imp = d.call("cookies", {"action": "import", "space": space, "from": from_a, "domains": ["app.localhost"]})
        names = {c["name"] for c in imp["cookies"]}
        print("import A:", {k: imp[k] for k in ("found", "candidates", "imported", "failed", "skipped", "perDomain")}, flush=True)
        r.check("import A: counts and skip reasons (expired, partitioned, hashMismatch, filtered)",
                imp["found"] == len(SOURCE_A) and imp["skipped"].get("expired") == 1 and imp["skipped"].get("partitioned") == 1
                and imp["skipped"].get("hashMismatch") == 1 and imp["skipped"].get("filtered") == 2, imp)
        r.check("import A: every candidate set, names returned without values",
                imp["imported"] == imp["candidates"] == 8 and imp["failed"] == 0
                and names == {"dom_a", "host_a", "sub_only", "sess_a", "__Host-hp", "sec_a", "plain_a", "path_a"}
                and no_values(imp), imp)
        r.check("import A: resolvedFrom explicit userDataDir + Default; session entry",
                imp["resolvedFrom"] == {"userDataDir": str(a_dir), "profile": "Default", "via": "explicit"}
                and imp["session"]["id"] and imp["session"]["imported"] == 8 and imp["replaced"] is None, imp["session"])
        r.check("import A: perDomain counts by host", imp["perDomain"].get("app.localhost") == 7 and imp["perDomain"].get("sub.app.localhost") == 1, imp["perDomain"])
        session_a = imp["session"]["id"]
        r.check("import A: no warnings for non-Google domains", imp.get("warnings") == [], imp.get("warnings"))

        # --- sensitive sites and device-bound cookies (R17-R21; synthetic, no network) ----------
        cs = cc.get("sensitive", {})
        r.check("capabilities.cookies.sensitive lists the categories, sites and device-bound names",
                cs.get("categories") == ["google", "microsoft", "apple", "social", "email", "identity", "commerce", "banking"]
                and cs.get("deviceBound") == ["cf_clearance", "__cf_bm"] and cs.get("default") == "excluded"
                and cs.get("optIn") == "allowSensitive" and "gmail.com" in cs.get("sites", {}).get("google", []), cs)
        g_dir = session.root / "sources" / "g"
        write_user_data_dir(g_dir, {"Default": ("G", [
            cookie(".google.com", "SID", f"{SECRET_MARK}G1"),
            cookie("accounts.google.com", "LSID", f"{SECRET_MARK}G2", secure=True),
            cookie(".linkedin.com", "li_at", f"{SECRET_MARK}G3"),
            cookie(".app.localhost", "cf_clearance", f"{SECRET_MARK}G4"),
            cookie(".app.localhost", "__cf_bm", f"{SECRET_MARK}G5"),
            cookie("app.localhost", "plain_ok", f"{SECRET_MARK}G6"),
        ])})
        from_g = {"userDataDir": str(g_dir)}
        g_space = d.create_space(400, 300)
        g = d.call("cookies", {"action": "import", "space": g_space, "from": from_g, "domains": ["google.com"]})
        codes = [w.get("code") for w in g.get("warnings", [])]
        warning = (g.get("warnings") or [{}])[0]
        r.check("google.com in domains alone does not opt in: 0 imported, skipped as sensitive, SENSITIVE_SKIPPED",
                g["imported"] == 0 and g["session"] is None and g["skipped"].get("sensitive") == 2
                and g["sensitiveSkipped"] == {"google": 2} and codes == ["SENSITIVE_SKIPPED"]
                and warning.get("categories") == ["google"] and warning.get("domains") == ["google.com"]
                and warning.get("count") == 2 and 'allowSensitive:["google"]' in warning.get("message", "")
                and no_values(g), g)
        e = d.call("cookies", {"action": "import", "space": g_space, "from": from_g, "domains": ["google.com"],
                               "allowSensitive": ["google", "banks"]}, ok=False)
        r.check("an unknown allowSensitive category -> INVALID_ARGUMENT naming the valid ones",
                e["code"] == "INVALID_ARGUMENT" and "banking" in e["message"], e)
        g = d.call("cookies", {"action": "import", "space": g_space, "from": from_g, "domains": ["google.com"],
                               "allowSensitive": ["google"]})
        warning = (g.get("warnings") or [{}])[0]
        r.check("opt-in allowSensitive:[google] imports them with the non-blocking SOURCE_SIGNOUT_RISK warning",
                g["imported"] == 2 and g["allowSensitive"] == ["google"] and len(g["warnings"]) == 1
                and warning.get("code") == "SOURCE_SIGNOUT_RISK" and warning.get("domains") == ["google.com"]
                and "source browser" in warning.get("message", "") and no_values(g), g.get("warnings"))
        g = d.call("cookies", {"action": "import", "space": g_space, "from": from_g, "allDomains": True})
        codes = [w.get("code") for w in g.get("warnings", [])]
        r.check("allDomains: sensitive categories excluded by default, cf_clearance/__cf_bm skipped as deviceBound",
                g["imported"] == 1 and g["skipped"].get("sensitive") == 3 and g["skipped"].get("deviceBound") == 2
                and g["sensitiveSkipped"] == {"google": 2, "social": 1} and g["allowSensitive"] == []
                and codes == ["SENSITIVE_SKIPPED", "DEVICE_BOUND_SKIPPED"] and g["replaced"] is not None
                and {c["name"] for c in g["cookies"]} == {"plain_ok"} and no_values(g), g)
        got, _ = visit(d, fx, g_space, "app.localhost")
        r.check("the page never receives the device-bound cookies", "plain_ok" in got and not got & {"cf_clearance", "__cf_bm"}, sorted(got))
        g = d.call("cookies", {"action": "import", "space": g_space, "from": from_g, "allDomains": True, "allowSensitive": True})
        codes = [w.get("code") for w in g.get("warnings", [])]
        social = [w for w in g.get("warnings", []) if w.get("code") == "SENSITIVE_IMPORTED"]
        r.check("allowSensitive:true imports every category but cf_clearance/__cf_bm stay skipped",
                g["imported"] == 4 and g["skipped"].get("deviceBound") == 2 and "sensitive" not in g["skipped"]
                and g["sensitiveSkipped"] == {} and codes == ["DEVICE_BOUND_SKIPPED", "SOURCE_SIGNOUT_RISK", "SENSITIVE_IMPORTED"]
                and social and social[0]["categories"] == ["social"] and social[0]["domains"] == ["linkedin.com"]
                and no_values(g), g.get("warnings"))
        names = {c["name"] for c in d.call("cookies", {"action": "list", "space": g_space})["cookies"]}
        r.check("list of that space: no device-bound cookie in the jar", names == {"SID", "LSID", "li_at", "plain_ok"}, names)
        d.call("space.close", {"space": g_space})

        got, header = visit(d, fx, space, "app.localhost")
        r.check("app.localhost receives domain, host-only, session and plain cookies with their values",
                {"dom_a", "host_a", "sess_a", "plain_a"} <= got and f"dom_a={SECRET_MARK}A1" in header, sorted(got))
        r.check("app.localhost does not receive filtered/expired/partitioned/bad-hash/sub-only/other-path cookies",
                not got & {"other_a", "expired_a", "part_a", "bad_hash", "sub_only", "path_a", "ip_a"}, sorted(got))
        secure_sent = {"__Host-hp", "sec_a"} & got
        if secure_sent == {"__Host-hp", "sec_a"}:
            r.check("secure and __Host- cookies are sent to http://app.localhost (localhost is a secure context)", True)
        else:
            r.gap("secure and __Host- cookies over http://app.localhost", f"sent: {sorted(secure_sent)} (Chromium decides for localhost)")
        got, _ = visit(d, fx, space, "sub.app.localhost")
        r.check("sub.app.localhost receives the parent domain cookie and its host-only cookie, not the parent's host-only",
                {"dom_a", "sub_only"} <= got and "host_a" not in got, sorted(got))
        got, _ = visit(d, fx, space, "app.localhost", "/private/echo")
        r.check("path-scoped cookie only under its path", "path_a" in got, sorted(got))

        status = d.status(space)
        entries = status.get("cookieSessions", [])
        r.check("status.cookieSessions: one entry with source, domains, counts and no values",
                len(entries) == 1 and entries[0]["id"] == session_a and entries[0]["userDataDir"] == str(a_dir)
                and entries[0]["profile"] == "Default" and entries[0]["domains"] == ["app.localhost"]
                and entries[0]["imported"] == 8 and entries[0]["resolvedFrom"]["via"] == "explicit"
                and "keys" not in entries[0] and no_values(status), entries)
        listing = [s for s in d.call("space.list") if s["id"] == space]
        r.check("space.list[] carries cookieSessions", listing and len(listing[0].get("cookieSessions", [])) == 1, listing)

        lst = d.call("cookies", {"action": "list", "space": space})
        r.check("list: names/domains/flags of the jar, attributed to the session, never values",
                lst["total"] == 8 and no_values(lst) and all(c["importedBy"] == session_a for c in lst["cookies"])
                and all("value" not in c for c in lst["cookies"]), lst)
        hp = [c for c in lst["cookies"] if c["name"] == "__Host-hp"]
        dom = [c for c in lst["cookies"] if c["name"] == "dom_a"]
        r.check("list: __Host- is host-only, secure, path /; domain cookie keeps its dot",
                hp and hp[0]["hostOnly"] and hp[0]["secure"] and hp[0]["path"] == "/" and dom and dom[0]["domain"] == ".app.localhost"
                and dom[0]["session"] is False and isinstance(dom[0]["expires"], int), (hp, dom))
        filtered = d.call("cookies", {"action": "list", "space": space, "domains": ["sub.app.localhost"], "limit": 1})
        # sub.app.localhost gets its host-only cookie plus the two .app.localhost domain cookies.
        r.check("list: domain filter (parent domain cookies included) + limit", filtered["matched"] == 3 and len(filtered["cookies"]) == 1 and filtered["truncated"], filtered)

        # --- lease gating -----------------------------------------------------------------------
        lease = d.call("space.claim", {"space": space, "owner": "e2e", "ttlMs": 120000})["lease"]
        LEASES[space] = lease
        e = d.call("cookies", {"action": "import", "space": space, "from": from_b, "domains": ["app.localhost"]}, ok=False)
        r.check("lease: import without the token -> LEASE_REQUIRED", e["code"] == "LEASE_REQUIRED", e)
        e = d.call("cookies", {"action": "clear", "space": space, "allDomains": True}, ok=False)
        r.check("lease: clear without the token -> LEASE_REQUIRED", e["code"] == "LEASE_REQUIRED", e)
        ok, _ = d.try_call("cookies", {"action": "list", "space": space})
        r.check("lease: list stays readable", ok)

        # --- second source (B, last used Profile 1) --------------------------------------------
        imp_b = d.call("cookies", {"action": "import", "space": space, "from": from_b, "domains": ["app.localhost"], "lease": lease})
        r.check("import B: profile from Local State last_used, second session",
                imp_b["resolvedFrom"]["profile"] == "Profile 1" and imp_b["imported"] == 2
                and len(d.status(space)["cookieSessions"]) == 2, imp_b)
        session_b = imp_b["session"]["id"]
        got, _ = visit(d, fx, space, "app.localhost")
        r.check("both sources' cookies are sent", {"dom_a", "host_a", "dom_b", "host_b"} <= got, sorted(got))

        again = d.call("cookies", {"action": "import", "space": space, "from": from_a, "domains": ["app.localhost"], "lease": lease})
        sessions = d.status(space)["cookieSessions"]
        r.check("re-import of the same source replaces its session (new id, old one gone)",
                again["replaced"] and again["replaced"]["id"] == session_a and again["replaced"]["deleted"] == 8
                and len(sessions) == 2 and session_a not in {s["id"] for s in sessions}, (again["replaced"], sessions))
        session_a = again["session"]["id"]

        cleared = d.call("cookies", {"action": "clear", "space": space, "session": session_a, "lease": lease})
        got, _ = visit(d, fx, space, "app.localhost")
        sessions = d.status(space)["cookieSessions"]
        r.check("clear session A: its cookies gone, B's still sent, entry removed",
                cleared["deleted"] == 8 and cleared["sessionsRemoved"] == [session_a]
                and {"dom_b", "host_b"} <= got and not got & {"dom_a", "host_a", "sess_a"}
                and [s["id"] for s in sessions] == [session_b], (cleared, sorted(got), sessions))
        e = d.call("cookies", {"action": "clear", "space": space, "session": session_a, "lease": lease}, ok=False)
        r.check("clear an unknown session -> COOKIE_SESSION_NOT_FOUND", e["code"] == "COOKIE_SESSION_NOT_FOUND", e)
        cleared = d.call("cookies", {"action": "clear", "space": space, "domains": ["app.localhost"], "lease": lease})
        got, _ = visit(d, fx, space, "app.localhost")
        r.check("clear by domain removes B and its session",
                cleared["deleted"] == 2 and cleared["sessionsRemoved"] == [session_b] and not got
                and d.status(space)["cookieSessions"] == [], (cleared, sorted(got)))

        all_imp = d.call("cookies", {"action": "import", "space": space, "from": from_a, "allDomains": True,
                                     "includeSession": False, "lease": lease})
        r.check("allDomains + includeSession:false: other domains and 127.0.0.1 included, session cookie skipped",
                all_imp["skipped"].get("session") == 1 and "filtered" not in all_imp["skipped"]
                and {"other_a", "ip_a"} <= {c["name"] for c in all_imp["cookies"]}
                and d.status(space)["cookieSessions"][0]["allDomains"] is True, all_imp)
        got, _ = visit(d, fx, space, "127.0.0.1")
        r.check("127.0.0.1 host-only cookie is sent to http://127.0.0.1", got and "ip_a" in got, got)
        cleared = d.call("cookies", {"action": "clear", "space": space, "allDomains": True, "lease": lease})
        lst = d.call("cookies", {"action": "list", "space": space})
        r.check("clear allDomains empties the jar and the sessions",
                cleared["deleted"] >= 9 and lst["total"] == 0 and d.status(space)["cookieSessions"] == [], (cleared, lst))
        d.call("space.release", {"space": space, "lease": lease})
        LEASES.pop(space)

        # --- isolation -----------------------------------------------------------------------
        d.call("cookies", {"action": "import", "space": space, "from": from_a, "domains": ["app.localhost"]})
        other = d.create_space(800, 600)
        got, _ = visit(d, fx, other, "app.localhost")
        r.check("another space has none of the imported cookies",
                not got and d.call("cookies", {"action": "list", "space": other})["total"] == 0
                and d.status(other)["cookieSessions"] == [], sorted(got))

        # --- evidence never records values ---------------------------------------------------
        d.call("evidence", {"space": space, "action": "start"})
        d.call("cookies", {"action": "import", "space": space, "from": from_b, "domains": ["app.localhost"]})
        d.call("cookies", {"action": "list", "space": space})
        exported = d.call("evidence", {"space": space, "action": "export"})
        timeline = pathlib.Path(exported["timeline"]).read_text()
        doc = json.loads(timeline)
        ops = [e.get("op") for e in doc.get("entries", []) if e.get("kind") == "command"]
        steps = [s.get("op") for s in doc["reexecution"]["plan"]["steps"]]
        r.check("evidence records the cookies ops without values and never replays them",
                SECRET_MARK not in timeline and "cookies" in ops and "cookies" not in steps, (ops, steps))

        # --- CLI and MCP -----------------------------------------------------------------------
        code, reply = d.cli("cookies", {"action": "list", "space": space})
        r.check("nautaz cli cookies list", code == 0 and reply.get("ok") and no_values(reply), reply)
        mcp = Mcp(d)
        try:
            is_error, result = mcp.tool("inspect", {"action": "cookies", "space": space, "cookies": {"action": "list"}})
            r.check("mcp inspect cookies list (no values)", not is_error and result["total"] >= 2 and no_values(result), result)
            is_error, result = mcp.tool("act", {"action": "cookies", "space": space, "cookies": {"action": "clear", "allDomains": True}})
            r.check("mcp act cookies clear", not is_error and result["deleted"] >= 2, result)
            reply = mcp.rpc("tools/call", {"name": "inspect", "arguments": {
                "action": "cookies", "space": space, "cookies": {"action": "import", "allDomains": True}}})
            refused = "error" in reply or reply.get("result", {}).get("isError")
            r.check("mcp refuses an import through inspect", refused, reply)
        finally:
            mcp.close()

        d.call("space.close", {"space": space})
        leftovers = [p.name for p in (session.root / "tmp").iterdir() if p.name.startswith("nautaz-import-")]
        r.check("no private copies of the cookie store are left in TMPDIR", not leftovers, leftovers)
    finally:
        d.shutdown()

    # --- default source: env (NAUTAZ_COOKIE_SOURCE_DIR), explicit override, setDefault -------
    config = session.root / "config"
    d = daemon(session, "env", env={"NAUTAZ_COOKIE_SOURCE_DIR": str(a_dir), "NAUTAZ_CONFIG_DIR": str(config)})
    assert d.ready(), d.stderr_path.read_text()
    try:
        default = d.call("cookies", {"action": "default"})
        r.check("default: env dir is the effective source",
                default["effective"] == {"userDataDir": str(a_dir), "profile": "Default", "via": "env"}
                and default["configured"]["via"] == "env" and default["auto"] is None, default)
        sources = d.call("cookies", {"action": "sources"})
        r.check("sources reports the effective default", sources["default"] and sources["default"]["via"] == "env", sources["default"])
        space = d.create_space(800, 600)
        imp = d.call("cookies", {"action": "import", "space": space, "domains": ["app.localhost"]})
        r.check("import without from uses the env default (resolvedFrom.via env)",
                imp["resolvedFrom"]["via"] == "env" and imp["imported"] == 8
                and d.status(space)["cookieSessions"][0]["resolvedFrom"]["via"] == "env", imp["resolvedFrom"])
        imp = d.call("cookies", {"action": "import", "space": space, "from": {"userDataDir": str(b_dir), "profile": "Default"},
                                 "domains": ["app.localhost"]})
        got, _ = visit(d, fx, space, "app.localhost")
        r.check("explicit from beats the default", imp["resolvedFrom"]["via"] == "explicit" and "dom_bd" in got and "dom_a" in got, (imp["resolvedFrom"], sorted(got)))
        e = d.call("cookies", {"action": "setDefault", "from": {"userDataDir": str(session.root / "missing")}}, ok=False)
        r.check("setDefault validates the source exists", e["code"] == "COOKIE_SOURCE_NOT_FOUND", e)
        saved = d.call("cookies", {"action": "setDefault", "from": {"userDataDir": str(b_dir), "profile": "Default"}})
        cfg = config / "cookies.json"
        r.check("setDefault persists cookies.json (0600) and reports that env still wins",
                cfg.is_file() and stat.S_IMODE(cfg.stat().st_mode) == 0o600 and saved["overriddenBy"] == "env"
                and saved["effective"]["via"] == "env" and saved["saved"] == {"userDataDir": str(b_dir), "profile": "Default"}, saved)
    finally:
        d.shutdown()

    d = daemon(session, "config", env={"NAUTAZ_CONFIG_DIR": str(config)})
    assert d.ready(), d.stderr_path.read_text()
    try:
        default = d.call("cookies", {"action": "default"})
        r.check("saved config is the default without env",
                default["effective"] == {"userDataDir": str(b_dir), "profile": "Default", "via": "config"}, default)
        space = d.create_space(800, 600)
        imp = d.call("cookies", {"action": "import", "space": space, "domains": ["app.localhost"]})
        r.check("import without from uses the saved default", imp["resolvedFrom"]["via"] == "config" and imp["imported"] == 1, imp["resolvedFrom"])
        imp = d.call("cookies", {"action": "import", "space": space, "from": {"profile": "Profile 1"}, "domains": ["app.localhost"]})
        r.check("from with only profile keeps the default dir", imp["resolvedFrom"] == {"userDataDir": str(b_dir), "profile": "Profile 1", "via": "explicit"}, imp["resolvedFrom"])
        reset = d.call("cookies", {"action": "setDefault", "reset": True})
        default = d.call("cookies", {"action": "default"})
        r.check("setDefault reset forgets the file; nothing left -> COOKIE_NO_SOURCE",
                reset["reset"] is True and not (config / "cookies.json").exists() and default["effective"] is None
                and default["error"]["code"] == "COOKIE_NO_SOURCE", (reset, default))
    finally:
        d.shutdown()

    d = daemon(session, "flag", args=("--cookie-source", "brave:Default"))
    assert d.ready(), d.stderr_path.read_text()
    try:
        default = d.call("cookies", {"action": "default"})
        r.check("--cookie-source is the configured default (via flag)",
                default["configured"] == {"source": {"browser": "brave", "profile": "Default"}, "via": "flag"}, default)
        space = d.create_space(800, 600)
        e = d.call("cookies", {"action": "import", "space": space, "domains": ["app.localhost"]}, ok=False)
        r.check("flag default not installed -> COOKIE_SOURCE_NOT_FOUND (not silently replaced)", e["code"] == "COOKIE_SOURCE_NOT_FOUND", e)
        imp = d.call("cookies", {"action": "import", "space": space, "from": from_a, "domains": ["app.localhost"]})
        r.check("explicit from beats the flag", imp["resolvedFrom"]["via"] == "explicit", imp["resolvedFrom"])
    finally:
        d.shutdown()

    # Spec 042-C: Windows/macOS offer import only once verified (or as an opt-in preview).
    # A debug build simulates their availability; the readers stay Linux's.
    d = daemon(session, "unverified", env={"NAUTAZ_TEST_COOKIE_PLATFORM": "windows"})
    assert d.ready(), d.stderr_path.read_text()
    try:
        cc = d.call("capabilities").get("cookies", {})
        r.check("042-C unverified platform: capabilities say import off, why, and the alternative",
                cc.get("import") is False and cc.get("importVerified") is False
                and cc["importAvailability"]["reason"] == "unverified-platform"
                and cc["importAvailability"]["alternative"] == "qa-profile"
                and cc.get("previewPlatforms") == ["windows", "macos"]
                and cc.get("unsupportedEncryption") == {"v20": "appBound"}, cc)
        sources = d.call("cookies", {"action": "sources"})
        r.check("042-C sources still answers and carries the import availability",
                sources["import"]["available"] is False and sources["import"]["reason"] == "unverified-platform", sources.get("import"))
        space = d.create_space(800, 600)
        e = d.call("cookies", {"action": "import", "space": space, "from": from_a, "domains": ["app.localhost"]}, ok=False)
        r.check("042-C import -> COOKIE_UNSUPPORTED_PLATFORM with reason and alternative, nothing read",
                e["code"] == "COOKIE_UNSUPPORTED_PLATFORM" and e.get("reason") == "unverified-platform"
                and e.get("alternative") == "qa-profile" and "QA profile" in e["message"], e)
        listed = d.call("cookies", {"action": "list", "space": space})
        r.check("042-C list of a space's cookies still runs", listed.get("total") == 0 and listed.get("values") == "never-returned", listed)
    finally:
        d.shutdown()
    d = daemon(session, "preview", env={"NAUTAZ_TEST_COOKIE_PLATFORM": "windows", "NAUTAZ_COOKIE_IMPORT_PREVIEW": "1"})
    assert d.ready(), d.stderr_path.read_text()
    try:
        cc = d.call("capabilities").get("cookies", {})
        space = d.create_space(800, 600)
        imp = d.call("cookies", {"action": "import", "space": space, "from": from_a, "domains": ["app.localhost"]})
        r.check("042-C preview: import runs and capabilities say it is not verified",
                cc.get("import") is True and cc.get("importVerified") is False
                and cc["importAvailability"]["reason"] == "preview" and imp["imported"] >= 1, (cc.get("importAvailability"), imp.get("imported")))
    finally:
        d.shutdown()

    bad = subprocess.run([str(session.binary), "serve", "--socket", str(session.root / "sockets" / "bad.sock"),
                          "--cookie-source", "firefox"], capture_output=True, text=True, timeout=60, env=session.env(display=False))
    r.check("an invalid --cookie-source fails at startup", bad.returncode != 0 and "INVALID_ARGUMENT" in bad.stderr, bad.stderr[-300:])
    fx.close()


def real(session, r, args):
    """The user's own browser profile: counts only, never values."""
    session.real_home = True
    d = daemon(session, "real")
    assert d.ready(), d.stderr_path.read_text()
    try:
        sources = d.call("cookies", {"action": "sources"})
        installed = [(b["browser"], [p["dir"] for p in b["profiles"]], b["lastUsed"]) for b in sources["browsers"] if b["installed"]]
        print("installed:", installed, "default:", sources.get("default"), flush=True)
        r.check("sources lists the real browser", any(b == args.real_source for b, _, _ in installed), installed)
        space = d.create_space(1280, 800)
        source = {"browser": args.real_source}
        if args.profile:
            source["profile"] = args.profile
        ok, imp = d.try_call("cookies", {"action": "import", "space": space, "from": source, "domains": [args.domain]}, timeout=60)
        if not ok:
            r.check("real import succeeded", False, imp)
            return
        summary = {k: imp[k] for k in ("resolvedFrom", "found", "candidates", "imported", "failed", "skipped", "perDomain", "schemes", "dbVersion")}
        print("real import:", json.dumps(summary), flush=True)
        print("imported names:", sorted({c["name"] for c in imp["cookies"]}), flush=True)
        r.check("real import set every candidate", imp["imported"] > 0 and imp["failed"] == 0, summary)
        lst = d.call("cookies", {"action": "list", "space": space, "domains": [args.domain]})
        r.check("real list matches the import (names only)", lst["matched"] == imp["imported"], {"matched": lst["matched"]})
        if args.check_url:
            d.call("navigate", {"space": space, "url": args.check_url})
            status = wait_until(lambda: (lambda s: s if s["phase"] in ("loaded", "failed") else None)(d.status(space)), 30)
            print("check-url:", {"phase": status and status["phase"], "url": status and status["url"], "title": status and status["title"]}, flush=True)
            r.check("check-url loaded", status and status["phase"] == "loaded", status and status["phase"])
    finally:
        d.shutdown()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    parser.add_argument("--keep", action="store_true")
    parser.add_argument("--real-source", choices=["chrome", "brave", "chromium", "edge", "vivaldi"])
    parser.add_argument("--profile")
    parser.add_argument("--domain")
    parser.add_argument("--check-url")
    args = parser.parse_args()
    if args.real_source and not args.domain:
        parser.error("--real-source needs --domain")
    session = EnvSession(args.binary, "cookies")
    results = Results("cookies-real" if args.real_source else "cookies")
    crashed = None
    try:
        if args.real_source:
            real(session, results, args)
        else:
            synthetic(session, results)
    except Exception as error:  # noqa: BLE001
        import traceback

        traceback.print_exc()
        crashed = error
        results.check(f"gate script completed without exception ({type(error).__name__})", False, str(error))
    finally:
        session.cleanup(keep=args.keep or crashed is not None)
    counts = results.summary()
    sys.exit(1 if counts["FAIL"] else 0)


if __name__ == "__main__":
    main()
