#!/usr/bin/env python3
"""F30 advanced capture E2E.

Covers viewport (legacy), cursor overlay, clip, element refs, full-page tile
stitching, stale refs, format rejection and CAPTURE_TOO_LARGE.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  python3 examples/e2e_s2_capture.py $PWD/target/debug/nautaz --xephyr :9
"""
import argparse
import http.server
import json
import os
import pathlib
import queue
import shutil
import struct
import subprocess
import sys
import threading
import time
import urllib.parse
import uuid
import zlib

TALL = """<!doctype html><meta charset="utf-8"><title>Tall</title>
<style>
html,body{margin:0;padding:0;width:1000px;height:2200px;background:#fff;font:20px sans-serif}
#marker{position:absolute;left:0;top:0;width:1000px;height:2200px;z-index:0;
background:repeating-linear-gradient(0deg,#fff 0,#fff 100px,#e7eef0 100px,#e7eef0 200px)}
#seed{position:absolute;left:20px;top:20px;width:100px;height:40px;z-index:2}
#target{position:absolute;left:40px;top:700px;width:200px;height:100px;z-index:2;
background:#236f7a;color:#fff;text-align:center;line-height:100px}
#large{position:absolute;left:0;top:1000px;width:900px;height:700px;z-index:2;background:#d6ae60}
</style>
<div id="marker"></div>
<button id="seed" type="button">seed</button>
<div id="target" role="button">Target</div>
<div id="large" role="button">Large</div>"""

HUGE = """<!doctype html><meta charset="utf-8"><title>Huge</title>
<style>html,body{margin:0;width:1000px;height:9000px;background:#fff}</style>
<div style="height:9000px">huge</div>"""

PAGES = {"/tall": TALL, "/huge": HUGE, "/one": "<!doctype html><title>One</title><p>One</p>"}


