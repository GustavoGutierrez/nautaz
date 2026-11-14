#!/usr/bin/env python3
"""F21 snapshot coverage on a real-site-shaped page, offline, with real CEF.

Regression for the 2026-11-14 DuckDuckGo bug: `snapshot {role:"combobox"}` returned 0 nodes
and the result headings/links were missing although they were on screen. Root cause: the
default `maxDepth` was 8 and the walk pruned deeper subtrees silently (DuckDuckGo nests the
search box at depth 13 and result headings/links at 12-14). A second cut hid everything
past the probe's 500-node/120 KB collection: `cursor` could never reach it and `total` was
the trimmed count.

The local fixture copies that structure: custom-element wrappers, `display:contents`, a
`<textarea role=combobox>` 14 levels deep, results as `article > h2 > a` 13+ levels deep,
and a header with 600 links before `main`. Checks: role queries find the deep box and the
results by default; an explicit shallow `maxDepth` reports `depthTruncated`; `total` is the
real match count and `cursor` pages through every node to the footer; a ref on the deep box
is actionable. Runs on the existing display with --service (no window); never pass
--xephyr in automated runs.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  export DISPLAY=${DISPLAY:-:1}
  python3 examples/e2e_s2_snapshot_realsite.py $PWD/target/debug/nautaz
"""
import argparse
import http.server
import json
import os
import pathlib
import queue
import subprocess
import sys
import threading
import time

HEADER_LINKS = 600
RESULTS = 10


def nest(depth, inner, tag="div"):
    """Wrap `inner` in `depth` levels, alternating plain divs and custom elements."""
    for level in range(depth):
        name = tag if level % 3 else "x-wrap"
        style = ' style="display:contents"' if level % 5 == 4 else ""
        inner = f"<{name} class='l{level}'{style}>{inner}</{name}>"
    return inner


def page():
    links = "".join(f'<a href="/nav/{i}">Nav {i}</a>' for i in range(HEADER_LINKS))
    search = nest(14, '<form action="/"><textarea role="combobox" aria-label="Search privately"'
                      ' name="q" rows="1"></textarea><button type="submit">Search</button></form>')
    results = "".join(
        nest(13, f'<article><h2><a href="/r/{i}">Result title {i}: Mind2Web</a></h2>'
                 f'<p>Snippet {i}</p></article>')
        for i in range(RESULTS)
    )
    return f"""<!doctype html><meta charset="utf-8"><title>realsite</title>
<style>
body{{margin:0;font:14px sans-serif}}
#nav{{display:flex;flex-wrap:wrap;gap:2px;font-size:9px}}
textarea{{width:400px;height:30px}}
</style>
<x-app><div id="header">{search}<nav id="nav">{links}</nav></div>
<main id="main">{results}</main>
<footer><a href="/last">Footer last link</a></footer></x-app>"""


class Fixture(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        body = page().encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_):
        pass


def wait_until(fn, timeout=20.0, interval=0.1):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        value = fn()
        if value:
            return value
        time.sleep(interval)
    return None


