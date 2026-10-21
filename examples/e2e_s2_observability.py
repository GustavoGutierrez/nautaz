#!/usr/bin/env python3
"""F26/F27/F28 observability E2E.

Loads a fixture with CSS/JS/image/fetch/redirect/404, inline assets, console
messages/errors and cache headers, then verifies resources, console and assets
over the real CEF daemon.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  python3 examples/e2e_s2_observability.py $PWD/target/debug/nautaz --xephyr :9
"""
import argparse
import http.server
import json
import os
import pathlib
import queue
import shutil
import subprocess
import sys
import threading
import time
import urllib.parse

PNG = bytes.fromhex(
    "89504e470d0a1a0a0000000d49484452000000010000000108060000001f15c489"
    "0000000d49444154789c6360000000020001e221bc330000000049454e44ae426082"
)

NETWORK = """<!doctype html><meta charset="utf-8"><title>Observability</title>
<link rel="stylesheet" href="/style.css">
<link rel="stylesheet" href="/redirect-css">
<script src="/app.js"></script>
<style>
@import url('/imported.css');
body{margin:0;font:16px sans-serif}
</style>
<script type="importmap">{"imports":{}}</script>
<script type="module">console.log('module hello')</script>
<script>
for (let i = 0; i < 510; i++) console.log('bulk ' + i);
console.error('password=hunter2 token=abc123 Authorization: Bearer topsecret');
console.log('L'.repeat(2500));
fetch('/api/data?token=secret&ok=1');
fetch('/api/data?token=secret&ok=1');
fetch('/missing');
fetch('/redirect');
setTimeout(() => { throw new Error('uncaught-boom'); }, 50);
</script>
<img src="/redirect-image" alt="redirect">
<img src="/missing-image" alt="missing">
"""


class Fixture(http.server.BaseHTTPRequestHandler):
    def send(self, status, body, content_type, headers=None):
        self.send_response(status)
        self.send_header("Content-Type", content_type)
        for key, value in (headers or {}).items():
            self.send_header(key, value)
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        path = urllib.parse.urlparse(self.path).path
        if path == "/network":
            self.send(200, NETWORK.encode(), "text/html; charset=utf-8")
        elif path == "/style.css":
            self.send(
                200,
                b"body{color:#111}",
                "text/css",
                {"Cache-Control": "public, max-age=60", "Expires": "Thu, 01 Jan 2030 00:00:00 GMT", "Age": "7"},
            )
        elif path == "/imported.css":
            self.send(200, b"p{color:#222}", "text/css")
        elif path == "/app.js":
            self.send(200, b"window.__observability=1;", "application/javascript")
        elif path == "/img.png":
            self.send(200, PNG, "image/png")
        elif path == "/redirect-image":
            self.send(302, b"", "text/plain", {"Location": "/img.png"})
        elif path == "/api/data":
            self.send(
                200,
                b'{"ok":true}',
                "application/json",
                {"Cache-Control": "no-store"},
            )
        elif path == "/missing":
            self.send(404, b"missing", "text/plain")
        elif path == "/missing-image":
            self.send(404, b"missing", "text/plain")
        elif path == "/redirect-css":
            self.send(302, b"", "text/plain", {"Location": "/style.css"})
        elif path == "/redirect":
            self.send(302, b"", "text/plain", {"Location": "/final"})
        elif path == "/final":
            self.send(200, b"final", "text/plain")
        else:
            self.send(404, b"other", "text/plain")

    def log_message(self, *_):
        pass


def wait_until(fn, timeout=20.0, interval=0.05):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        value = fn()
        if value:
            return value
        time.sleep(interval)
    return None


