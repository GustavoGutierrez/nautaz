#!/usr/bin/env python3
"""Spec 009 E2E: the desktop window also serves the daemon socket (real CEF, real window).

Opens the real desktop window briefly on the existing display and drives it with
`nautaz cli ... --socket` and `nautaz mcp --socket` while stdin keeps working:
  - W4 a stale socket file at the path is recovered; the socket is 0600 in a 0700 dir.
  - W1/W5 `capabilities.window` (present, socket listening), `layout.desktop:true`.
  - W2 space.create, navigate, wait, screenshot fullPage, pdf, layout maximize/status/restore
    by CLI against the window; stdin sees the same spaces and layout at the same time.
  - W3 `cancel` by CLI aborts a long `wait` issued over the socket, answered at once.
  - MCP `tools/call` against the window; `ui.*` test hooks stay stdin-only.
  - W6 a second window on the same (busy) socket still opens, warns on stderr, reports
    `socket.status:"busy"`, and does not break the first window's socket.
  - W1 `--no-socket` keeps a window stdin-only (`socket.status:"disabled"`).
  - W7 `shutdown` by CLI closes the window and removes the socket, and the process exits in
    < 5 s after the session of the slow-shutdown report (cookies import from a synthetic
    source, snapshot/text/html/screenshot, Preferences open); SIGTERM and closing the
    window (WM_DELETE_WINDOW, like the title-bar X; needs xwininfo) too; stdin `shutdown`
    closes a window quickly (timed).

Needs a binary built with `--features desktop` (CI/release: `desktop,recording`) and a
display. Never pass --xephyr.

Usage:
  export DISPLAY=${DISPLAY:-:0}
  python3 examples/e2e_s3_desktop_socket.py $PWD/target/debug/nautaz
"""
import argparse
import http.server
import json
import os
import pathlib
import queue
import signal
import socket
import stat
import subprocess
import sys
import tempfile
import threading
import time

TALL = """<!doctype html><meta charset="utf-8"><title>tall</title>
<style>body{margin:0;font:28px sans-serif}section{height:900px;border-bottom:4px solid #236f7a;padding:24px}</style>
<section>one</section><section>two</section><section>three</section>"""


class Fixture(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        body = TALL.encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_):
        pass


class Results:
    def __init__(self):
        self.items = []

    def check(self, name, condition, detail=""):
        self.items.append((name, bool(condition)))
        suffix = f"  [{str(detail)[:400]}]" if detail and not condition else ""
        print(("PASS " if condition else "FAIL ") + name + suffix, flush=True)


class Window:
    """One desktop window process, driven over stdin (and the socket via `cli`)."""

    def __init__(self, binary, args, env, log):
        self.log = log
        self.process = subprocess.Popen(
            [binary, *args], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
            stderr=open(log, "wb"), text=True, bufsize=1, env=env,
        )
        self.replies = {}
        self.cond = threading.Condition()
        self.counter = 0
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self):
        for line in self.process.stdout:
            try:
                reply = json.loads(line)
            except ValueError:
                print("non-JSON stdout:", line, file=sys.stderr)
                continue
            with self.cond:
                self.replies[reply.get("id")] = reply
                self.cond.notify_all()

    def raw(self, method, params=None, timeout=60):
        with self.cond:
            self.counter += 1
            rid = f"in{self.counter}"
        request = {"id": rid, "method": method}
        if params is not None:
            request["params"] = params
        self.process.stdin.write(json.dumps(request) + "\n")
        self.process.stdin.flush()
        with self.cond:
            if not self.cond.wait_for(lambda: rid in self.replies, timeout):
                return {"ok": False, "error": {"code": "CLIENT_TIMEOUT", "message": method}}
            return self.replies.pop(rid)

    def stderr(self):
        return pathlib.Path(self.log).read_text(errors="replace")

    def wait_exit(self, timeout):
        try:
            self.process.wait(timeout=timeout)
            return True
        except subprocess.TimeoutExpired:
            return False

    def kill(self):
        if self.process.poll() is None:
            self.process.send_signal(signal.SIGTERM)
            if not self.wait_exit(10):
                self.process.kill()
                self.process.wait()