def terminate(process, timeout=5):
    if process is None or process.poll() is not None:
        return
    process.terminate()
    try:
        process.wait(timeout=timeout)
    except subprocess.TimeoutExpired:
        process.kill()
        process.wait()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    parser.add_argument("--display")
    args = parser.parse_args()

    binary = pathlib.Path(args.binary).resolve()
    session = pathlib.Path(f"/tmp/nautaz-e2e-realsite-{os.getpid()}")
    session.mkdir(mode=0o700)
    for sub in ("home", "tmp", "artifacts"):
        (session / sub).mkdir()
    print(f"session: {session}")

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Fixture)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    base = f"http://127.0.0.1:{server.server_port}"
    app = None
    results = []

    def check(name, condition, detail=""):
        results.append((name, bool(condition)))
        print(("PASS " if condition else "FAIL ") + name
              + (f"  [{json.dumps(detail)[:600]}]" if detail and not condition else ""))

    try:
        display = args.display or os.environ.get("DISPLAY")
        if not display:
            raise SystemExit("no display: export DISPLAY or pass --display")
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
            if ok is None:
                return reply
            if ok:
                assert reply["ok"], reply
                return reply["result"]
            assert not reply["ok"], reply
            return reply["error"]

        space = call("space.create", {"viewport": {"width": 1280, "height": 800}})["space"]
        call("navigate", {"space": space, "url": base + "/"})
        assert wait_until(lambda: call("status", {"space": space})["phase"] == "loaded"), "load timeout"
        call("wait", {"space": space, "condition": {"kind": "text", "text": "Footer last link"}})

        # Deep search box (depth > 8) is found by role with the default maxDepth.
        combo = call("snapshot", {"space": space, "role": "combobox"})
        box = combo["nodes"][0] if combo["nodes"] else None
        check("default snapshot finds the deep combobox by role",
              combo["count"] == 1 and box["tag"] == "textarea" and box["name"] == "Search privately"
              and box["editable"] is True, combo)
        check("the combobox really is deeper than the old default (8)",
              box is not None and box["depth"] > 8, box)
        check("default depth walk is not truncated", combo["depthTruncated"] is False
              and combo["truncated"] is False, combo)

        headings = call("snapshot", {"space": space, "role": "heading"})
        titles = [node["name"] for node in headings["nodes"]]
        check("result headings inside article/custom elements are readable",
              headings["total"] == RESULTS and titles[0] == "Result title 0: Mind2Web", headings)
        result_links = call("snapshot", {"space": space, "role": "link", "text": "Mind2Web"})
        check("result links are found by role+text",
              result_links["total"] == RESULTS
              and all(node["depth"] > 8 for node in result_links["nodes"]), result_links)

        # An explicit shallow depth is honoured but reported, never silent.
        shallow = call("snapshot", {"space": space, "role": "combobox", "maxDepth": 8})
        check("explicit maxDepth:8 cuts the deep box and says so",
              shallow["count"] == 0 and shallow["depthTruncated"] is True
              and shallow["truncated"] is True, shallow)

        # total is the real match count and cursor reaches past the probe collection cap.
        first = call("snapshot", {"space": space, "limit": 500})
        expected_min = HEADER_LINKS + RESULTS * 2 + 3
        check("full snapshot total counts every match (not the trimmed collection)",
              first["total"] >= expected_min and first["truncated"] is True
              and first["nextCursor"] == first["count"], {k: first[k] for k in ("count", "total", "nextCursor")})
        seen = [node["ref"] for node in first["nodes"]]
        names = [node["name"] for node in first["nodes"]]
        cursor = first["nextCursor"]
        pages = 1
        while cursor is not None and pages < 20:
            snap = call("snapshot", {"space": space, "limit": 500, "cursor": cursor})
            if snap["count"] == 0:
                break
            seen += [node["ref"] for node in snap["nodes"]]
            names += [node["name"] for node in snap["nodes"]]
            cursor = snap["nextCursor"]
            pages += 1
        check("cursor pages through every node to the footer",
              cursor is None and len(seen) == first["total"] and "Footer last link" in names,
              {"pages": pages, "seen": len(seen), "total": first["total"], "cursor": cursor})
        check("paged nodes do not repeat", len(set(seen)) == len(seen), len(seen) - len(set(seen)))

        # The deep box ref is actionable: the hit-test passes and the box takes the focus.
        combo = call("snapshot", {"space": space, "role": "combobox"})
        clicked = call("click", {"space": space, "ref": combo["nodes"][0]["ref"],
                                 "revision": combo["revision"]})
        check("click by ref hits the deep combobox",
              (clicked.get("target") or {}).get("name") == "Search privately", clicked)

        def focused():
            reply = call("type", {"space": space, "text": "x"}, ok=None)
            return reply if reply.get("ok") else None

        typed = wait_until(focused, 5, 0.2)
        target = ((typed or {}).get("result") or {}).get("target") or {}
        check("typing after the ref click lands in the deep combobox",
              target.get("name") == "Search privately" and target.get("editable") is True, typed)
    finally:
        if app is not None and app.poll() is None:
            try:
                app.stdin.write(json.dumps({"id": "bye", "method": "shutdown"}) + "\n")
                app.stdin.flush()
                app.wait(timeout=15)
            except Exception:
                pass
        terminate(app)
        server.shutdown()

    passed = sum(1 for _, ok in results if ok)
    print(f"\n{passed}/{len(results)} passed")
    sys.exit(0 if results and passed == len(results) else 1)


if __name__ == "__main__":
    main()
