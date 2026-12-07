#!/usr/bin/env python3
"""F29 emulation E2E.

Applies CEF/DevTools emulation per space and verifies navigator, Intl, media
queries, touch, DPR and request headers, then verifies persistence and reset.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  python3 examples/e2e_s2_emulation.py $PWD/target/debug/nautaz --xephyr :9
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

PAGE = """<!doctype html><meta charset="utf-8"><title>Emulation</title>
<button id="seed" type="button" style="position:absolute;left:20px;top:20px;width:100px;height:60px">seed</button>
<pre id="report" style="position:absolute;left:20px;top:100px">loading</pre>
<script>
const report = {
  ua: navigator.userAgent,
  language: navigator.language,
  languages: navigator.languages,
  timezone: Intl.DateTimeFormat().resolvedOptions().timeZone,
  dark: matchMedia('(prefers-color-scheme: dark)').matches,
  reduced: matchMedia('(prefers-reduced-motion: reduce)').matches,
  touch: 'ontouchstart' in window,
  dpr: window.devicePixelRatio,
  width: innerWidth,
  height: innerHeight
};
document.getElementById('report').textContent = JSON.stringify(report);
fetch('/echo').then(r => r.json()).then(server => {
  report.headerUA = server.ua;
  report.headerLanguage = server.acceptLanguage;
  document.getElementById('report').textContent = JSON.stringify(report);
  document.title = JSON.stringify(report);
}).catch(error => {
  document.title = JSON.stringify({error: String(error)});
});
</script>"""


class Fixture(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        path = urllib.parse.urlparse(self.path).path
        if path in ("/emulation", "/emulation2"):
            body = PAGE.encode()
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.end_headers()
            self.wfile.write(body)
        elif path == "/echo":
            body = json.dumps(
                {
                    "ua": self.headers.get("User-Agent"),
                    "acceptLanguage": self.headers.get("Accept-Language"),
                }
            ).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.end_headers()
            self.wfile.write(body)
        else:
            self.send_response(404)
            self.end_headers()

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


def parse_title(title):
    try:
        return json.loads(title)
    except (TypeError, ValueError):
        return None


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    parser.add_argument("--xephyr", metavar="DISPLAY")
    parser.add_argument("--display")
    args = parser.parse_args()

    binary = pathlib.Path(args.binary).resolve()
    session = pathlib.Path(f"/tmp/nautaz-e2e-emulation-{os.getpid()}")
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
            time.sleep(0.2)

        def report(space):
            def ready():
                status = call("status", {"space": space})
                value = parse_title(status.get("title"))
                return value
            return wait_until(ready, 15)

        space = call("space.create", {"viewport": {"width": 800, "height": 600}})["space"]
        applied = call(
            "emulation",
            {
                "space": space,
                "dpr": 2.0,
                "userAgent": "NautazEmulation/1.0 (test)",
                "acceptLanguage": "es-ES,es;q=0.9",
                "timezone": "America/New_York",
                "colorScheme": "dark",
                "reducedMotion": "reduce",
                "touch": True,
            },
        )
        check(
            "emulation reports applied values",
            applied["emulation"]["dpr"] == 2.0
            and applied["emulation"]["userAgent"] == "NautazEmulation/1.0 (test)"
            and applied["emulation"]["colorScheme"] == "dark"
            and applied["emulation"]["touch"] is True,
            applied,
        )
        call("navigate", {"space": space, "url": base + "/emulation"})
        loaded(space)
        first = report(space)
        check("emulation page reports", first is not None, first)
        if first is None:
            raise SystemExit("no emulation report")
        check("userAgent override reaches navigator and header",
              first["ua"] == "NautazEmulation/1.0 (test)"
              and first["headerUA"] == "NautazEmulation/1.0 (test)", first)
        check("acceptLanguage reaches navigator/header",
              first["language"].lower().startswith("es")
              and (first["headerLanguage"] or "").lower().startswith("es"), first)
        check("timezone override", first["timezone"] == "America/New_York", first)
        check("colorScheme and reducedMotion media",
              first["dark"] is True and first["reduced"] is True, first)
        check("touch emulation", first["touch"] is True, first)
        check("dpr and viewport emulation",
              first["dpr"] == 2.0 and first["width"] == 800 and first["height"] == 600, first)
        call("click", {"space": space, "x": 40, "y": 40})
        shot = call("screenshot", {"space": space, "cursor": True})
        check(
            "dpr render dimensions and cursor mapping",
            (shot["width"], shot["height"]) == (800, 600)
            and shot["cursorIncluded"] is True,
            shot,
        )
        # The DPR override pins the size it was set with: `viewport` must re-apply it, or the
        # page keeps laying out at the old width (found while testing nautaz.dev on mobile).
        call("viewport", {"space": space, "viewport": {"width": 1024, "height": 700}})
        call("navigate", {"space": space, "url": base + "/emulation?resized=1"})
        loaded(space)

        def resized_report():
            value = report(space)
            return value if value and value.get("width") == 1024 else None

        resized = wait_until(resized_report, 15) or report(space)
        check("viewport change keeps the emulated dpr and resizes the layout",
              resized is not None and resized["dpr"] == 2.0
              and resized["width"] == 1024 and resized["height"] == 700, resized)
        resized_shot = call("screenshot", {"space": space})
        check("screenshot follows the new viewport under dpr emulation",
              (resized_shot["width"], resized_shot["height"]) == (1024, 700), resized_shot)
        call("viewport", {"space": space, "viewport": {"width": 800, "height": 600}})

        caps = call("capabilities")
        check(
            "capabilities advertises emulation fields",
            all(
                field in caps["emulation"]["supported"]
                for field in [
                    "dpr", "userAgent", "acceptLanguage", "timezone",
                    "colorScheme", "reducedMotion", "touch"
                ]
            ),
            caps,
        )

        other = call("space.create", {"viewport": {"width": 800, "height": 600}})["space"]
        call("emulation", {"space": other, "userAgent": "NautazOther/2.0"})
        call("navigate", {"space": other, "url": base + "/emulation"})
        loaded(other)
        other_report = report(other)
        first_status = call("status", {"space": space})
        check(
            "emulation is isolated per space",
            other_report is not None
            and other_report["ua"] == "NautazOther/2.0"
            and first_status["emulation"]["userAgent"] == "NautazEmulation/1.0 (test)",
            (other_report, first_status),
        )
        call("space.close", {"space": other})

        call("navigate", {"space": space, "url": base + "/emulation2"})
        loaded(space)
        second = report(space)
        check("emulation survives navigation", second is not None and second["ua"] == first["ua"], second)

        status = call("status", {"space": space})
        check("status exposes applied emulation", status["emulation"]["timezone"] == "America/New_York", status)
        call("emulation", {"space": space, "reset": True})
        reset_status = call("status", {"space": space})
        check("reset clears applied emulation",
              reset_status["emulation"]["dpr"] is None
              and reset_status["emulation"]["timezone"] is None
              and reset_status["emulation"]["touch"] is None, reset_status)
        call("reload", {"space": space})
        loaded(space)
        reset_report = report(space)
        check(
            "reset restores default emulation",
            reset_report is not None
            and reset_report["ua"] != "NautazEmulation/1.0 (test)"
            and reset_report["dpr"] != 2.0
            and reset_report["timezone"] != "America/New_York"
            and reset_report["touch"] is False
            and reset_report["reduced"] is False,
            reset_report,
        )

        invalid = call("emulation", {"space": space, "reset": True, "dpr": 1.0}, ok=False)
        check("typed reset validation", invalid["code"] == "INVALID_EMULATION", invalid)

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
    print("PASS F29 emulation")
    shutil.rmtree(session, ignore_errors=True)
    sys.exit(0)


if __name__ == "__main__":
    main()
