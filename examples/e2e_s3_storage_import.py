#!/usr/bin/env python3
"""Spec 040: `cookies import` with `include:["localStorage","sessionStorage"]`, real CEF.

The source is real Chromium data without secrets: the installed Google Chrome runs
headless with a throwaway user data dir (`scripts/make-webstorage-fixture.py`) on this
script's local fixture servers (two ports on `localhost`, plus `app.gmx.zz` mapped to
127.0.0.1, a host of the `email` sensitive category) and writes synthetic tokens into
`localStorage`/`sessionStorage`. A synthetic user data dir (`Cookies` in the v24 schema,
`v10`, as in `e2e_s3_cookies.py`) gets a copy of those LevelDB stores.

Checked (spec 040 acceptance): internal SPA page without the login redirect; `storage
list/get` with the imported keys and sensitive ones redacted; default import (no
`include`) unchanged; source in use (LevelDB `LOCK` held, and the live Chrome) read
without changing a byte; `origins` with two ports; `clear session` removes only that
session's keys and cookies; sensitive origin skipped (`SENSITIVE_SKIPPED`) unless
`allowSensitive`; corrupt LevelDB → `STORAGE_SOURCE_UNREADABLE` and nothing imported;
`STORAGE_SPACE_NOT_FRESH`; MCP; no token in any response, the `NAUTAZ_LOG=info` stderr,
the evidence export or the HAR; no temporary copies left.

Usage (headless, no window):
  export LD_LIBRARY_PATH=$PWD/target/debug
  env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s3_storage_import.py $PWD/target/debug/nautaz
"""
import argparse
import fcntl
import hashlib
import importlib.util
import json
import pathlib
import shutil
import sys

from gate_common import Fixture, Mcp, Results, wait_until
from e2e_s3_cookies import EnvSession, cookie, daemon, write_user_data_dir

ROOT = pathlib.Path(__file__).resolve().parent.parent
MARK = "NZSECRET"  # every synthetic secret contains it; it must never leave the space
TOKEN_A = f"{MARK}-local-a-7f3c"
TOKEN_B = f"{MARK}-local-b-91de"
TAB_TOKEN = f"{MARK}-session-a-55aa"
MAIL_TOKEN = f"{MARK}-mail-0c0c"
COOKIE_VALUE = f"{MARK}-cookie-77"

SPEC017_KEYS = {
    "space", "session", "replaced", "resolvedFrom", "found", "candidates", "imported",
    "failed", "skipped", "sensitiveSkipped", "allowSensitive", "perDomain", "cookies",
    "cookiesTruncated", "dbVersion", "schemes", "warnings", "lifetime", "values",
}

APP = """<!doctype html><meta charset="utf-8"><title>app</title><script>
if (!localStorage.getItem("authToken")) { location.replace("/login"); }
</script><body><p id="s">checking</p><script>
document.getElementById("s").textContent = "signed in" +
  (sessionStorage.getItem("tabToken") ? " with tab session" : " without tab session");
</script>"""
LOGIN = "<!doctype html><title>login</title><p>login</p>"


def load_generator():
    spec = importlib.util.spec_from_file_location(
        "make_webstorage_fixture", ROOT / "scripts" / "make-webstorage-fixture.py"
    )
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def pages(generator):
    page = generator.SET_PAGE.decode()
    return {"/set.html": page, "/app/home": APP, "/login": LOGIN}


def tree_hashes(root):
    return {
        str(path.relative_to(root)): hashlib.sha256(path.read_bytes()).hexdigest()
        for path in sorted(root.rglob("*"))
        if path.is_file()
    }


def copy_stores(chrome_profile, target_profile):
    for relative in ("Local Storage/leveldb", "Session Storage"):
        source = chrome_profile / relative
        target = target_profile / relative
        target.mkdir(parents=True, exist_ok=True)
        for path in source.iterdir():
            if path.is_file() and path.name not in ("LOCK", "LOG", "LOG.old"):
                shutil.copyfile(path, target / path.name)
        (target / "LOCK").touch()


