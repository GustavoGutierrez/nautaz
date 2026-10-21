#!/usr/bin/env python3
"""F16 daemon/CLI and F20 lease E2E.

Checks:
- `nautaz serve` over a Unix socket with a persistent profile;
- separate `nautaz cli` invocations reuse the same space;
- CLI stdout is one valid JSON document and works without DISPLAY;
- lease claim/required/mismatch/busy/release/expiry via separate clients;
- `space.close` is lease-gated;
- `shutdown` responds, exits 0 and removes the socket;
- a missing daemon yields a connection error, a stale socket yields SOCKET_STALE,
  and a second serve on a live socket yields SOCKET_BUSY.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  python3 examples/e2e_s2_cli.py $PWD/target/debug/nautaz --xephyr :9
"""
import argparse
import http.server
import json
import os
import pathlib
import shutil
import socket
import stat
import subprocess
import sys
import threading
import time

PAGE = """<!doctype html><meta charset="utf-8"><title>One</title><p>One page</p>"""


class Fixture(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        body = PAGE.encode()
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
    if not binary.is_file():
        raise SystemExit(f"binary not found: {binary}")
    session = pathlib.Path(f"/tmp/nautaz-e2e-cli-{os.getpid()}")
    session.mkdir(mode=0o700)
    (session / "home").mkdir()
    (session / "tmp").mkdir()
    socket_dir = session / "sockets"
    socket_path = socket_dir / "nautaz.sock"
    profile = session / "profile"
    print(f"session: {session}")

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Fixture)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    base = f"http://127.0.0.1:{server.server_port}"
    xephyr = None
    serve = None
    results = []

    def check(name, condition, detail=""):
        results.append((name, bool(condition)))
        print(("PASS " if condition else "FAIL ") + name + (f"  [{detail}]" if detail and not condition else ""))

    def env(with_display=True):
        value = os.environ.copy()
        if with_display and display:
            value["DISPLAY"] = display
        if with_display is False:
            value.pop("DISPLAY", None)
        value["LD_LIBRARY_PATH"] = str(binary.parent) + (
            ":" + value["LD_LIBRARY_PATH"] if value.get("LD_LIBRARY_PATH") else ""
        )
        value["HOME"] = str(session / "home")
        value["TMPDIR"] = str(session / "tmp")
        value["XDG_CONFIG_HOME"] = str(session / "home" / ".config")
        value["XDG_CACHE_HOME"] = str(session / "home" / ".cache")
        value.pop("NAUTAZ_PROFILE", None)
        return value

    def cli(method, params=None, ok=True, cli_env=None):
        command = [str(binary), "cli", method]
        if params is not None:
            command.append(json.dumps(params))
        command.extend(["--socket", str(socket_path)])
        completed = subprocess.run(
            command,
            capture_output=True,
            text=True,
            timeout=25,
            env=cli_env or env(),
        )
        lines = completed.stdout.strip().splitlines()
        assert len(lines) == 1, f"stdout must be one JSON line: {completed.stdout!r} stderr={completed.stderr!r}"
        reply = json.loads(lines[0])
        if ok:
            assert completed.returncode == 0, (completed.returncode, reply, completed.stderr)
            assert reply["ok"] is True, reply
        else:
            assert completed.returncode != 0, (completed.returncode, reply)
            assert reply["ok"] is False, reply
        return reply

    try:
        display = args.display or os.environ.get("DISPLAY")
        if args.xephyr:
            xephyr = start_xephyr(args.xephyr, session)
            display = args.xephyr
        if not display:
            raise SystemExit("no display: use --xephyr or --display")

        stdout_path = session / "serve.stdout"
        stderr_path = session / "serve.stderr"
        with open(stdout_path, "wb") as stdout, open(stderr_path, "wb") as stderr:
            serve = subprocess.Popen(
                [
                    str(binary),
                    "serve",
                    "--socket",
                    str(socket_path),
                    "--profile",
                    str(profile),
                ],
                stdin=subprocess.DEVNULL,
                stdout=stdout,
                stderr=stderr,
                env=env(),
            )
        (session / "serve.pid").write_text(f"{serve.pid}\n")
        assert wait_until(lambda: socket_path.exists(), 20), "serve socket timeout"
        check("socket is 0600", stat.S_IMODE(socket_path.stat().st_mode) == 0o600,
              oct(stat.S_IMODE(socket_path.stat().st_mode)))
        check("socket parent is 0700", stat.S_IMODE(socket_dir.stat().st_mode) == 0o700,
              oct(stat.S_IMODE(socket_dir.stat().st_mode)))

        capabilities = cli("capabilities")
        check("CLI capabilities", capabilities["result"]["engine"] == "cef", capabilities)
        check("serve uses persistent profile",
              capabilities["result"]["profileMode"] == "persistent", capabilities["result"])
        check("capabilities include lease commands",
              "space.claim" in capabilities["result"]["commands"]
              and "space.release" in capabilities["result"]["commands"], capabilities["result"])

        # CLI does not need a display (it never initializes CEF).
        no_display = cli("capabilities", cli_env=env(with_display=False))
        check("CLI works without DISPLAY", no_display["ok"] is True, no_display)

        concurrent = [
            subprocess.Popen(
                [str(binary), "cli", "capabilities", "--socket", str(socket_path)],
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                text=True,
                env=env(),
            )
            for _ in range(2)
        ]
        concurrent_ok = True
        for process in concurrent:
            stdout, _ = process.communicate(timeout=20)
            try:
                concurrent_ok = concurrent_ok and process.returncode == 0 and json.loads(stdout)["ok"] is True
            except (ValueError, KeyError):
                concurrent_ok = False
        check("two concurrent CLI clients", concurrent_ok)

        # A live second serve must not steal the socket.
        competing = subprocess.run(
            [str(binary), "serve", "--socket", str(socket_path)],
            capture_output=True,
            text=True,
            timeout=25,
            env=env(),
        )
        check("live socket -> SOCKET_BUSY",
              competing.returncode != 0 and "SOCKET_BUSY" in competing.stderr, competing.stderr)

        space = cli("space.create", {"viewport": {"width": 400, "height": 300}})["result"]["space"]
        cli("navigate", {"space": space, "url": base + "/one"})
        loaded = wait_until(
            lambda: (lambda r: r if r["result"]["phase"] == "loaded" else None)(
                cli("status", {"space": space})
            ),
            15,
        )
        check("separate CLI calls reuse the space", loaded and loaded["result"]["url"] == base + "/one", loaded)

        # Lease: A owns, B cannot mutate.
        claim = cli("space.claim", {"space": space, "owner": "agent-a"})["result"]
        token = claim["lease"]
        check("claim returns token/owner/expiry",
              isinstance(token, str) and claim["owner"] == "agent-a" and claim["expiresAt"] > 0, claim)
        busy = cli("space.claim", {"space": space, "owner": "agent-b"}, ok=False)
        check("second claim -> LEASE_BUSY", busy["error"]["code"] == "LEASE_BUSY", busy)

        required = cli("navigate", {"space": space, "url": base + "/one"}, ok=False)
        check("mutation without lease -> LEASE_REQUIRED", required["error"]["code"] == "LEASE_REQUIRED", required)
        mismatch = cli("navigate", {"space": space, "url": base + "/one", "lease": "wrong"}, ok=False)
        check("wrong lease -> LEASE_MISMATCH", mismatch["error"]["code"] == "LEASE_MISMATCH", mismatch)
        allowed = cli("navigate", {"space": space, "url": base + "/one", "lease": token})
        check("owner mutation with lease", allowed["ok"] is True, allowed)
        status = cli("status", {"space": space})["result"]
        check("status exposes safe lease info",
              status["leaseOwner"] == "agent-a" and status["leaseExpiresAt"] > 0, status)
        check("status never exposes the lease token", token not in json.dumps(status))

        released = cli("space.release", {"space": space, "lease": token})
        check("release", released["result"]["released"] is True, released)
        after = cli("navigate", {"space": space, "url": base + "/one"})
        check("mutation allowed after release", after["ok"] is True, after)

        # Expiry is lazy: a short lease stops blocking after TTL.
        short = cli("space.claim", {"space": space, "owner": "agent-exp", "ttlMs": 300})["result"]["lease"]
        time.sleep(0.6)
        status = cli("status", {"space": space})["result"]
        check("expired lease is not reported", status["leaseOwner"] is None, status)
        expired_ok = cli("navigate", {"space": space, "url": base + "/one"})
        check("expired lease allows mutation", expired_ok["ok"] is True, expired_ok)
        assert short

        # close is lease-gated.
        doomed = cli("space.create", {"viewport": {"width": 400, "height": 300}})["result"]["space"]
        close_token = cli("space.claim", {"space": doomed, "owner": "agent-close"})["result"]["lease"]
        close_required = cli("space.close", {"space": doomed}, ok=False)
        check("space.close without lease -> LEASE_REQUIRED",
              close_required["error"]["code"] == "LEASE_REQUIRED", close_required)
        closed = cli("space.close", {"space": doomed, "lease": close_token})
        check("space.close with lease", closed["result"]["closing"] is True, closed)

        shutdown = cli("shutdown")
        check("shutdown responds before exit", shutdown["result"]["shuttingDown"] is True, shutdown)
        serve.wait(timeout=20)
        check("serve exits 0", serve.returncode == 0, serve.returncode)
        check("socket removed on clean shutdown", not socket_path.exists())
        check("persistent profile kept", profile.exists())
        check("serve stdout stayed clean", stdout_path.read_text() == "")
        serve = None

        missing = subprocess.run(
            [str(binary), "cli", "capabilities", "--socket", str(socket_path)],
            capture_output=True,
            text=True,
            timeout=20,
            env=env(),
        )
        check("no daemon -> connection error",
              missing.returncode != 0 and "SOCKET_CONNECT" in missing.stderr, missing.stderr)

        stale_path = session / "stale.sock"
        stale = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        stale.bind(str(stale_path))
        stale.close()
        assert stale_path.exists()
        stale_run = subprocess.run(
            [str(binary), "serve", "--socket", str(stale_path)],
            capture_output=True,
            text=True,
            timeout=25,
            env=env(),
        )
        check("stale socket -> SOCKET_STALE, no hang",
              stale_run.returncode != 0 and "SOCKET_STALE" in stale_run.stderr, stale_run.stderr)
        check("stale socket is not deleted blindly", stale_path.exists())
    finally:
        terminate(serve, "nautaz serve")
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
    print("PASS F16/F20 CLI daemon and leases")
    shutil.rmtree(session, ignore_errors=True)
    sys.exit(0)


if __name__ == "__main__":
    main()
