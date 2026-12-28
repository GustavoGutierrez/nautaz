#!/usr/bin/env python3
"""Shared helpers for the S2 gates (`examples/gate_s2_*.py`).

Each gate starts its own `nautaz serve` daemon(s) over a private Unix socket, serves
local fixtures only (127.0.0.1) and never opens a window (no Xephyr). Commands are
sent directly over the daemon socket (one JSON line per connection, the same framing
as `nautaz cli`); `cli()` and `mcp()` exist for parity checks.

The browser runs on the existing display (`DISPLAY`, default `:1`).
"""
import http.server
import json
import os
import pathlib
import shutil
import socket
import subprocess
import sys
import threading
import time
import urllib.parse

# Spec 059: no E2E looks for updates by itself, packages included; its own tests ask for it.
os.environ.setdefault("NAUTAZ_NO_UPDATE_CHECK", "1")


def wait_until(fn, timeout=15.0, interval=0.05):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        value = fn()
        if value:
            return value
        time.sleep(interval)
    return None


class Results:
    """PASS/FAIL/GAP accounting. GAP = documented missing capability, not a pass."""

    def __init__(self, gate):
        self.gate = gate
        self.items = []

    def check(self, name, condition, detail=""):
        status = "PASS" if condition else "FAIL"
        self.items.append((status, name, "" if condition else _short(detail)))
        print(f"{status} {name}" + (f"  [{_short(detail)}]" if detail and not condition else ""), flush=True)
        return bool(condition)

    def gap(self, name, detail=""):
        self.items.append(("GAP", name, _short(detail)))
        print(f"GAP  {name}" + (f"  [{_short(detail)}]" if detail else ""), flush=True)

    def summary(self):
        counts = {k: sum(1 for s, _, _ in self.items if s == k) for k in ("PASS", "FAIL", "GAP")}
        total = len(self.items)
        print(f"\n[{self.gate}] PASS {counts['PASS']} / FAIL {counts['FAIL']} / GAP {counts['GAP']} (total {total})")
        out = os.environ.get("NAUTAZ_GATE_RESULTS")
        if out:
            path = pathlib.Path(out)
            data = json.loads(path.read_text()) if path.exists() else {}
            data[self.gate] = {"counts": counts, "items": self.items}
            path.write_text(json.dumps(data, indent=2, ensure_ascii=False))
        return counts


def _short(detail, limit=400):
    text = detail if isinstance(detail, str) else json.dumps(detail, ensure_ascii=False, default=str)
    return text if len(text) <= limit else text[:limit] + "..."


class Session:
    """Private temp dir + environment for one gate run."""

    def __init__(self, binary, name):
        self.binary = pathlib.Path(binary).resolve()
        if not self.binary.is_file():
            raise SystemExit(f"binary not found: {self.binary}")
        self.root = pathlib.Path(f"/tmp/nautaz-gate-{name}-{os.getpid()}")
        self.root.mkdir(mode=0o700)
        for sub in ("home", "tmp", "sockets"):
            (self.root / sub).mkdir(mode=0o700)
        self.display = os.environ.get("DISPLAY") or ":1"
        self.processes = []
        print(f"session: {self.root}  DISPLAY={self.display}", flush=True)

    def env(self, display=True):
        value = os.environ.copy()
        if display:
            value["DISPLAY"] = self.display
        else:
            value.pop("DISPLAY", None)
        value["LD_LIBRARY_PATH"] = str(self.binary.parent) + (
            ":" + value["LD_LIBRARY_PATH"] if value.get("LD_LIBRARY_PATH") else ""
        )
        value["HOME"] = str(self.root / "home")
        value["TMPDIR"] = str(self.root / "tmp")
        value["XDG_CONFIG_HOME"] = str(self.root / "home" / ".config")
        value["XDG_CACHE_HOME"] = str(self.root / "home" / ".cache")
        value["NAUTAZ_ARTIFACTS"] = str(self.root / "artifacts")
        value.pop("NAUTAZ_PROFILE", None)
        return value

    def cleanup(self, keep=False):
        for process in self.processes:
            terminate(process)
        if not keep:
            shutil.rmtree(self.root, ignore_errors=True)
        else:
            print("evidence kept at", self.root)