def body(session, r, collected):
    generator = load_generator()
    fx_a = Fixture(pages(generator))
    fx_b = Fixture(pages(generator))
    port_a, port_b = fx_a.server.server_port, fx_b.server.server_port
    origin_a, origin_b = f"http://localhost:{port_a}", f"http://localhost:{port_b}"
    sensitive_origin = f"http://app.gmx.zz:{port_a}"
    chrome = shutil.which("google-chrome") or shutil.which("chromium")
    if chrome is None:
        r.gap("a Chromium to generate the source (google-chrome/chromium)", "not installed")
        return
    chrome_dir = session.root / "chrome-ud"
    tabs = [
        f"{origin_a}/set.html?l:authToken={TOKEN_A}&l:theme=dark&l:prefs=ñandú ☃"
        f"&s:tabToken={TAB_TOKEN}&s:shared=x",
        f"{origin_b}/set.html?l:authToken={TOKEN_B}",
        f"{sensitive_origin}/set.html?l:mailToken={MAIL_TOKEN}",
    ]
    process, _ = generator.generate(tabs, chrome_dir, chrome, maps=["app.gmx.zz"], serve_pages=False)
    try:
        run(session, r, collected, fx_a, fx_b, origin_a, origin_b, chrome_dir)
    finally:
        generator.stop(process)
        fx_a.close()
        fx_b.close()


