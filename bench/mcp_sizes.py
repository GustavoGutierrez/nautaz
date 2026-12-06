#!/usr/bin/env python3
"""Spec 021: size and latency of typical `nautaz mcp` responses.

Starts a headless `nautaz serve` (no DISPLAY needed), a local fixture page and
`nautaz mcp`, then measures the bytes of each JSON-RPC response line, the bytes
of the text block the model reads, and the wall-clock latency of each call
(median of --runs). Prints one JSON document on stdout.

Usage:
  env -u DISPLAY -u WAYLAND_DISPLAY python3 bench/mcp_sizes.py $PWD/target/debug/nautaz [--runs 5] [--version 2025-11-25|2026-07-28]
"""
import argparse
import http.server
import json
import os
import pathlib
import shutil
import statistics
import subprocess
import tempfile
import threading
import time

ROWS = "".join(
    f'<li><a href="/item/{i}">Item number {i}</a> <span class="price">{i * 3} EUR</span>'
    f' <button type="button">Add {i}</button></li>'
    for i in range(1, 61)
)
PAGE = f"""<!doctype html><meta charset="utf-8"><title>Catalog</title>
<header><nav><a href="/">Home</a> <a href="/about">About</a> <a href="/cart">Cart</a></nav></header>
<main><h1>Catalog</h1>
<form id="search" action="/search"><label>Query <input name="q" type="search"></label>
<label>Email <input name="email" type="email"></label>
<select name="sort"><option>Price</option><option>Name</option></select>
<button type="submit">Search</button></form>
<p>{"Lorem ipsum dolor sit amet, consectetur adipiscing elit. " * 40}</p>
<ul>{ROWS}</ul></main>"""


class Fixture(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        body = PAGE.encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_):
        pass


def wait_until(fn, timeout=30.0):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        if fn():
            return True
        time.sleep(0.1)
    return False


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    parser.add_argument("--runs", type=int, default=5)
    parser.add_argument("--version", default="2025-11-25")
    args = parser.parse_args()
    binary = pathlib.Path(args.binary).resolve()
    session = pathlib.Path(tempfile.mkdtemp(prefix="nautaz-mcp-sizes-"))
    socket = session / "d.sock"
    env = os.environ.copy()
    env["LD_LIBRARY_PATH"] = str(binary.parent)
    env["HOME"] = str(session)
    env["NAUTAZ_ARTIFACTS"] = str(session / "artifacts")
    env.pop("DISPLAY", None)
    env.pop("WAYLAND_DISPLAY", None)
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Fixture)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    url = f"http://127.0.0.1:{server.server_port}/catalog"
    daemon = subprocess.Popen(
        [str(binary), "serve", "--headless", "--socket", str(socket)],
        stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
        stderr=open(session / "serve.log", "wb"), env=env,
    )
    mcp = None
    try:
        ok = wait_until(lambda: socket.exists() and subprocess.run(
            [str(binary), "cli", "capabilities", "--socket", str(socket)],
            capture_output=True, env=env).returncode == 0)
        if not ok:
            raise SystemExit("daemon did not start")
        mcp = subprocess.Popen(
            [str(binary), "mcp", "--socket", str(socket)],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
            text=True, bufsize=1, env=env,
        )
        counter = [0]

        def rpc(method, params=None):
            counter[0] += 1
            message = {"jsonrpc": "2.0", "id": counter[0], "method": method}
            if params is not None:
                message["params"] = params
            if args.version != "2025-11-25":
                message.setdefault("params", {})["_meta"] = {
                    "io.modelcontextprotocol/protocolVersion": args.version,
                    "io.modelcontextprotocol/clientCapabilities": {},
                }
            start = time.perf_counter()
            mcp.stdin.write(json.dumps(message) + "\n")
            mcp.stdin.flush()
            line = mcp.stdout.readline()
            elapsed = (time.perf_counter() - start) * 1000
            return json.loads(line), len(line.encode()), elapsed

        if args.version == "2025-11-25":
            rpc("initialize", {"protocolVersion": "2025-11-25", "capabilities": {},
                               "clientInfo": {"name": "bench", "version": "1"}})
            mcp.stdin.write(json.dumps({"jsonrpc": "2.0", "method": "notifications/initialized"}) + "\n")
            mcp.stdin.flush()
        listed, list_bytes, _ = rpc("tools/list")
        created, _, _ = rpc("tools/call", {"name": "workspace", "arguments": {
            "action": "create", "viewport": {"width": 1280, "height": 800}}})
        space = json.loads(created["result"]["content"][0]["text"])["space"] if "structuredContent" not in created["result"] else created["result"]["structuredContent"]["space"]
        rpc("tools/call", {"name": "act", "arguments": {"action": "navigate", "space": space, "url": url}})
        rpc("tools/call", {"name": "observe", "arguments": {
            "action": "wait", "space": space, "condition": {"kind": "load"}, "timeoutMs": 10000}})
        calls = {
            "observe.snapshot": ("observe", {"action": "snapshot", "space": space}),
            "observe.text": ("observe", {"action": "text", "space": space}),
            "observe.screenshot": ("observe", {"action": "screenshot", "space": space}),
            "observe.status": ("observe", {"action": "status", "space": space}),
            "inspect.console": ("inspect", {"action": "console", "space": space}),
            "act.scrollBy": ("act", {"action": "scrollBy", "space": space, "dy": 0}),
        }
        report = {"version": args.version, "toolsListBytes": list_bytes,
                  "toolsListToolBytes": {t["name"]: len(json.dumps(t, separators=(",", ":")))
                                         for t in listed["result"]["tools"]},
                  "calls": {}}
        for name, (tool, arguments) in calls.items():
            sizes, texts, times, kinds = [], [], [], []
            for _ in range(args.runs):
                response, size, elapsed = rpc("tools/call", {"name": tool, "arguments": arguments})
                result = response.get("result", {})
                sizes.append(size)
                texts.append(sum(len(c.get("text", "").encode()) for c in result.get("content", [])))
                kinds = [c.get("type") for c in result.get("content", [])]
                times.append(elapsed)
            report["calls"][name] = {
                "responseBytes": int(statistics.median(sizes)),
                "textBytes": int(statistics.median(texts)),
                "contentTypes": kinds,
                "latencyMsMedian": round(statistics.median(times), 1),
                "latencyMsMax": round(max(times), 1),
            }
        rpc("tools/call", {"name": "workspace", "arguments": {"action": "close", "space": space}})
        print(json.dumps(report, indent=2))
    finally:
        if mcp is not None:
            mcp.stdin.close()
            mcp.wait(timeout=10)
        subprocess.run([str(binary), "cli", "shutdown", "--socket", str(socket)],
                       capture_output=True, env=env)
        try:
            daemon.wait(timeout=20)
        except subprocess.TimeoutExpired:
            daemon.kill()
        server.shutdown()
        shutil.rmtree(session, ignore_errors=True)


if __name__ == "__main__":
    main()
