#!/usr/bin/env python3
"""F33 local metrics E2E.

Loads a fixture with CSS, a delayed script and a delayed fetch, then verifies
navigation/paint/LCP/CLS/INP validity flags and PerformanceResourceTiming
entries over the real CEF daemon. No interaction is performed.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  python3 examples/e2e_s2_metrics.py $PWD/target/debug/nautaz --xephyr :9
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

PAGE = """<!doctype html><meta charset="utf-8"><title>Metrics</title>
<link rel="stylesheet" href="/style.css">
<style>body{margin:0;font:18px sans-serif}h1{font-size:48px}</style>
<h1>Metrics fixture</h1>
<p>Navigation and paint timing without any interaction.</p>
<img src="/image.png?token=secret" width="400" height="200" alt="metrics">
<script src="/slow.js"></script>
<script>fetch('/api/slow?token=secret');</script>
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
        if path == "/metrics":
            self.send(200, PAGE.encode(), "text/html; charset=utf-8")
        elif path == "/style.css":
            self.send(200, b"body{color:#111}p{color:#333}", "text/css")
        elif path == "/slow.js":
            time.sleep(0.25)
            self.send(200, b"window.__metrics_slow=1;", "application/javascript")
        elif path == "/api/slow":
            time.sleep(0.15)
            self.send(200, b'{"ok":true}', "application/json")
        elif path == "/image.png":
            time.sleep(0.05)
            self.send(200, PNG, "image/png")
        else:
            self.send(404, b"missing", "text/plain")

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
    session = pathlib.Path(f"/tmp/nautaz-e2e-metrics-{os.getpid()}")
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

        space = call("space.create", {"viewport": {"width": 900, "height": 700}})["space"]
        call("navigate", {"space": space, "url": base + "/metrics"})
        loaded(space)

        report = None

        def metrics_ready():
            nonlocal report
            report = call("metrics", {"space": space, "scope": "all", "limit": 100})
            entries = report.get("resources", {}).get("entries", [])
            return report if len(entries) >= 4 else None

        report = wait_until(metrics_ready, 10)
        check("metrics report is available", report is not None, report)
        if report is None:
            raise SystemExit("metrics unavailable")

        check(
            "metrics is explicitly local lab data, not field data",
            report["lab"] is True
            and report["fieldData"] is False
            and "crux" not in json.dumps(report).lower(),
            report,
        )
        metrics = {metric["name"]: metric for metric in report["metrics"]}
        print(
            "metric summary:",
            json.dumps(
                {
                    name: {
                        "available": metrics[name]["available"],
                        "valid": metrics[name]["valid"],
                        "value": metrics[name]["value"],
                        "reason": metrics[name].get("reason"),
                    }
                    for name in ("ttfb", "fcp", "lcp", "cls", "inp")
                    if name in metrics
                },
                sort_keys=True,
            ),
        )
        check(
            "every metric carries name/value/unit/source/window/available/valid",
            all(
                {"name", "value", "unit", "source", "window", "available", "valid"}
                <= set(metric)
                for metric in report["metrics"]
            ),
            report["metrics"],
        )
        check(
            "navigation timing has TTFB, DOMContentLoaded and load",
            all(metrics[name]["valid"] for name in ("ttfb", "domContentLoaded", "load"))
            and all(metrics[name]["value"] >= 0 for name in ("ttfb", "domContentLoaded", "load")),
            {name: metrics.get(name) for name in ("ttfb", "domContentLoaded", "load")},
        )
        check(
            "navigation transfer sizes and protocol are reported",
            metrics["transferSize"]["valid"]
            and metrics["encodedBodySize"]["valid"]
            and metrics["decodedBodySize"]["valid"]
            and metrics["protocol"]["valid"],
            {name: metrics.get(name) for name in ("transferSize", "encodedBodySize", "decodedBodySize", "protocol")},
        )
        check("first paint and FCP are reported", metrics["fcp"]["valid"], metrics.get("fcp"))
        check("LCP is reported with a valid value", metrics["lcp"]["valid"], metrics.get("lcp"))
        check(
            "CLS is valid or explicitly marked unavailable",
            metrics["cls"]["valid"] or metrics["cls"].get("reason"),
            metrics.get("cls"),
        )
        check(
            "INP is unavailable with reason no interaction",
            metrics["inp"]["available"] is False
            and metrics["inp"]["valid"] is False
            and metrics["inp"]["value"] is None
            and metrics["inp"]["reason"] == "no interaction",
            metrics.get("inp"),
        )
        if "jsHeapUsed" in metrics:
            check(
                "JS heap metrics are marked Chrome-only performance.memory",
                metrics["jsHeapUsed"]["source"] == "performance.memory"
                and metrics["jsHeapTotal"]["source"] == "performance.memory"
                and metrics["jsHeapUsed"]["valid"],
                {name: metrics.get(name) for name in ("jsHeapUsed", "jsHeapTotal")},
            )
        else:
            print("GAP: performance.memory is not exposed by this CEF build; heap metrics omitted")
        check(
            "environment metrics expose DPR, viewport and visibility",
            metrics["dpr"]["valid"]
            and metrics["viewportWidth"]["valid"]
            and metrics["viewportHeight"]["valid"]
            and metrics["visibilityState"]["valid"],
            {name: metrics.get(name) for name in ("dpr", "viewportWidth", "viewportHeight", "visibilityState")},
        )

        resources = report["resources"]
        entries = resources["entries"]
        check(
            "performance resource timings are bounded and reported",
            resources["count"] == len(entries)
            and resources["total"] >= len(entries)
            and resources["limit"] == 100
            and resources["truncated"] is False
            and resources["summary"]["total"] >= len(entries),
            resources,
        )
        check(
            "resource timings expose duration and size fields",
            all(
                {"name", "startTime", "duration", "transferSize", "encodedBodySize", "decodedBodySize", "initiatorType"}
                <= set(entry)
                for entry in entries
            )
            and all(entry["duration"] >= 0 for entry in entries),
            entries[:2],
        )
        slow = [entry for entry in entries if "/slow.js" in entry["name"]]
        check(
            "delayed script timing is non-zero",
            slow
            and slow[0]["duration"] >= 100
            and slow[0]["transferSize"] >= 0
            and slow[0]["initiatorType"] == "script",
            slow,
        )
        check(
            "resource URLs are redacted",
            "secret" not in json.dumps(resources).lower()
            and all("redacted" in entry["name"].lower() or "token=" not in entry["name"] for entry in entries),
            resources,
        )

        bounded = call("metrics", {"space": space, "scope": "resources", "limit": 1})
        check(
            "metrics resource limit truncates",
            bounded["resources"]["count"] == 1
            and bounded["resources"]["total"] >= 2
            and bounded["resources"]["truncated"] is True
            and "metrics" not in bounded,
            bounded,
        )
        page_only = call("metrics", {"space": space, "scope": "page"})
        check("page scope omits resources", "resources" not in page_only, page_only)
        future = call("metrics", {"space": space, "scope": "resources", "since": 10**12})
        check("since filters resource timings", future["resources"]["count"] == 0, future["resources"])
        bad_scope = call("metrics", {"space": space, "scope": "bogus"}, ok=False)
        check("invalid metric scope is typed", bad_scope["code"] == "INVALID_METRIC_SCOPE", bad_scope)
        bad_limit = call("metrics", {"space": space, "limit": 0}, ok=False)
        check("invalid metrics limit is typed", bad_limit["code"] == "INVALID_ARGUMENT", bad_limit)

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
    print("PASS F33 local lab metrics")
    shutil.rmtree(session, ignore_errors=True)
    sys.exit(0)


if __name__ == "__main__":
    main()
