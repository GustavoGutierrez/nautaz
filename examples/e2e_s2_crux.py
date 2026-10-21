#!/usr/bin/env python3
"""F34 CrUX query E2E against a local mock endpoint.

No test ever contacts Google. The mock asserts the API key header only in memory
and never prints it. Tests success, origin/url bodies, cache, internal guard,
allowInternal, no-data, quota, unavailable and malformed responses.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  python3 examples/e2e_s2_crux.py $PWD/target/debug/nautaz --xephyr :9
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

TEST_KEY = "test-crux-key-not-real"


def success_body(request):
    target_key = "url" if "url" in request else "origin"
    metrics = request.get("metrics") or ["largest_contentful_paint"]
    metric_values = {
        name: {
            "percentiles": {"p75": 2500},
            "histogram": [
                {"start": 0, "end": 1000, "density": 0.2},
                {"start": 1000, "end": 2500, "density": 0.8},
            ],
        }
        for name in metrics
    }
    return {
        "record": {
            "key": {target_key: request[target_key]},
            "metrics": metric_values,
            "collectionPeriod": {
                "firstDate": {"year": 2026, "month": 9, "day": 1},
                "lastDate": {"year": 2026, "month": 9, "day": 28},
            },
        }
    }


class MockCrux(http.server.BaseHTTPRequestHandler):
    requests = []

    def send_json(self, status, value):
        body = json.dumps(value).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_POST(self):
        length = int(self.headers.get("Content-Length", "0"))
        raw = self.rfile.read(length)
        try:
            body = json.loads(raw)
        except ValueError:
            body = {}
        MockCrux.requests.append(
            {
                "path": urllib.parse.urlparse(self.path).path,
                "body": body,
                "key": self.headers.get("X-Goog-Api-Key"),
            }
        )
        target = body.get("url") or body.get("origin") or ""
        if target.endswith("/nodata"):
            self.send_json(404, {"error": {"code": 404, "message": "no data"}})
        elif target.endswith("/quota"):
            self.send_json(429, {"error": {"code": 429, "message": "quota"}})
        elif target.endswith("/unavailable"):
            self.send_json(503, {"error": {"code": 503, "message": "try later"}})
        elif target.endswith("/malformed"):
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.end_headers()
            self.wfile.write(b'{"record":')
        else:
            self.send_json(200, success_body(body))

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


class App:
    def __init__(self, binary, env, log_path, pid_path):
        self.log = open(log_path, "wb")
        self.process = subprocess.Popen(
            [str(binary), "--service"],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=self.log,
            text=True,
            bufsize=1,
            env=env,
        )
        self.log.close()
        pathlib.Path(pid_path).write_text(f"{self.process.pid}\n")
        self.responses = queue.Queue()
        threading.Thread(target=self.read, daemon=True).start()
        self.counter = 0

    def read(self):
        for line in self.process.stdout:
            try:
                self.responses.put(json.loads(line))
            except ValueError:
                print("Non-JSON stdout", file=sys.stderr)

    def call(self, method, params=None, ok=True):
        self.counter += 1
        request = {"id": str(self.counter), "method": method}
        if params is not None:
            request["params"] = params
        self.process.stdin.write(json.dumps(request) + "\n")
        self.process.stdin.flush()
        reply = self.responses.get(timeout=60)
        assert reply["id"] == str(self.counter), reply
        if ok:
            assert reply["ok"], reply
            return reply["result"]
        assert not reply["ok"], reply
        return reply["error"]

    def shutdown(self):
        self.call("shutdown")
        self.process.wait(timeout=20)
        return self.process.returncode


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    parser.add_argument("--xephyr", metavar="DISPLAY")
    parser.add_argument("--display")
    args = parser.parse_args()

    binary = pathlib.Path(args.binary).resolve()
    session = pathlib.Path(f"/tmp/nautaz-e2e-crux-{os.getpid()}")
    session.mkdir(mode=0o700)
    (session / "home").mkdir()
    (session / "tmp").mkdir()
    (session / "artifacts").mkdir()
    print(f"session: {session}")

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), MockCrux)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    endpoint = f"http://127.0.0.1:{server.server_port}/query"
    xephyr = None
    app = None
    no_key_app = None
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
        env["NAUTAZ_CRUX_URL"] = endpoint
        env["NAUTAZ_CRUX_API_KEY"] = TEST_KEY

        app = App(binary, env, session / "app.log", session / "app.pid")
        call = app.call

        query = {
            "url": "https://example.com/page?token=secret",
            "formFactor": "DESKTOP",
            "metrics": ["largest_contentful_paint", "cumulative_layout_shift"],
        }
        first = call("crux", query)
        check(
            "CrUX success is field data with collection period and metrics",
            first["fieldData"] is True
            and first["source"] == "crux"
            and first["cached"] is False
            and first["collectionPeriod"]["lastDate"]["day"] == 28
            and first["record"]["metrics"]["largest_contentful_paint"]["percentiles"]["p75"] == 2500
            and len(first["record"]["metrics"]["largest_contentful_paint"]["histogram"]) == 2,
            first,
        )
        check(
            "CrUX API key is sent as a header, never in the body or response",
            MockCrux.requests
            and MockCrux.requests[0]["key"] == TEST_KEY
            and "key" not in MockCrux.requests[0]["body"]
            and TEST_KEY not in json.dumps(first),
            "redacted",
        )
        check(
            "CrUX request body preserves target, formFactor and metrics",
            MockCrux.requests[0]["body"]
            == {
                "url": "https://example.com/page?token=secret",
                "formFactor": "DESKTOP",
                "metrics": ["largest_contentful_paint", "cumulative_layout_shift"],
            },
            "body-redacted",
        )

        count_before_cache = len(MockCrux.requests)
        second = call("crux", query)
        check(
            "CrUX successful response is cached in memory",
            second["cached"] is True and len(MockCrux.requests) == count_before_cache,
            {"cached": second["cached"], "requestsBefore": count_before_cache},
        )
        different = dict(query, formFactor="PHONE")
        changed = call("crux", different)
        check(
            "CrUX cache key includes form factor",
            changed["cached"] is False and len(MockCrux.requests) == count_before_cache + 1,
            {"cached": changed["cached"], "requests": len(MockCrux.requests)},
        )

        origin = call("crux", {"origin": "https://example.org", "formFactor": "TABLET"})
        check(
            "CrUX origin query is supported",
            origin["fieldData"] is True
            and MockCrux.requests[-1]["body"]
            == {"origin": "https://example.org", "formFactor": "TABLET"},
            origin,
        )

        rejected = call("crux", {"url": "http://127.0.0.1:9/"}, ok=False)
        check(
            "CrUX rejects internal URL before any HTTP request",
            rejected["code"] == "CRUX_INTERNAL_URL"
            and len(MockCrux.requests) == count_before_cache + 2,
            rejected,
        )
        internal = call("crux", {"url": "http://127.0.0.1:9/internal", "allowInternal": True})
        check(
            "CrUX allowInternal opts in explicitly",
            internal["fieldData"] is True
            and MockCrux.requests[-1]["body"]["url"] == "http://127.0.0.1:9/internal",
            {"fieldData": internal.get("fieldData")},
        )

        for target, code in [
            ("https://example.com/nodata", "CRUX_NO_DATA"),
            ("https://example.com/quota", "CRUX_QUOTA"),
            ("https://example.com/unavailable", "CRUX_UNAVAILABLE"),
            ("https://example.com/malformed", "CRUX_INVALID_RESPONSE"),
        ]:
            result = call("crux", {"url": target}, ok=False)
            check(
                f"CrUX maps {target.rsplit('/', 1)[-1]} to {code}",
                result["code"] == code and TEST_KEY not in json.dumps(result),
                result,
            )

        # A separate process without the key must fail before touching the endpoint.
        no_key_env = env.copy()
        no_key_env.pop("NAUTAZ_CRUX_API_KEY", None)
        before = len(MockCrux.requests)
        no_key_app = App(
            binary,
            no_key_env,
            session / "app-no-key.log",
            session / "app-no-key.pid",
        )
        missing = no_key_app.call("crux", {"url": "https://example.com/"}, ok=False)
        check(
            "CrUX missing key is typed and never calls the endpoint",
            missing["code"] == "CRUX_NO_API_KEY" and len(MockCrux.requests) == before,
            missing,
        )
        no_key_app.shutdown()
        no_key_app = None

        exit_code = app.shutdown()
        check("clean shutdown", exit_code == 0, exit_code)
        app = None
        logs = (session / "app.log").read_text(errors="replace") + (
            session / "app-no-key.log"
        ).read_text(errors="replace")
        check(
            "CrUX API key never appears in application logs",
            TEST_KEY not in logs,
            "redacted",
        )
    finally:
        terminate(app.process if app else None, "nautaz")
        terminate(no_key_app.process if no_key_app else None, "nautaz-no-key")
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
    print("PASS F34 CrUX field data")
    shutil.rmtree(session, ignore_errors=True)
    sys.exit(0)


if __name__ == "__main__":
    main()