def run(session, r, collected, fx_a, fx_b, origin_a, origin_b, chrome_dir):
    source = session.root / "sources" / "s"
    write_user_data_dir(source, {"Default": ("Synthetic", [cookie("localhost", "sid_cookie", COOKIE_VALUE)])})
    copy_stores(chrome_dir / "Default", source / "Default")
    source2 = session.root / "sources" / "s2"
    shutil.copytree(source, source2)
    from_s = {"userDataDir": str(source), "profile": "Default"}
    from_s2 = {"userDataDir": str(source2), "profile": "Default"}

    d = daemon(session, "a", env={"NAUTAZ_LOG": "info"})
    assert d.ready(), d.stderr_path.read_text()

    def call(method, params=None, ok=True):
        result = d.call(method, params, ok=ok)
        collected.append(result)
        return result

    try:
        caps = call("capabilities")["cookies"]
        r.check("capabilities.cookies advertises include and the web storage rules",
                caps.get("include") == ["cookies", "localStorage", "sessionStorage"]
                and caps["webStorage"]["areaQuotaBytes"] == 10 * 1024 * 1024
                and caps["webStorage"]["loadInto"] == "fresh-space", caps)

        # ---- AC3: no include = the spec 017 response, unchanged ----
        plain_space = d.create_space(600, 400)
        plain = call("cookies", {"action": "import", "space": plain_space, "from": from_s, "domains": ["localhost"]})
        r.check("AC3 default import: exactly the spec 017 keys, no web storage blocks",
                set(plain) == SPEC017_KEYS and plain["imported"] == 1
                and "localStorage" not in plain["session"], sorted(plain))

        # ---- AC4: source in use (LOCK held) is read without changing a byte ----
        locks = []
        for relative in ("Local Storage/leveldb/LOCK", "Session Storage/LOCK"):
            handle = open(source / "Default" / relative, "a+b")
            fcntl.lockf(handle, fcntl.LOCK_EX | fcntl.LOCK_NB)
            locks.append(handle)
        before = tree_hashes(source)

        # ---- AC1/AC2: import everything into a fresh space, open the internal page ----
        space = d.create_space(900, 600)
        call("evidence", {"space": space, "action": "start"})
        imp = call("cookies", {"action": "import", "space": space, "from": from_s, "domains": ["localhost"],
                               "include": ["cookies", "localStorage", "sessionStorage"]})
        local, sess = imp.get("localStorage", {}), imp.get("sessionStorage", {})
        print("import:", json.dumps({k: imp.get(k) for k in ("imported", "include", "localStorage", "sessionStorage")}), flush=True)
        r.check("AC1 import: cookies plus localStorage of both ports and sessionStorage of A",
                imp["imported"] == 1 and imp["include"] == ["cookies", "localStorage", "sessionStorage"]
                and local.get("origins") == sorted([origin_a, origin_b]) and local.get("items") == 4
                and local.get("skipped") == {"filtered": 1} and sess.get("origins") == [origin_a]
                and sess.get("items") == 2 and local.get("bytes", 0) > 0, imp)
        r.check("AC4 source with LOCK held: read, and its files are byte-identical afterwards",
                tree_hashes(source) == before, "hashes differ")
        for handle in locks:
            handle.close()
        session_1 = imp["session"]["id"]
        r.check("AC6 session lists web storage counts, never keys or values",
                imp["session"].get("localStorage") == {"origins": sorted([origin_a, origin_b]), "items": 4}
                and imp["session"].get("sessionStorage") == {"origins": [origin_a], "items": 2}
                and "authToken" not in json.dumps(imp["session"]), imp["session"])
        status = call("status", {"space": space})
        r.check("fresh after the seed: no URL, no seed URL, no history",
                status.get("url", "") in ("", "about:blank") and "__nautaz_state__" not in json.dumps(status)
                and status.get("canGoBack") is False, {k: status.get(k) for k in ("url", "navigationId", "canGoBack")})
        # A second session (another source dir) owns origin B's key afterwards.
        imp2 = call("cookies", {"action": "import", "space": space, "from": from_s2, "domains": ["localhost"],
                                "include": ["localStorage"], "origins": [origin_b]})
        r.check("AC5 origins narrows to one port (the other port's items are filtered)",
                imp2["localStorage"]["origins"] == [origin_b] and imp2["localStorage"]["items"] == 1
                and imp2["localStorage"]["skipped"].get("filtered") == 4 and imp2["imported"] == 0
                and "sessionStorage" not in imp2, imp2)
        session_2 = imp2["session"]["id"]
        sessions = {s["id"]: s for s in call("status", {"space": space})["cookieSessions"]}
        r.check("the later import owns the shared key (session 1 keeps 3 localStorage items)",
                sessions[session_1]["localStorage"]["items"] == 3 and sessions[session_2]["localStorage"]["items"] == 1,
                sessions)

        hits_login = len(fx_a.hits("/login"))
        d.goto(space, f"{origin_a}/app/home")
        expect = call("expect", {"space": space, "assert": {"kind": "text", "text": "signed in with tab session"}})
        status = call("status", {"space": space})
        sent = fx_a.hits("/app/home")[-1]["headers"].get("Cookie", "")
        r.check("AC1 internal page shows signed in (localStorage + sessionStorage), no login redirect",
                expect.get("passed", True) is not False and status["url"].endswith("/app/home")
                and len(fx_a.hits("/login")) == hits_login, {"expect": expect, "url": status["url"]})
        r.check("AC1 the imported cookie is sent", "sid_cookie=" in sent, sent.replace(COOKIE_VALUE, "<value>"))

        listed = call("storage", {"space": space, "action": "list"})
        by_key = {item["key"]: item for item in listed.get("items", [])}
        r.check("AC2 storage list shows the imported keys, authToken marked sensitive",
                {"authToken", "theme", "prefs"} <= set(by_key) and by_key["authToken"].get("sensitive") is True
                and "bytes" not in by_key["authToken"], listed)
        got = call("storage", {"space": space, "action": "get", "keys": ["authToken", "theme", "prefs"]})
        text = json.dumps(got, ensure_ascii=False)
        r.check("AC2 storage get redacts the token and returns plain values",
                TOKEN_A not in text and "dark" in text and "ñandú ☃" in text, got)
        listed_s = call("storage", {"space": space, "action": "list", "area": "session"})
        keys_s = {item["key"]: item for item in listed_s.get("items", [])}
        r.check("AC2 sessionStorage list shows tabToken (sensitive) and shared",
                keys_s.get("tabToken", {}).get("sensitive") is True and "shared" in keys_s, listed_s)

        # ---- AC6: clear one session: only its keys (and cookies) go ----
        call("storage", {"space": space, "action": "set", "items": {"pageOwn": "kept"}})
        cleared = call("cookies", {"action": "clear", "space": space, "session": session_1})
        r.check("AC6 clear session reports the removed web storage keys",
                cleared["deleted"] == 1 and cleared.get("storageRemoved") == {"localStorage": 3, "sessionStorage": 2, "failed": 0},
                cleared)
        d.goto(space, f"{origin_a}/login")
        after = {item["key"] for item in call("storage", {"space": space, "action": "list"}).get("items", [])}
        after_s = {item["key"] for item in call("storage", {"space": space, "action": "list", "area": "session"}).get("items", [])}
        jar = call("cookies", {"action": "list", "space": space})
        r.check("AC6 session 1 keys and cookie gone; the page's own key stays",
                after == {"pageOwn"} and after_s == set() and jar["matched"] == 0, {"local": after, "session": after_s})
        d.goto(space, f"{origin_b}/login")
        after_b = {item["key"] for item in call("storage", {"space": space, "action": "list"}).get("items", [])}
        r.check("AC6 the other session's key (origin B) is untouched", after_b == {"authToken"}, after_b)
        sessions = [s["id"] for s in call("status", {"space": space})["cookieSessions"]]
        r.check("AC6 only session 2 remains", sessions == [session_2], sessions)
        # Clearing from another origin's page: origin B has no frame in the navigated
        # space, so DevTools cannot reach it; the key stays pending with its session.
        d.goto(space, f"{origin_a}/login")
        cleared2 = call("cookies", {"action": "clear", "space": space, "session": session_2})
        pending = call("status", {"space": space})["cookieSessions"]
        r.check("AC6 an origin without a frame stays pending (session kept with that key)",
                cleared2.get("storageRemoved") == {"localStorage": 0, "sessionStorage": 0, "failed": 1,
                                                   "pendingOrigins": [origin_b]}
                and cleared2["sessionsRemoved"] == [] and len(pending) == 1
                and pending[0]["localStorage"] == {"origins": [origin_b], "items": 1}, {"cleared": cleared2, "sessions": pending})
        d.goto(space, f"{origin_b}/login")
        cleared3 = call("cookies", {"action": "clear", "space": space, "session": session_2})
        after_b = {item["key"] for item in call("storage", {"space": space, "action": "list"}).get("items", [])}
        r.check("AC6 clearing again from a page of that origin removes it and the session",
                cleared3.get("storageRemoved") == {"localStorage": 1, "sessionStorage": 0, "failed": 0}
                and cleared3["sessionsRemoved"] == [session_2] and after_b == set()
                and call("status", {"space": space}).get("cookieSessions", []) == [], {"cleared": cleared3, "left": sorted(after_b)})
        har = call("har", {"space": space})
        collected.append(pathlib.Path(har["path"]).read_text() if har.get("path") else har)

        # ---- not fresh ----
        e = call("cookies", {"action": "import", "space": space, "from": from_s, "domains": ["localhost"],
                             "include": ["localStorage"]}, ok=False)
        r.check("a navigated space refuses web storage with STORAGE_SPACE_NOT_FRESH",
                e["code"] == "STORAGE_SPACE_NOT_FRESH", e)

        # ---- AC7: sensitive origin ----
        s_space = d.create_space(400, 300)
        skipped = call("cookies", {"action": "import", "space": s_space, "from": from_s, "domains": ["gmx.zz"],
                                   "include": ["localStorage"]})
        codes = [w["code"] for w in skipped.get("warnings", [])]
        r.check("AC7 sensitive origin skipped: sensitive count, SENSITIVE_SKIPPED, no session",
                skipped["localStorage"]["items"] == 0 and skipped["localStorage"]["skipped"].get("sensitive") == 1
                and skipped["sensitiveSkipped"] == {"email": 1} and codes == ["SENSITIVE_SKIPPED"]
                and skipped["session"] is None, skipped)
        allowed = call("cookies", {"action": "import", "space": s_space, "from": from_s, "domains": ["gmx.zz"],
                                   "include": ["localStorage"], "allowSensitive": ["email"]})
        r.check("AC7 allowSensitive imports it (SENSITIVE_IMPORTED)",
                allowed["localStorage"]["origins"] == [f"http://app.gmx.zz:{fx_a.server.server_port}"]
                and allowed["localStorage"]["items"] == 1
                and [w["code"] for w in allowed["warnings"]] == ["SENSITIVE_IMPORTED"], allowed)

        # ---- AC8: corrupt store: typed error, nothing imported ----
        bad = session.root / "sources" / "bad"
        shutil.copytree(source, bad)
        store = bad / "Default" / "Local Storage" / "leveldb"
        (store / "CURRENT").write_text("MANIFEST-000077\n")
        (store / "MANIFEST-000077").write_bytes(b"\x00garbage, not a manifest" * 4)
        b_space = d.create_space(400, 300)
        e = call("cookies", {"action": "import", "space": b_space, "from": {"userDataDir": str(bad), "profile": "Default"},
                             "domains": ["localhost"], "include": ["cookies", "localStorage"]}, ok=False)
        jar = call("cookies", {"action": "list", "space": b_space})
        r.check("AC8 corrupt LevelDB -> STORAGE_SOURCE_UNREADABLE with the profile path",
                e["code"] == "STORAGE_SOURCE_UNREADABLE" and str(bad / "Default") in e["message"], e)
        r.check("AC8 nothing imported (no cookie, no session)",
                jar["total"] == 0 and call("status", {"space": b_space}).get("cookieSessions", []) == [], jar)
        e = call("cookies", {"action": "import", "space": b_space, "from": from_s, "domains": ["localhost"],
                             "include": ["indexedDb"]}, ok=False)
        r.check("indexedDb is refused with INVALID_ARGUMENT", e["code"] == "INVALID_ARGUMENT" and "IndexedDB" in e["message"], e)

        # ---- AC4b: the live Chrome profile (browser running) ----
        live_space = d.create_space(400, 300)
        live = call("cookies", {"action": "import", "space": live_space,
                                "from": {"userDataDir": str(chrome_dir), "profile": "Default"},
                                "domains": ["localhost"], "include": ["localStorage", "sessionStorage"]})
        r.check("AC4 the profile of a running Chrome is read (its LOCK is held by Chrome)",
                live["localStorage"]["items"] == 4 and live["sessionStorage"]["items"] == 2, live)

        # ---- MCP ----
        mcp = Mcp(d)
        try:
            m_space = d.create_space(400, 300)
            is_error, reply = mcp.tool("act", {"action": "cookies", "space": m_space, "cookies": {
                "action": "import", "from": from_s, "domains": ["localhost"],
                "include": ["sessionStorage"], "origins": [origin_a]}})
            collected.append(reply)
            r.check("MCP act cookies import with include/origins",
                    not is_error and reply.get("sessionStorage", {}).get("items") == 2, reply)
        finally:
            mcp.close()

        # ---- redaction: responses, evidence, logs ----
        exported = call("evidence", {"space": space, "action": "export"})
        evidence_dir = pathlib.Path(exported.get("dir") or exported.get("path") or "")
        if evidence_dir.is_file():
            evidence_dir = evidence_dir.parent
        evidence_text = "".join(
            p.read_text(errors="replace") for p in evidence_dir.rglob("*") if p.is_file() and p.suffix in (".json", ".html")
        ) if evidence_dir.is_dir() else ""
        ops = json.loads((evidence_dir / "timeline.json").read_text()).get("entries", []) if evidence_dir.is_dir() else []
        r.check("evidence recorded the import", any(e.get("op") == "cookies" for e in ops), [e.get("op") for e in ops])
        activity = call("activity", {"space": space})
        d.shutdown()
        stderr = d.stderr_path.read_text(errors="replace")
        blob = json.dumps(collected, ensure_ascii=False) + json.dumps(activity) + evidence_text + stderr
        r.check("no token in responses, activity, evidence export, HAR or the info log",
                MARK not in blob, [w for w in (TOKEN_A, TOKEN_B, TAB_TOKEN, MAIL_TOKEN, COOKIE_VALUE) if w in blob])
        leftovers = [p.name for p in (session.root / "tmp").iterdir() if p.name.startswith("nautaz-import-")]
        r.check("no private copies left in TMPDIR", leftovers == [], leftovers)
    finally:
        d.shutdown()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    parser.add_argument("--keep", action="store_true")
    args = parser.parse_args()
    session = EnvSession(args.binary, "storage-import")
    results = Results("storage-import")
    collected = []
    crashed = None
    try:
        body(session, results, collected)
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
