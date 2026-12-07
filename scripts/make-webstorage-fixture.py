#!/usr/bin/env python3
"""Spec 040: build a real Chromium `localStorage`/`sessionStorage` source without secrets.

Nautaz cannot produce it: every space uses an in-memory request context, so CEF never
writes a space's `Local Storage/leveldb` or `Session Storage` (checked with a persistent
`--profile`: only the global context's empty store appears). This script drives the
installed Google Chrome (or any Chromium, `--chrome`) headless with a throwaway
`--user-data-dir`, opens one tab per `--tab` URL on local HTTP servers it starts itself,
and the page `set.html` writes the query parameters: `l:<key>=<value>` into
`localStorage` and `s:<key>=<value>` into `sessionStorage`. Hosts named with `--map` are
resolved to 127.0.0.1 inside Chrome (`--host-resolver-rules`).

Once every key is on disk the browser is either left running (`--keep-running`, the
E2E's "source in use" case: the profile keeps its `LOCK`) or killed with SIGKILL, so the
tabs' sessionStorage namespaces stay on disk as they are while the browser runs.
`--export DIR` then copies `<DIR>/Default/{Local Storage/leveldb,Session Storage}`
without `LOCK`/`LOG`/`LOG.old` and deletes the throwaway user data dir.

The committed unit-test fixture (`crates/nautaz-import/tests/fixtures/web-storage`) was
made with:

  python3 scripts/make-webstorage-fixture.py \\
    --export crates/nautaz-import/tests/fixtures/web-storage \\
    --tab 'http://localhost:47801/set.html?l:authToken=nz-fixture-token-47801&l:prefs=ñandú ☃&l:latin=café&s:tabToken=nz-fixture-session-47801&s:shared=x' \\
    --tab 'http://localhost:47802/set.html?l:authToken=nz-fixture-token-47802&s:tab=one&s:shared=y' \\
    --tab 'http://localhost:47802/set.html?s:tab=two&s:shared=y'
"""
import argparse
import http.server
import json
import os
import pathlib
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time
import urllib.parse
import urllib.request

SET_PAGE = b"""<!doctype html><meta charset="utf-8"><title>setting</title><script>
for (const [name, value] of new URLSearchParams(location.search)) {
  const [area, key] = [name.slice(0, 1), name.slice(2)];
  (area === "s" ? sessionStorage : localStorage).setItem(key, value);
}
document.title = "done";
</script><body>ok</body>
"""


class _Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):  # noqa: N802
        body = SET_PAGE if self.path.startswith("/set.html") else b""
        self.send_response(200 if body else 404)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_args):
        pass


def serve(ports):
    servers = []
    for port in sorted(set(ports)):
        server = http.server.ThreadingHTTPServer(("127.0.0.1", port), _Handler)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        servers.append(server)
    return servers


def expected_markers(tabs):
    """Key names (ASCII) that must appear in the stores once Chrome committed them."""
    local, session = set(), set()
    for url in tabs:
        for name, _ in urllib.parse.parse_qsl(urllib.parse.urlsplit(url).query):
            (session if name.startswith("s:") else local).add(name[2:].encode())
    return local, session


def store_bytes(directory):
    data = b""
    if directory.is_dir():
        for path in directory.iterdir():
            if path.is_file() and path.name not in ("LOCK", "LOG", "LOG.old"):
                data += path.read_bytes()
    return data


def generate(tabs, user_data_dir, chrome="google-chrome", maps=(), timeout=60, serve_pages=True):
    """Start Chrome, open the tabs and wait until every key is on disk. Returns the
    Chrome process (still running) and the HTTP servers (none with `serve_pages=False`:
    the caller already serves `SET_PAGE` at `/set.html` on those ports)."""
    user_data_dir = pathlib.Path(user_data_dir)
    user_data_dir.mkdir(parents=True, exist_ok=True)
    ports = [urllib.parse.urlsplit(url).port for url in tabs]
    servers = serve([port for port in ports if port]) if serve_pages else []
    args = [
        chrome,
        "--headless=new",
        f"--user-data-dir={user_data_dir}",
        "--no-first-run",
        "--no-default-browser-check",
        "--password-store=basic",
        "--remote-debugging-port=0",
        "about:blank",
    ]
    if maps:
        rules = ", ".join(f"MAP {host} 127.0.0.1" for host in maps)
        args.insert(1, f"--host-resolver-rules={rules}")
    process = subprocess.Popen(
        args,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        start_new_session=True,
    )
    port_file = user_data_dir / "DevToolsActivePort"
    deadline = time.time() + timeout
    while not port_file.is_file() or not port_file.read_text().strip():
        if time.time() > deadline or process.poll() is not None:
            stop(process)
            raise RuntimeError("Chrome did not start (no DevToolsActivePort)")
        time.sleep(0.1)
    port = port_file.read_text().split()[0]
    for url in tabs:
        # `&` must be escaped: `/json/new` would cut the URL at the first one.
        quoted = urllib.parse.quote(url, safe=":/?=%")
        request = urllib.request.Request(
            f"http://127.0.0.1:{port}/json/new?{quoted}", method="PUT"
        )
        urllib.request.urlopen(request, timeout=10).read()
    local_keys, session_keys = expected_markers(tabs)
    profile = user_data_dir / "Default"
    while True:
        local = store_bytes(profile / "Local Storage" / "leveldb")
        session = store_bytes(profile / "Session Storage")
        if all(key in local for key in local_keys) and all(
            b"-" + key in session for key in session_keys
        ):
            break
        if time.time() > deadline:
            stop(process)
            raise RuntimeError("Chrome did not commit the storage in time")
        time.sleep(0.25)
    return process, servers


def stop(process):
    """SIGKILL the whole Chrome process group (sessionStorage stays as written)."""
    try:
        os.killpg(process.pid, signal.SIGKILL)
    except ProcessLookupError:
        pass
    process.wait(timeout=10)


def export(user_data_dir, out):
    """Copy the two stores of `Default` without lock and log files."""
    source = pathlib.Path(user_data_dir) / "Default"
    out = pathlib.Path(out) / "Default"
    for relative in (pathlib.Path("Local Storage/leveldb"), pathlib.Path("Session Storage")):
        target = out / relative
        if target.exists():
            shutil.rmtree(target)
        target.mkdir(parents=True)
        for path in (source / relative).iterdir():
            if path.is_file() and path.name not in ("LOCK", "LOG", "LOG.old"):
                shutil.copyfile(path, target / path.name)


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--tab", action="append", required=True)
    parser.add_argument("--map", action="append", default=[])
    parser.add_argument("--chrome", default=shutil.which("google-chrome") or "chromium")
    parser.add_argument("--user-data-dir")
    parser.add_argument("--export")
    parser.add_argument("--keep-running", action="store_true")
    args = parser.parse_args()
    temporary = args.user_data_dir is None
    user_data_dir = args.user_data_dir or tempfile.mkdtemp(prefix="nautaz-wsfx-")
    try:
        process, _servers = generate(args.tab, user_data_dir, args.chrome, args.map)
    except Exception:
        if temporary:
            shutil.rmtree(user_data_dir, ignore_errors=True)
        raise
    if args.keep_running:
        print(json.dumps({"pid": process.pid, "userDataDir": user_data_dir}))
        sys.stdout.flush()
        try:
            process.wait()
        except KeyboardInterrupt:
            stop(process)
        return
    stop(process)
    if args.export:
        export(user_data_dir, args.export)
    if temporary:
        shutil.rmtree(user_data_dir, ignore_errors=True)


if __name__ == "__main__":
    main()
