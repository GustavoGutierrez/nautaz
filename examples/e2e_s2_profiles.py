#!/usr/bin/env python3
"""F53 profile isolation E2E.

Checks:
- two simultaneous default instances get distinct temporary profiles, both initialize,
  create spaces and keep cookies/localStorage isolated;
- temporary profiles are removed after clean shutdown;
- a persistent `--profile DIR` is reported in capabilities, a second process gets
  PROFILE_BUSY naming the path, the directory survives shutdown, and a stale lock file
  from the stopped process does not block a later start;
- NAUTAZ_PROFILE selects a persistent profile.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  python3 examples/e2e_s2_profiles.py $PWD/target/debug/nautaz --xephyr :9

No third-party dependencies. All processes/Xephyr PIDs and logs stay under a private
/tmp/nautaz-e2e-profiles-<pid> session directory and are cleaned on exit.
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

reports = {}
lock = threading.Lock()

PAGES = {
    "/set": """<script>localStorage.k='A';document.cookie='k=A;path=/';
fetch('/report?tag=set&value=ok')</script>set""",
    "/get": """<script>fetch('/report?tag=get&value='+encodeURIComponent(
JSON.stringify({cookie:document.cookie,ls:localStorage.k||null})))</script>get""",
}


class Fixture(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        url = urllib.parse.urlparse(self.path)
        if url.path == "/report":
            query = urllib.parse.parse_qs(url.query)
            with lock:
                reports[query.get("tag", [""])[0]] = query.get("value", [""])[0]
            self.send_response(204)
            self.end_headers()
            return
        body = PAGES.get(url.path, "<title>other</title>other").encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_):
        pass


def wait_until(fn, timeout=15.0, interval=0.05):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        value = fn()
        if value:
            return value
        time.sleep(interval)
    return None


def start_xephyr(display, session):
    number = display.lstrip(":").split(".")[0]
    socket = pathlib.Path("/tmp/.X11-unix") / ("X" + number)
    lock_file = pathlib.Path(f"/tmp/.X{number}-lock")
    probe = (
        subprocess.run(
            ["xdpyinfo", "-display", display],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        if shutil.which("xdpyinfo")
        else None
    )
    if probe is not None and probe.returncode == 0:
        raise SystemExit(f"{display} is already in use")
    if lock_file.exists() or socket.exists():
        raise SystemExit(f"stale X lock/socket for {display}")
    log = open(session / "xephyr.log", "wb")
    process = subprocess.Popen(
        ["Xephyr", display, "-screen", "1400x900", "-ac", "-noreset"],
        stdout=log,
        stderr=log,
    )
    (session / "xephyr.pid").write_text(f"{process.pid}\n")
    log.close()
    if not wait_until(lambda: socket.exists(), 10):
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


class Browser:
    def __init__(self, binary, env, session, name, extra_args=(), stderr_pipe=False):
        self.name = name
        self.stderr_path = session / f"{name}.err"
        self.stderr_handle = None
        if stderr_pipe:
            stderr = subprocess.PIPE
        else:
            self.stderr_handle = open(self.stderr_path, "wb")
            stderr = self.stderr_handle
        self.process = subprocess.Popen(
            [str(binary), "--service", *extra_args],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=stderr,
            text=True,
            bufsize=1,
            env=env,
        )
        (session / f"{name}.pid").write_text(f"{self.process.pid}\n")
        self.responses = queue.Queue()
        threading.Thread(target=self._read, daemon=True).start()
        self.counter = 0

    def _read(self):
        for line in self.process.stdout:
            try:
                self.responses.put(json.loads(line))
            except ValueError:
                print(f"{self.name} non-JSON stdout: {line}", file=sys.stderr)

    def call(self, method, params=None, ok=True, timeout=20):
        self.counter += 1
        request = {"id": str(self.counter), "method": method}
        if params is not None:
            request["params"] = params
        self.process.stdin.write(json.dumps(request) + "\n")
        self.process.stdin.flush()
        reply = self.responses.get(timeout=timeout)
        assert reply["id"] == str(self.counter), reply
        if ok:
            assert reply["ok"], reply
            return reply["result"]
        assert not reply["ok"], reply
        return reply["error"]

    def loaded(self, space):
        def check():
            status = self.call("status", {"space": space})
            assert status["phase"] != "failed", status
            return status["phase"] == "loaded"
        assert wait_until(check), f"{self.name} load timeout"
        time.sleep(0.2)

    def shutdown(self):
        self.call("shutdown")
        self.process.wait(timeout=15)
        if self.stderr_handle:
            self.stderr_handle.close()
        return self.process.returncode


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    parser.add_argument("--xephyr", metavar="DISPLAY")
    parser.add_argument("--display")
    args = parser.parse_args()

    binary = pathlib.Path(args.binary).resolve()
    if not binary.is_file():
        raise SystemExit(f"binary not found: {binary}")
    session = pathlib.Path(f"/tmp/nautaz-e2e-profiles-{os.getpid()}")
    session.mkdir(mode=0o700)
    for name in ("home", "tmp", "artifacts"):
        (session / name).mkdir()
    print(f"session: {session}")

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Fixture)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    base = f"http://127.0.0.1:{server.server_port}"
    xephyr = None
    browsers = []
    results = []

    def check(name, condition, detail=""):
        results.append((name, bool(condition)))
        print(("PASS " if condition else "FAIL ") + name + (f"  [{detail}]" if detail and not condition else ""))

    def env(profile=None):
        value = os.environ.copy()
        value["DISPLAY"] = display
        value["LD_LIBRARY_PATH"] = str(binary.parent) + (
            ":" + value["LD_LIBRARY_PATH"] if value.get("LD_LIBRARY_PATH") else ""
        )
        value["HOME"] = str(session / "home")
        value["TMPDIR"] = str(session / "tmp")
        value["XDG_CONFIG_HOME"] = str(session / "home" / ".config")
        value["XDG_CACHE_HOME"] = str(session / "home" / ".cache")
        value["NAUTAZ_ARTIFACTS"] = str(session / "artifacts")
        value.pop("NAUTAZ_PROFILE", None)
        if profile is not None:
            value["NAUTAZ_PROFILE"] = str(profile)
        return value

    try:
        display = args.display or os.environ.get("DISPLAY")
        if args.xephyr:
            xephyr = start_xephyr(args.xephyr, session)
            display = args.xephyr
        if not display:
            raise SystemExit("no display: use --xephyr or --display")

        # ---- Two simultaneous default instances: unique temporary profiles.
        a = Browser(binary, env(), session, "temp-a")
        b = Browser(binary, env(), session, "temp-b")
        browsers.extend([a, b])
        cap_a = a.call("capabilities")
        cap_b = b.call("capabilities")
        check("two default instances initialize",
              cap_a["engine"] == "cef" and cap_b["engine"] == "cef", (cap_a, cap_b))
        check("default profile mode is temporary",
              cap_a["profileMode"] == "temporary" and cap_b["profileMode"] == "temporary", (cap_a, cap_b))
        check("temporary profile names are unique",
              cap_a["profileName"] != cap_b["profileName"], (cap_a["profileName"], cap_b["profileName"]))
        check("temporary profile does not leak a full path",
              "/" not in cap_a["profileName"] and "/" not in cap_b["profileName"],
              (cap_a["profileName"], cap_b["profileName"]))

        space_a = a.call("space.create", {"viewport": {"width": 400, "height": 300}})["space"]
        space_b = b.call("space.create", {"viewport": {"width": 400, "height": 300}})["space"]
        a.call("navigate", {"space": space_a, "url": base + "/set"})
        a.loaded(space_a)
        check("temp A set cookie/localStorage", wait_until(lambda: reports.get("set") == "ok"))
        b.call("navigate", {"space": space_b, "url": base + "/get"})
        b.loaded(space_b)
        wait_until(lambda: "get" in reports)
        seen = json.loads(reports.get("get", "{}"))
        check("temp B cannot see A cookie/localStorage",
              seen.get("ls") is None and seen.get("cookie") == "", seen)
        check("temp A/B shutdown clean",
              a.shutdown() == 0 and b.shutdown() == 0)
        browsers.remove(a)
        browsers.remove(b)
        temp_stderr = (session / "temp-a.err").read_text()
        check("root_cache_path warning is gone",
              "Please customize CefSettings.root_cache_path" not in temp_stderr, temp_stderr[-500:])

        temp_dirs = list((session / "tmp").glob("nautaz-profile-*"))
        check("temporary profiles removed after clean shutdown", temp_dirs == [], temp_dirs)

        # ---- Persistent profile: one owner, second gets PROFILE_BUSY.
        profile_dir = (session / "persistent").resolve()
        p1 = Browser(binary, env(), session, "persistent-a", extra_args=["--profile", str(profile_dir)])
        browsers.append(p1)
        cap = p1.call("capabilities")
        check("persistent profile selected via --profile",
              cap["profileMode"] == "persistent" and cap["profileName"] == profile_dir.name, cap)
        check("capabilities do not expose full profile path",
              "profilePath" not in cap and str(profile_dir) not in json.dumps(cap), cap)
        space = p1.call("space.create", {"viewport": {"width": 400, "height": 300}})["space"]
        p1.call("navigate", {"space": space, "url": base + "/get"})
        p1.loaded(space)

        p2 = Browser(
            binary,
            env(),
            session,
            "persistent-b",
            extra_args=["--profile", str(profile_dir)],
            stderr_pipe=True,
        )
        try:
            p2.process.wait(timeout=20)
            stderr = p2.process.stderr.read()
        except subprocess.TimeoutExpired:
            p2.process.kill()
            p2.process.wait()
            stderr = p2.process.stderr.read()
        check("second persistent instance fails", p2.process.returncode != 0, p2.process.returncode)
        check("PROFILE_BUSY names the profile path",
              "PROFILE_BUSY" in (stderr or "") and str(profile_dir) in (stderr or ""), stderr)
        check("busy failure is not generic CEF initialize failed",
              "CEF initialize failed" not in (stderr or ""), stderr)

        check("persistent owner shutdown clean", p1.shutdown() == 0)
        browsers.remove(p1)
        check("persistent profile survives shutdown",
              profile_dir.exists() and (profile_dir / ".nautaz-profile.lock").exists())

        lock_text = (profile_dir / ".nautaz-profile.lock").read_text()
        check("lock file records an owner PID", "pid=" in lock_text, lock_text)

        # Stale file with no OS lock is recoverable.
        p3 = Browser(binary, env(), session, "persistent-stale", extra_args=["--profile", str(profile_dir)])
        browsers.append(p3)
        cap = p3.call("capabilities")
        check("stale lock file does not block a new owner",
              cap["profileMode"] == "persistent", cap)
        p3.call("space.create", {"viewport": {"width": 400, "height": 300}})
        check("stale-recovery owner shutdown clean", p3.shutdown() == 0)
        browsers.remove(p3)

        # NAUTAZ_PROFILE environment interface.
        p4 = Browser(binary, env(profile_dir), session, "persistent-env")
        browsers.append(p4)
        cap = p4.call("capabilities")
        check("NAUTAZ_PROFILE selects a persistent profile",
              cap["profileMode"] == "persistent" and cap["profileName"] == profile_dir.name, cap)
        check("env persistent profile shutdown clean", p4.shutdown() == 0)
        browsers.remove(p4)
    finally:
        for browser in browsers:
            terminate(browser.process, browser.name)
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
    print("PASS F53 profile isolation (temp uniqueness, persistent lock, stale recovery)")
    shutil.rmtree(session, ignore_errors=True)
    sys.exit(0)


if __name__ == "__main__":
    main()