def terminate(process, timeout=8):
    if process is None or process.poll() is not None:
        return
    process.terminate()
    try:
        process.wait(timeout=timeout)
    except subprocess.TimeoutExpired:
        process.kill()
        process.wait()


class Daemon:
    """One `nautaz serve` process with its own socket and (optional) persistent profile."""

    def __init__(self, session, name="a", profile=None, extra_args=(), extra_env=None):
        self.session = session
        self.socket_path = session.root / "sockets" / f"{name}.sock"
        self.name = name
        self.counter = 0
        command = [str(session.binary), "serve", "--socket", str(self.socket_path)]
        if profile is not None:
            command += ["--profile", str(profile)]
        command += list(extra_args)
        self.stdout_path = session.root / f"serve-{name}.stdout"
        self.stderr_path = session.root / f"serve-{name}.stderr"
        with open(self.stdout_path, "wb") as out, open(self.stderr_path, "wb") as err:
            self.process = subprocess.Popen(
                command, stdin=subprocess.DEVNULL, stdout=out, stderr=err,
                env={**session.env(), **(extra_env or {})},
            )
        session.processes.append(self.process)

    def ready(self, timeout=25):
        ok = wait_until(lambda: self.socket_path.exists() or self.process.poll() is not None, timeout)
        return bool(ok) and self.process.poll() is None and self.socket_path.exists()

    def raw(self, method, params=None, timeout=40):
        """Send one request; return the full reply `{id, ok, result|error}`."""
        self.counter += 1
        request = {"id": f"{self.name}-{self.counter}", "method": method}
        if params is not None:
            request["params"] = params
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as sock:
            sock.settimeout(timeout)
            sock.connect(str(self.socket_path))
            sock.sendall((json.dumps(request) + "\n").encode())
            data = b""
            while not data.endswith(b"\n"):
                chunk = sock.recv(65536)
                if not chunk:
                    break
                data += chunk
        return json.loads(data.decode())

    def call(self, method, params=None, ok=True, timeout=40):
        reply = self.raw(method, params, timeout)
        if ok:
            assert reply.get("ok") is True, (method, reply)
            return reply["result"]
        assert reply.get("ok") is False, (method, reply)
        return reply["error"]

    def try_call(self, method, params=None, timeout=40):
        """Return (ok, result-or-error) without asserting."""
        reply = self.raw(method, params, timeout)
        return reply.get("ok") is True, reply.get("result") if reply.get("ok") else reply.get("error")

    def create_space(self, width=800, height=600):
        return self.call("space.create", {"viewport": {"width": width, "height": height}})["space"]

    def status(self, space):
        return self.call("status", {"space": space})

    def goto(self, space, url, timeout=15):
        self.call("navigate", {"space": space, "url": url})
        status = wait_until(
            lambda: (lambda s: s if s["phase"] in ("loaded", "failed") and s.get("url", "").startswith(url.split("#")[0]) else None)(
                self.status(space)
            ),
            timeout,
        )
        assert status and status["phase"] == "loaded", ("load failed", url, status)
        time.sleep(0.25)
        return status

    def shutdown(self):
        try:
            self.call("shutdown")
        except Exception:  # noqa: BLE001 - best effort
            pass
        try:
            self.process.wait(timeout=20)
        except subprocess.TimeoutExpired:
            terminate(self.process)

    def cli(self, method, params=None, timeout=40):
        command = [str(self.session.binary), "cli", method]
        if params is not None:
            command.append(json.dumps(params))
        command += ["--socket", str(self.socket_path)]
        completed = subprocess.run(
            command, capture_output=True, text=True, timeout=timeout, env=self.session.env(display=False)
        )
        lines = completed.stdout.strip().splitlines()
        assert len(lines) == 1, (completed.stdout, completed.stderr)
        return completed.returncode, json.loads(lines[0])