def wait_until(fn, timeout=20.0, interval=0.1):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        value = fn()
        if value:
            return value
        time.sleep(interval)
    return None


def close_window_like_the_user(name="Nautaz Browser"):
    """Send WM_DELETE_WINDOW (what the title-bar X does). Returns False if X11 tools are missing."""
    import ctypes
    import re
    import shutil
    if not shutil.which("xwininfo") or not os.environ.get("DISPLAY"):
        return False
    out = subprocess.run(["xwininfo", "-name", name], capture_output=True, text=True).stdout
    found = re.search(r"Window id: (0x[0-9a-f]+)", out)
    if not found:
        return False
    try:
        x11 = ctypes.cdll.LoadLibrary("libX11.so.6")
    except OSError:
        return False

    class ClientMessage(ctypes.Structure):
        _fields_ = [("type", ctypes.c_int), ("serial", ctypes.c_ulong), ("send_event", ctypes.c_int),
                    ("display", ctypes.c_void_p), ("window", ctypes.c_ulong),
                    ("message_type", ctypes.c_ulong), ("format", ctypes.c_int),
                    ("data", ctypes.c_long * 5), ("pad", ctypes.c_long * 12)]

    x11.XOpenDisplay.restype = ctypes.c_void_p
    x11.XInternAtom.argtypes = [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_int]
    x11.XInternAtom.restype = ctypes.c_ulong
    x11.XSendEvent.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.c_int, ctypes.c_long, ctypes.c_void_p]
    x11.XFlush.argtypes = [ctypes.c_void_p]
    x11.XCloseDisplay.argtypes = [ctypes.c_void_p]
    display = x11.XOpenDisplay(None)
    if not display:
        return False
    window = int(found.group(1), 16)
    event = ClientMessage()
    event.type = 33  # ClientMessage
    event.display = display
    event.window = window
    event.message_type = x11.XInternAtom(display, b"WM_PROTOCOLS", 0)
    event.format = 32
    event.data[0] = x11.XInternAtom(display, b"WM_DELETE_WINDOW", 0)
    x11.XSendEvent(display, window, 0, 0, ctypes.byref(event))
    x11.XFlush(display)
    x11.XCloseDisplay(display)
    return True


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    options = parser.parse_args()
    binary = os.path.abspath(options.binary)
    if not os.environ.get("DISPLAY") and not os.environ.get("WAYLAND_DISPLAY"):
        print("GAP needs a display (DISPLAY/WAYLAND_DISPLAY) for the desktop window")
        return 2
    r = Results()
    # Short private dir: sun_path allows 107 bytes on Linux.
    work = pathlib.Path(tempfile.mkdtemp(prefix="nz-ws-"))
    os.chmod(work, 0o700)
    sock = work / "w.sock"
    env = dict(os.environ, NAUTAZ_ARTIFACTS=str(work / "artifacts"),
               NAUTAZ_CONFIG_DIR=str(work / "config"), NAUTAZ_LOG="info")
    env.pop("NAUTAZ_NO_SOCKET", None)
    # libcef.so lives next to a target/<profile> binary; packaged builds find it themselves.
    libdir = os.path.dirname(binary)
    if os.path.exists(os.path.join(libdir, "libcef.so")):
        env["LD_LIBRARY_PATH"] = libdir + os.pathsep + env.get("LD_LIBRARY_PATH", "")

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Fixture)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    url = f"http://127.0.0.1:{server.server_address[1]}/tall"

    def cli(method, params=None, path=sock, timeout=60):
        args = [binary, "cli", method]
        if params is not None:
            args.append(json.dumps(params))
        args += ["--socket", str(path)]
        out = subprocess.run(args, capture_output=True, text=True, timeout=timeout, env=env)
        try:
            return json.loads(out.stdout)
        except ValueError:
            return {"ok": False, "error": {"code": "CLI", "message": out.stdout + out.stderr}}

    windows = []
    try:
        # W4: a socket file nobody listens on (left by a SIGKILLed process).
        stale = socket.socket(socket.AF_UNIX)
        stale.bind(str(sock))
        stale.close()
        r.check("W4 setup: stale socket file exists", sock.exists())

        main_window = Window(binary, ["--socket", str(sock)], env, str(work / "main.err"))
        windows.append(main_window)
        caps = main_window.raw("capabilities")
        r.check("stdin works on the window", caps.get("ok"), caps)
        if not caps.get("ok"):
            raise SystemExit(f"window did not start; see {work / 'main.err'}")
        # The socket is bound before CEF starts, so it is ready once stdin answers.
        cli_caps = cli("capabilities")
        r.check("W4 stale socket recovered: cli capabilities answers", cli_caps.get("ok"), cli_caps)
        r.check("W4 stale recovery logged", "stale socket" in main_window.stderr())
        mode = stat.S_IMODE(os.stat(sock).st_mode)
        r.check("socket file is 0600", mode == 0o600, oct(mode))
        caps = cli_caps.get("result", {})
        window = caps.get("window", {})
        r.check("W5 capabilities.window.present", window.get("present") is True, window)
        r.check("W5 socket listening at the path",
                window.get("socket", {}).get("status") == "listening"
                and window.get("socket", {}).get("path") == str(sock), window)
        r.check("W5 control is socket+stdin", window.get("control") == "socket+stdin", window)
        r.check("W5 capabilities.layout.desktop true", caps.get("layout", {}).get("desktop") is True, caps.get("layout"))
        r.check("W5 host facts present (display, artifacts)", "display" in caps and "artifacts" in caps, list(caps))

        # W2: drive the window by CLI.
        created = cli("space.create", {"viewport": {"width": 900, "height": 600}})
        r.check("W2 cli space.create", created.get("ok"), created)
        space = created["result"]["space"]
        nav = cli("navigate", {"space": space, "url": url})
        r.check("W2 cli navigate", nav.get("ok"), nav)
        waited = cli("wait", {"space": space, "condition": {"kind": "load"}, "timeoutMs": 20000})
        r.check("W2 cli wait load", waited.get("ok"), waited)
        listed = main_window.raw("space.list")
        r.check("W2 stdin sees the space created by cli",
                listed.get("ok") and any(s.get("space", s.get("id")) == space for s in listed["result"]), listed)
        stdin_space = main_window.raw("space.create", {})
        r.check("W2 stdin space.create concurrently", stdin_space.get("ok"), stdin_space)
        cli_list = cli("space.list")
        r.check("W2 cli sees the space created by stdin",
                cli_list.get("ok") and len(cli_list["result"]) == 2, cli_list)
        shot = cli("screenshot", {"space": space, "mode": "fullPage"})
        path = shot.get("result", {}).get("path")
        r.check("W2 cli screenshot fullPage", shot.get("ok") and path and pathlib.Path(path).read_bytes()[:8] == b"\x89PNG\r\n\x1a\n", shot)
        r.check("W2 fullPage taller than the viewport",
                shot.get("result", {}).get("height", 0) > 600, shot.get("result"))
        pdf = cli("pdf", {"space": space})
        pdf_path = pdf.get("result", {}).get("path")
        r.check("W2 cli pdf", pdf.get("ok") and pdf_path and pathlib.Path(pdf_path).read_bytes()[:5] == b"%PDF-", pdf)
        maxed = cli("layout", {"action": "maximize", "space": space})
        r.check("W2 cli layout maximize applies to the window",
                maxed.get("ok") and maxed["result"].get("applied") is True, maxed)
        status = main_window.raw("layout", {"action": "status"})
        r.check("W2 stdin sees the maximized space",
                status.get("ok") and status["result"].get("mode") == "maximized"
                and status["result"].get("space") == space, status)
        restored = cli("layout", {"action": "restore"})
        r.check("W2 cli layout restore", restored.get("ok") and restored["result"].get("mode") == "grid", restored)

        # W3: cancel by CLI while a long wait from the socket owns the UI thread.
        holder = {}

        def long_wait():
            holder["reply"] = cli("wait", {"space": space, "condition": {"kind": "selector", "selector": "#never"},
                                           "timeoutMs": 25000})

        waiter = threading.Thread(target=long_wait)
        waiter.start()
        time.sleep(1.0)
        started = time.monotonic()
        during = cli("capabilities")
        during_s = time.monotonic() - started
        r.check(f"C20 capabilities answers while a command waits ({during_s:.2f} s)",
                during.get("ok") and during["result"].get("window", {}).get("present") is True
                and during_s < 1.0 and "reply" not in holder, during)
        started = time.monotonic()
        cancelled = cli("cancel", {"space": space, "reason": "e2e"})
        cancel_s = time.monotonic() - started
        r.check("W3 cancel answered by the listener", cancelled.get("ok"), cancelled)
        waiter.join(timeout=30)
        reply = holder.get("reply", {})
        r.check("W3 the wait ends CANCELLED", reply.get("error", {}).get("code") == "CANCELLED", reply)
        print(f"cancel round trip (incl. CLI process start): {cancel_s:.2f}s", flush=True)
        r.check("W3 cancel round trip < 2 s", cancel_s < 2.0, cancel_s)

        # Desktop-only test hooks are not protocol: rejected over the socket.
        hook = cli("ui.layout", {"action": "status"})
        r.check("ui.* hooks stay stdin-only", hook.get("ok") is False, hook)

        # MCP against the window.
        mcp = subprocess.Popen([binary, "mcp", "--socket", str(sock)], stdin=subprocess.PIPE,
                               stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, bufsize=1, env=env)

        def rpc(rid, method, params=None):
            message = {"jsonrpc": "2.0", "id": rid, "method": method}
            if params is not None:
                message["params"] = params
            mcp.stdin.write(json.dumps(message) + "\n")
            mcp.stdin.flush()
            return json.loads(mcp.stdout.readline())

        init = rpc(1, "initialize", {"protocolVersion": "2025-11-25", "capabilities": {},
                                     "clientInfo": {"name": "e2e", "version": "1"}})
        r.check("MCP initialize", "result" in init, init)
        mcp.stdin.write(json.dumps({"jsonrpc": "2.0", "method": "notifications/initialized"}) + "\n")
        mcp.stdin.flush()
        called = rpc(2, "tools/call", {"name": "observe", "arguments": {"action": "status", "space": space}})
        text = json.loads(called.get("result", {}).get("content", [{}])[0].get("text", "{}"))
        r.check("MCP tools/call observe status against the window",
                not called.get("result", {}).get("isError") and "phase" in json.dumps(text), called)
        mcp.stdin.close()
        mcp.wait(timeout=10)

        # W6: a second window on the busy socket.
        second = Window(binary, ["--socket", str(sock)], env, str(work / "second.err"))
        windows.append(second)
        caps2 = second.raw("capabilities")
        w2 = caps2.get("result", {}).get("window", {})
        r.check("W6 busy socket: second window still opens (stdin answers)", caps2.get("ok"), caps2)
        r.check("W6 second window reports socket busy", w2.get("socket", {}).get("status") == "busy"
                and w2.get("control") == "stdin", w2)
        r.check("W6 warning on stderr", "SOCKET_BUSY" in second.stderr() and "stdin-only" in second.stderr())
        started = time.monotonic()
        bye = second.raw("shutdown")
        closed = second.wait_exit(15)
        stdin_shutdown_s = time.monotonic() - started
        r.check("W7 stdin shutdown closes a window", bye.get("ok") and closed, bye)
        print(f"stdin shutdown -> exit: {stdin_shutdown_s:.2f}s", flush=True)
        r.check("W7 stdin shutdown exits in < 5 s", stdin_shutdown_s < 5.0, stdin_shutdown_s)
        again = cli("capabilities")
        r.check("W6 first window's socket survives the busy one", again.get("ok") and sock.exists(), again)

        # W1: --no-socket keeps a window stdin-only.
        quiet_sock = work / "q.sock"
        quiet = Window(binary, ["--no-socket", "--profile", str(work / "quiet-profile")], env, str(work / "quiet.err"))
        windows.append(quiet)
        caps3 = quiet.raw("capabilities")
        w3 = caps3.get("result", {}).get("window", {})
        r.check("W1 --no-socket: socket disabled", w3.get("socket", {}).get("status") == "disabled"
                and w3.get("control") == "stdin", w3)
        quiet.raw("shutdown")
        r.check("W1 --no-socket window shuts down", quiet.wait_exit(15))
        r.check("W1 --no-socket binds nothing", not quiet_sock.exists())

        # W7 setup: the session of the slow-shutdown report (0.1.6: ~60 s from `shutdown` to
        # exit): cookies imported from a synthetic source (v10, no keyring), reads, a
        # screenshot and the Preferences panel (polls cookie sources and artifact folders).
        sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
        import e2e_s3_cookies as cookies_fx
        source = work / "cookie-source"
        cookies_fx.write_user_data_dir(source, {"Default": ("Synthetic", [
            cookies_fx.cookie("127.0.0.1", f"c{i}", f"{cookies_fx.SECRET_MARK}{i}") for i in range(5)])})
        imported = cli("cookies", {"action": "import", "space": space, "from": {"userDataDir": str(source)},
                                   "allDomains": True})
        r.check("W7 setup: cookies import into the window space",
                imported.get("ok") and imported["result"]["imported"] == 5, imported)
        reads = [cli(method, params) for method, params in (
            ("snapshot", {"space": space}), ("text", {"space": space}),
            ("html", {"space": space, "selector": "body"}), ("screenshot", {"space": space}))]
        r.check("W7 setup: snapshot/text/html/screenshot", all(x.get("ok") for x in reads),
                [x for x in reads if not x.get("ok")])
        prefs = main_window.raw("ui.view", {"prefs": {"open": True}})
        r.check("W7 setup: preferences open", prefs.get("ok"), prefs)
        time.sleep(2)

        # W7: shutdown by CLI closes the window and removes the socket.
        started = time.monotonic()
        bye = cli("shutdown")
        closed = main_window.wait_exit(15)
        cli_shutdown_s = time.monotonic() - started
        print(f"cli shutdown -> exit: {cli_shutdown_s:.2f}s", flush=True)
        r.check("W7 cli shutdown exits in < 5 s", closed and cli_shutdown_s < 5.0, round(cli_shutdown_s, 2))
        r.check("W7 cli shutdown answers", bye.get("ok"), bye)
        r.check("W7 cli shutdown closes the window", closed and main_window.process.returncode == 0,
                main_window.process.returncode)
        r.check("W7 socket file removed after shutdown", not sock.exists())

        # W7: SIGTERM closes the window and removes the socket.
        term = Window(binary, ["--socket", str(sock)], env, str(work / "term.err"))
        windows.append(term)
        r.check("W7 window for SIGTERM is up", term.raw("capabilities").get("ok"))
        r.check("W7 socket bound again (clean path)", cli("capabilities").get("ok"))
        term.process.send_signal(signal.SIGTERM)
        r.check("W7 SIGTERM closes the window", term.wait_exit(15) and term.process.returncode == 0,
                term.process.returncode)
        r.check("W7 socket file removed after SIGTERM", not sock.exists())

        # W7: closing the window like the user (WM_DELETE_WINDOW) removes the socket.
        human = Window(binary, ["--socket", str(sock)], env, str(work / "human.err"))
        windows.append(human)
        r.check("W7 window for the close button is up", human.raw("capabilities").get("ok"))
        time.sleep(1.0)  # let the window map before addressing it by name
        if close_window_like_the_user():
            r.check("W7 closing the window exits the process", human.wait_exit(15)
                    and human.process.returncode == 0, human.process.returncode)
            r.check("W7 socket file removed after closing the window", not sock.exists())
        else:
            print("GAP W7 close button: xwininfo/libX11 unavailable", flush=True)
    finally:
        for window in windows:
            window.kill()
        server.shutdown()

    failed = [name for name, ok in r.items if not ok]
    print(f"\n{len(r.items) - len(failed)} PASS / {len(failed)} FAIL")
    print(f"logs: {work}")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