class Fixture(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        path = urllib.parse.urlparse(self.path).path
        body = PAGES.get(path, "<title>other</title>other").encode()
        self.send_response(200 if path in PAGES else 404)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.end_headers()
        self.wfile.write(body)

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


def png_size(path):
    data = pathlib.Path(path).read_bytes()
    assert data[:8] == b"\x89PNG\r\n\x1a\n", data[:8]
    return struct.unpack(">II", data[16:24])


def png_rgba(path):
    """Decode the PNGs written by Nautaz (8-bit RGBA, non-interlaced)."""
    data = pathlib.Path(path).read_bytes()
    assert data[:8] == b"\x89PNG\r\n\x1a\n"
    offset = 8
    width = height = None
    payload = bytearray()
    while offset < len(data):
        length = struct.unpack(">I", data[offset : offset + 4])[0]
        kind = data[offset + 4 : offset + 8]
        chunk = data[offset + 8 : offset + 8 + length]
        offset += 12 + length
        if kind == b"IHDR":
            width, height, depth, color, _, _, interlace = struct.unpack(">IIBBBBB", chunk)
            assert (depth, color, interlace) == (8, 6, 0), (depth, color, interlace)
        elif kind == b"IDAT":
            payload.extend(chunk)
        elif kind == b"IEND":
            break
    raw = zlib.decompress(payload)
    stride = width * 4
    rows = []
    previous = bytearray(stride)
    pos = 0
    for _ in range(height):
        filter_type = raw[pos]
        pos += 1
        row = bytearray(raw[pos : pos + stride])
        pos += stride
        if filter_type == 1:
            for i in range(4, stride):
                row[i] = (row[i] + row[i - 4]) & 0xFF
        elif filter_type == 2:
            for i in range(stride):
                row[i] = (row[i] + previous[i]) & 0xFF
        elif filter_type == 3:
            for i in range(stride):
                left = row[i - 4] if i >= 4 else 0
                row[i] = (row[i] + ((left + previous[i]) // 2)) & 0xFF
        elif filter_type == 4:
            for i in range(stride):
                left = row[i - 4] if i >= 4 else 0
                up = previous[i]
                up_left = previous[i - 4] if i >= 4 else 0
                p = left + up - up_left
                pa, pb, pc = abs(p - left), abs(p - up), abs(p - up_left)
                predictor = left if pa <= pb and pa <= pc else (up if pb <= pc else up_left)
                row[i] = (row[i] + predictor) & 0xFF
        assert filter_type in (0, 1, 2, 3, 4)
        rows.append(bytes(row))
        previous = row
    return width, height, rows


def pixel(rows, x, y):
    offset = x * 4
    return tuple(rows[y][offset : offset + 3])


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    parser.add_argument("--xephyr", metavar="DISPLAY")
    parser.add_argument("--display")
    args = parser.parse_args()

    binary = pathlib.Path(args.binary).resolve()
    session = pathlib.Path(f"/tmp/nautaz-e2e-capture-{os.getpid()}")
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
            time.sleep(0.25)

        space = call("space.create", {"viewport": {"width": 800, "height": 600}})["space"]
        call("navigate", {"space": space, "url": base + "/tall"})
        loaded(space)

        # Legacy viewport shape and explicit no-cursor.
        viewport = call("screenshot", {"space": space})
        check(
            "legacy viewport capture",
            viewport["mode"] == "viewport"
            and (viewport["width"], viewport["height"]) == (800, 600)
            and viewport["cursorIncluded"] is False
            and png_size(viewport["path"]) == (800, 600),
            viewport,
        )

        # A click records the synthetic agent cursor; default stays excluded.
        clicked = call("click", {"space": space, "x": 50, "y": 40})
        check("seed click sets cursor", clicked["accepted"] is True, clicked)
        plain = call("screenshot", {"space": space, "cursor": False})
        with_cursor = call("screenshot", {"space": space, "cursor": True})
        check(
            "cursor flag defaults false and can be included",
            plain["cursorIncluded"] is False
            and with_cursor["cursorIncluded"] is True
            and pathlib.Path(with_cursor["path"]).read_bytes()
            != pathlib.Path(plain["path"]).read_bytes(),
            with_cursor,
        )

        clip = call(
            "screenshot",
            {
                "space": space,
                "mode": "clip",
                "clip": {"x": 10, "y": 10, "width": 200, "height": 100},
            },
        )
        check(
            "clip crops exact dimensions",
            clip["mode"] == "clip"
            and (clip["width"], clip["height"]) == (200, 100)
            and png_size(clip["path"]) == (200, 100),
            clip,
        )

        # Scroll the element into view, then use its actionable F22 ref.
        call("scrollTo", {"space": space, "y": 700})
        snapshot = call("snapshot", {"space": space, "limit": 100})
        target = next(
            node
            for node in snapshot["nodes"]
            if node.get("role") == "button" and node.get("name") == "Target"
        )
        element = call(
            "screenshot",
            {
                "space": space,
                "mode": "element",
                "ref": target["ref"],
                "revision": snapshot["revision"],
            },
        )
        element_pixels = png_rgba(element["path"])[2]
        check(
            "element capture uses ref and exact rect",
            element["mode"] == "element"
            and (element["width"], element["height"]) == (200, 100)
            and element["ref"] == target["ref"]
            and png_size(element["path"]) == (200, 100)
            and pixel(element_pixels, 10, 50) == (35, 111, 122),
            element,
        )

        # An element larger than the viewport is a precise error, never a silent crop.
        call("scrollTo", {"space": space, "y": 1000})
        large_snapshot = call("snapshot", {"space": space, "limit": 100})
        large = next(
            node
            for node in large_snapshot["nodes"]
            if node.get("role") == "button" and node.get("name") == "Large"
        )
        clipped = call(
            "screenshot",
            {
                "space": space,
                "mode": "element",
                "ref": large["ref"],
                "revision": large_snapshot["revision"],
            },
            ok=False,
        )
        check(
            "element larger than viewport -> CAPTURE_ELEMENT_CLIPPED",
            clipped["code"] == "CAPTURE_ELEMENT_CLIPPED" and "viewport" in clipped["message"],
            clipped,
        )

        # Navigate away, then try the old ref: the page registry/navigation changed.
        call("navigate", {"space": space, "url": base + "/one"})
        loaded(space)
        stale = call(
            "screenshot",
            {
                "space": space,
                "mode": "element",
                "ref": target["ref"],
                "revision": snapshot["revision"],
            },
            ok=False,
        )
        check("stale element ref is rejected", stale["code"] == "STALE_REFERENCE", stale)

        call("navigate", {"space": space, "url": base + "/tall"})
        loaded(space)
        call("scrollTo", {"space": space, "y": 500})
        full = call("screenshot", {"space": space, "mode": "fullPage"})
        restored = call("scrollBy", {"space": space, "dx": 0, "dy": 0})
        check("fullPage restores original scroll", restored["scrollY"] == 500, restored)
        full_width, full_height, full_pixels = png_rgba(full["path"])
        check(
            "fullPage stitches document dimensions",
            full["mode"] == "fullPage"
            and (full["width"], full["height"]) == (1000, 2200)
            and full["scrollRestored"] is True
            and full["truncated"] is False
            and full["tileCount"] >= 2
            and (full_width, full_height) == (1000, 2200)
            and {pixel(full_pixels, 500, 50), pixel(full_pixels, 500, 150)}
            == {(255, 255, 255), (231, 238, 240)}
            and pixel(full_pixels, 60, 760) == (35, 111, 122),
            full,
        )

        huge = call("navigate", {"space": space, "url": base + "/huge"})
        loaded(space)
        too_large = call(
            "screenshot",
            {"space": space, "mode": "fullPage"},
            ok=False,
        )
        check(
            "fullPage over bounds -> CAPTURE_TOO_LARGE",
            too_large["code"] == "CAPTURE_TOO_LARGE"
            and "9000" in too_large["message"],
            too_large,
        )

        bad_format = call(
            "screenshot",
            {"space": space, "format": "jpeg"},
            ok=False,
        )
        check(
            "jpeg -> UNSUPPORTED_FORMAT",
            bad_format["code"] == "UNSUPPORTED_FORMAT"
            and "png" in bad_format["message"],
            bad_format,
        )

        invalid_clip = call(
            "screenshot",
            {
                "space": space,
                "mode": "clip",
                "clip": {"x": -1, "y": 0, "width": 20, "height": 20},
            },
            ok=False,
        )
        check("invalid clip -> INVALID_CAPTURE_CLIP", invalid_clip["code"] == "INVALID_CAPTURE_CLIP", invalid_clip)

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
    print("PASS F30 advanced captures")
    shutil.rmtree(session, ignore_errors=True)
    sys.exit(0)


if __name__ == "__main__":
    main()