class Mcp:
    """`nautaz mcp` stdio client bound to a daemon socket."""

    def __init__(self, daemon):
        session = daemon.session
        self.log = open(session.root / "mcp.stderr", "wb")
        self.process = subprocess.Popen(
            [str(session.binary), "mcp", "--socket", str(daemon.socket_path)],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=self.log,
            text=True,
            bufsize=1,
            env=session.env(display=False),
        )
        session.processes.append(self.process)
        self.counter = 0
        init = self.rpc("initialize", {
            "protocolVersion": "2025-11-25",
            "capabilities": {},
            "clientInfo": {"name": "nautaz-gate", "version": "1"},
        })
        assert init["result"]["protocolVersion"] == "2025-11-25", init
        self.process.stdin.write(json.dumps({"jsonrpc": "2.0", "method": "notifications/initialized"}) + "\n")
        self.process.stdin.flush()

    def rpc(self, method, params=None):
        self.counter += 1
        message = {"jsonrpc": "2.0", "id": str(self.counter), "method": method}
        if params is not None:
            message["params"] = params
        self.process.stdin.write(json.dumps(message) + "\n")
        self.process.stdin.flush()
        line = self.process.stdout.readline()
        if not line:
            raise AssertionError("MCP closed stdout")
        reply = json.loads(line)
        assert reply.get("id") == str(self.counter), reply
        return reply

    def tool(self, name, arguments):
        """Return (isError, parsed JSON body)."""
        reply = self.rpc("tools/call", {"name": name, "arguments": arguments})
        result = reply["result"]
        return bool(result.get("isError")), json.loads(result["content"][0]["text"])

    def close(self):
        try:
            self.process.stdin.close()
        except Exception:  # noqa: BLE001
            pass
        terminate(self.process)
        self.log.close()


class Fixture:
    """Threaded local HTTP fixture. `pages` maps path -> html str or callable(handler, query)
    returning (status, headers, body). Requests to `/report?tag=..&value=..` are recorded."""

    def __init__(self, pages):
        self.pages = pages
        self.reports = []
        self.requests = []
        self.lock = threading.Lock()
        fixture = self

        class Handler(http.server.BaseHTTPRequestHandler):
            protocol_version = "HTTP/1.1"

            def do_GET(self):
                parsed = urllib.parse.urlsplit(self.path)
                query = dict(urllib.parse.parse_qsl(parsed.query, keep_blank_values=True))
                with fixture.lock:
                    fixture.requests.append({"path": parsed.path, "query": query, "headers": dict(self.headers)})
                if parsed.path == "/report":
                    with fixture.lock:
                        fixture.reports.append((query.get("tag", ""), query.get("value", "")))
                    return self._send(204, {}, b"")
                page = fixture.pages.get(parsed.path)
                if page is None:
                    return self._send(404, {"Content-Type": "text/plain"}, b"not found")
                if callable(page):
                    status, headers, body = page(self, query)
                else:
                    status, headers, body = 200, {"Content-Type": "text/html; charset=utf-8"}, page
                if isinstance(body, str):
                    body = body.encode()
                self._send(status, headers, body)

            do_POST = do_GET

            def _send(self, status, headers, body):
                self.send_response(status)
                for key, value in headers.items():
                    if isinstance(value, list):
                        for item in value:
                            self.send_header(key, item)
                    else:
                        self.send_header(key, value)
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def log_message(self, *_):
                pass

        self.server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        self.base = f"http://127.0.0.1:{self.server.server_port}"

    def events(self, tag):
        with self.lock:
            return [value for t, value in self.reports if t == tag]

    def hits(self, path):
        with self.lock:
            return [r for r in self.requests if r["path"] == path]

    def close(self):
        self.server.shutdown()
        self.server.server_close()


def find_node(snapshot, **fields):
    for node in snapshot.get("nodes", []):
        if all(node.get(key) == value for key, value in fields.items()):
            return node
    return None


def run_gate(name, body):
    """Run `body(session, results)` and exit non-zero on any FAIL or crash."""
    import argparse

    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    parser.add_argument("--keep", action="store_true", help="keep the session dir")
    args = parser.parse_args()
    session = Session(args.binary, name)
    results = Results(name)
    crashed = None
    try:
        body(session, results)
    except Exception as error:  # noqa: BLE001 - recorded as a FAIL, never hidden
        import traceback

        traceback.print_exc()
        crashed = error
        results.check(f"gate script completed without exception ({type(error).__name__})", False, str(error))
    finally:
        session.cleanup(keep=args.keep or crashed is not None)
    counts = results.summary()
    sys.exit(1 if counts["FAIL"] else 0)