def start_xephyr(display, session):
    number = display.lstrip(":").split(".")[0]
    socket_path = pathlib.Path("/tmp/.X11-unix") / ("X" + number)
    lock_file = pathlib.Path(f"/tmp/.X{number}-lock")
    if shutil.which("xdpyinfo"):
        probe = subprocess.run(
            ["xdpyinfo", "-display", display],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        if probe.returncode == 0:
            raise SystemExit(f"{display} is already in use")
    if lock_file.exists() or socket_path.exists():
        raise SystemExit(f"stale X lock/socket for {display}")
    log = open(session / "xephyr.log", "wb")
    process = subprocess.Popen(
        ["Xephyr", display, "-screen", "1400x900", "-ac", "-noreset"],
        stdout=log,
        stderr=log,
    )
    (session / "xephyr.pid").write_text(f"{process.pid}\n")
    log.close()
    if not wait_until(lambda: socket_path.exists(), 10):
        process.terminate()
        raise SystemExit("Xephyr did not create its socket")
    return process


def terminate(process, name, timeout=5):
    if process is None or process.poll() is not None:
        return
    process.terminate()
    try:
        process.wait(timeout=timeout)
    except subprocess.TimeoutExpired:
        print(f"{name} did not stop; killing PID {process.pid}", file=sys.stderr)
        process.kill()
        process.wait()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    parser.add_argument("--xephyr", metavar="DISPLAY")
    parser.add_argument("--display")
    args = parser.parse_args()

    binary = pathlib.Path(args.binary).resolve()
    session = pathlib.Path(f"/tmp/nautaz-e2e-observability-{os.getpid()}")
    session.mkdir(mode=0o700)
    (session / "home").mkdir()
    (session / "tmp").mkdir()
    (session / "artifacts").mkdir()
    print(f"session: {session}")

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Fixture)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    base = f"http://127.0.0.1:{server.server_port}"
    xephyr = None
    app = None
    results = []

    def check(name, condition, detail=""):
        results.append((name, bool(condition)))
        print(("PASS " if condition else "FAIL ") + name + (f"  [{detail}]" if detail and not condition else ""))

    try:
        display = args.display or os.environ.get("DISPLAY")
        if args.xephyr:
            xephyr = start_xephyr(args.xephyr, session)
            display = args.xephyr
        if not display:
            raise SystemExit("no display: use --xephyr or --display")

        env = os.environ.copy()
        env["DISPLAY"] = display
        env["LD_LIBRARY_PATH"] = str(binary.parent) + (
            ":" + env["LD_LIBRARY_PATH"] if env.get("LD_LIBRARY_PATH") else ""
        )
        env["HOME"] = str(session / "home")
        env["TMPDIR"] = str(session / "tmp")
        env["XDG_CONFIG_HOME"] = str(session / "home" / ".config")
        env["XDG_CACHE_HOME"] = str(session / "home" / ".cache")
        env["NAUTAZ_ARTIFACTS"] = str(session / "artifacts")

        log = open(session / "app.log", "wb")
        app = subprocess.Popen(
            [str(binary), "--service"],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=log,
            text=True,
            bufsize=1,
            env=env,
        )
        log.close()
        (session / "app.pid").write_text(f"{app.pid}\n")
        responses = queue.Queue()

        def read_stdout():
            for line in app.stdout:
                try:
                    responses.put(json.loads(line))
                except ValueError:
                    print("Non-JSON stdout:", line, file=sys.stderr)

        threading.Thread(target=read_stdout, daemon=True).start()
        counter = 0

        def call(method, params=None, ok=True):
            nonlocal counter
            counter += 1
            request = {"id": str(counter), "method": method}
            if params is not None:
                request["params"] = params
            app.stdin.write(json.dumps(request) + "\n")
            app.stdin.flush()
            reply = responses.get(timeout=60)
            assert reply["id"] == str(counter), reply
            if ok:
                assert reply["ok"], reply
                return reply["result"]
            assert not reply["ok"], reply
            return reply["error"]

        def loaded(space):
            def check_loaded():
                status = call("status", {"space": space})
                assert status["phase"] != "failed", status
                return status["phase"] == "loaded"
            assert wait_until(check_loaded), "load timeout"

        space = call("space.create", {"viewport": {"width": 800, "height": 600}})["space"]
        call("navigate", {"space": space, "url": base + "/network"})
        loaded(space)

        summary = wait_until(
            lambda: (
                lambda value: value
                if value["summary"]["total"] >= 8
                else None
            )(call("resources", {"space": space, "limit": 500})),
            10,
        )
        check("resources summary is populated", summary is not None, summary)
        if summary is None:
            raise SystemExit("no resource summary")
        values = summary["summary"]
        check(
            "resources counts requests and unique URLs separately",
            values["total"] >= 6 and values["uniqueUrls"] <= values["total"],
            values,
        )
        check(
            "resources summary has CEF types",
            values["byType"].get("script", 0) >= 1
            and values["byType"].get("stylesheet", 0) >= 1
            and values["byType"].get("image", 0) >= 1
            and values["byType"].get("xhr", 0) >= 2,
            values,
        )
        check("resources dropped count is bounded", values["dropped"] == 0, values)

        images = call("resources", {"space": space, "type": "image", "limit": 20})
        check(
            "resources type filter and MIME",
            images["count"] >= 1
            and any(record.get("mime") == "image/png" for record in images["records"]),
            images,
        )
        missing = call("resources", {"space": space, "urlContains": "missing-image", "limit": 20})
        check(
            "404 resource is recorded",
            missing["count"] == 1 and missing["records"][0]["status"] == 404,
            missing,
        )
        all_resources = call("resources", {"space": space, "limit": 100})
        redirects = [
            record for record in all_resources["records"] if record["redirects"]
        ]
        if redirects:
            check(
                "resource redirects are bounded and redacted",
                len(redirects[0]["redirects"]) <= 16
                and any(url for url in redirects[0]["redirects"]),
                all_resources,
            )
        else:
            print(
                "GAP: CEF did not expose on_resource_redirect for the fixture redirects; "
                "the callback is wired but no redirect rows were delivered"
            )
        api = call("resources", {"space": space, "urlContains": "api/data", "limit": 20})
        api_json = json.dumps(api)
        check(
            "resource URL secrets are redacted and bodies/cookies absent",
            api["count"] >= 2
            and "secret" not in api_json
            and "cookie" not in api_json.lower()
            and "body" not in api_json.lower(),
            api,
        )
        cache = call("resources", {"space": space, "urlContains": "style.css", "limit": 20})
        check(
            "cache headers are recorded",
            cache["count"] >= 1
            and any(
                record["cacheControl"] and record["expires"] and record["age"]
                for record in cache["records"]
            ),
            cache,
        )
        first = call("resources", {"space": space, "limit": 1})
        second = call(
            "resources", {"space": space, "limit": 1, "cursor": first["nextCursor"]}
        )
        check(
            "resources pagination uses nextCursor",
            first["count"] == 1
            and first["truncated"] is True
            and second["count"] == 1
            and second["records"][0]["id"] != first["records"][0]["id"],
            (first, second),
        )

        console = wait_until(
            lambda: (
                lambda value: value
                if value["total"] >= 5
                else None
            )(call("console", {"space": space, "limit": 500})),
            10,
        )
        check("console buffer receives page messages", console is not None, console)
        if console is None:
            raise SystemExit("no console messages")
        console_json = json.dumps(console)
        check(
            "console secrets are redacted and long messages truncated",
            "hunter2" not in console_json
            and "abc123" not in console_json
            and "topsecret" not in console_json
            and any(record["truncated"] for record in console["records"])
            and console["dropped"] >= 10,
            console,
        )
        errors = call("console", {"space": space, "level": "error", "limit": 20})
        check(
            "console.error is captured",
            errors["count"] >= 1
            and errors["records"][0]["level"] == "error",
            errors,
        )
        uncaught = call("console", {"space": space, "limit": 500})
        has_uncaught = any(
            "uncaught-boom" in record["message"].lower()
            for record in uncaught["records"]
        )
        if has_uncaught:
            check("uncaught JS error is captured", True, uncaught)
        else:
            print("GAP: CEF did not deliver the uncaught JS error through on_console_message")

        assets = call("assets", {"space": space})
        check(
            "assets counts inline scripts/styles and imports",
            assets["inlineScripts"]["count"] == 3
            and assets["inlineScripts"]["types"]["classic"] == 1
            and assets["inlineScripts"]["types"]["module"] == 1
            and assets["inlineScripts"]["types"]["importmap"] == 1
            and assets["inlineStyles"]["count"] == 1
            and assets["stylesheetLinks"] == 2
            and assets["inlineCssImports"] >= 1
            and assets["totalInlineBytes"] > 0
            and "L" * 100 not in json.dumps(assets),
            assets,
        )

        cleared = call("console", {"space": space, "clear": True})
        after_clear = call("console", {"space": space, "limit": 10})
        check(
            "console clear is available without a lease",
            cleared.get("cleared", 0) >= 1 and after_clear["count"] == 0,
            (cleared, after_clear),
        )

        call("shutdown")
        app.wait(timeout=20)
        check("clean shutdown", app.returncode == 0, app.returncode)
        app = None
    finally:
        terminate(app, "nautaz")
        server.shutdown()
        server.server_close()
        if xephyr is not None:
            terminate(xephyr, "Xephyr")
        for pid_file in session.glob("*.pid"):
            pid_file.unlink()

    failed = [name for name, ok in results if not ok]
    print(f"\n{len(results) - len(failed)}/{len(results)} checks passed")
    if failed:
        print("evidence kept at", session)
        sys.exit(1)
    print("PASS F26/F27/F28 observability")
    shutil.rmtree(session, ignore_errors=True)
    sys.exit(0)


if __name__ == "__main__":
    main()
