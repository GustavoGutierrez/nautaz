#!/usr/bin/env python3
"""Spec 019 E2E with real CEF, headless: agent cursor and actions in recordings, MP4 and
configurable output folders.

Covers:
  A. `record` draws the agent cursor (default on) with eased glides between targets, click
     ripples (single/double/right), drag path, wheel arrow and the key/typing caption;
     typed text in a password field is captioned as bullets and never reaches the sidecar.
     Overlay pixels are detected in the decoded frames (brand Canal/Tinta inks).
  B. `format:"mp4"` (VP9, built-in muxer) validated by ffprobe and played by Chromium
     itself (<video> readyState/duration); `mp4`+`vp8` and `webm`+`h264` refused; H.264
     through the system ffmpeg (faststart) when available; `RECORDING_CODEC_UNAVAILABLE`
     when PATH hides ffmpeg.
  C. `artifacts dirs|setDirs|reset|setDefaults` at runtime, precedence
     flag > env > saved > NAUTAZ_ARTIFACTS, refused folders (system, profile, symlink,
     relative), the saved default format, quota usage and `nautaz artifacts prune` over a
     custom folder without touching the user's own files.
  D. Long sessions: 2 h / 30 min / 1-4 GiB limits, idle pauses cut by default (ffprobe
     duration much shorter than the wall clock, also with H.264), `idle:"keep"` keeps them,
     the 2 s tail after `record stop`.

Requires `--features cef-engine,recording` (or desktop,recording), ffprobe/ffmpeg in PATH.
Runs headless (no display, no window):
  env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s3_recording019.py $PWD/target/debug/nautaz \
      [--samples DIR]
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

PAGE = """<!doctype html><meta charset="utf-8"><title>rec019</title>
<style>
body{margin:0;font:18px sans-serif;background:#ffffff;height:2400px}
#btn{position:absolute;left:60px;top:40px;width:200px;height:50px;font-size:18px}
#field{position:absolute;left:340px;top:40px;width:300px;height:36px;font-size:18px}
#pass{position:absolute;left:340px;top:120px;width:300px;height:36px;font-size:18px}
#drag{position:absolute;left:760px;top:300px;width:120px;height:80px;background:#e8e8e8}
p{position:absolute;left:60px;top:520px;color:#333}
</style>
<button id="btn" onclick="document.title='clicked:'+(++window.n)"
  oncontextmenu="event.preventDefault();document.title='context'">Botón</button>
<input id="field" aria-label="Nombre">
<input id="pass" type="password" aria-label="Clave">
<div id="drag" draggable="false">drag</div>
<p>Spec 019 fixture</p>
<script>window.n=0;</script>"""

VIDEO_PAGE = """<!doctype html><meta charset="utf-8"><title>loading</title>
<video id="v" muted preload="auto" src="/media/%s"></video>
<script>
const v=document.getElementById('v');
v.addEventListener('loadedmetadata',()=>{document.title='meta:'+v.duration.toFixed(2)+':'+v.videoWidth+'x'+v.videoHeight;});
v.addEventListener('error',()=>{document.title='err:'+(v.error&&v.error.code);});
</script>"""

CANAL = (0x23, 0x6F, 0x7A)
TINTA = (0x17, 0x2A, 0x30)
SECRET = "S3cr3t-Pa55!"


class Fixture(http.server.BaseHTTPRequestHandler):
    media = None

    def do_GET(self):
        if self.path.startswith("/media/") and Fixture.media:
            name = pathlib.Path(self.path[len("/media/"):]).name
            path = Fixture.media / name
            if not path.exists():
                self.send_error(404)
                return
            data = path.read_bytes()
            kind = "video/mp4" if name.endswith(".mp4") else "video/webm"
            # Range support: Chromium seeks to the moov at the end of the MP4.
            start, end = 0, len(data) - 1
            header = self.headers.get("Range")
            if header and header.startswith("bytes="):
                first, _, last = header[6:].partition("-")
                start = int(first or 0)
                end = int(last) if last else len(data) - 1
                self.send_response(206)
                self.send_header("Content-Range", f"bytes {start}-{end}/{len(data)}")
            else:
                self.send_response(200)
            self.send_header("Content-Type", kind)
            self.send_header("Accept-Ranges", "bytes")
            self.send_header("Content-Length", str(end - start + 1))
            self.end_headers()
            self.wfile.write(data[start:end + 1])
            return
        if self.path.startswith("/video/"):
            body = (VIDEO_PAGE % pathlib.Path(self.path[len("/video/"):]).name).encode()
        else:
            body = PAGE.encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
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


def ffprobe(path):
    out = subprocess.run(
        ["ffprobe", "-v", "error", "-count_frames", "-show_entries",
         "format=format_name,duration:stream=codec_name,width,height,nb_read_frames,pix_fmt",
         "-of", "json", str(path)], capture_output=True, text=True, check=False)
    if out.returncode != 0:
        return None
    data = json.loads(out.stdout)
    stream = data["streams"][0]
    return {"format": data["format"]["format_name"], "duration": float(data["format"].get("duration", 0)),
            "codec": stream["codec_name"], "width": stream["width"], "height": stream["height"],
            "frames": int(stream.get("nb_read_frames", 0)), "pix_fmt": stream.get("pix_fmt")}


def decode_errors(path):
    out = subprocess.run(["ffmpeg", "-v", "error", "-i", str(path), "-enc_time_base", "-1", "-f", "null", "-"],
                         capture_output=True, text=True, check=False)
    return out.returncode, out.stderr.strip()


def top_boxes(path):
    data = pathlib.Path(path).read_bytes()
    boxes, at = [], 0
    while at + 8 <= len(data):
        size, kind = struct.unpack(">I4s", data[at:at + 8])
        if size == 1:
            size = struct.unpack(">Q", data[at + 8:at + 16])[0]
        boxes.append(kind.decode("latin-1"))
        if size < 8:
            break
        at += size
    return boxes


def frames_rgb(path, width, height, vf=None):
    """Decoded frames (rgb24) at `width`x`height` after an optional filter."""
    args = ["ffmpeg", "-v", "error", "-i", str(path)]
    args += ["-vf", vf] if vf else []
    args += ["-vsync", "passthrough", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"]
    out = subprocess.run(args, capture_output=True, check=False)
    size = width * height * 3
    return [out.stdout[i:i + size] for i in range(0, len(out.stdout) - size + 1, size)]


def near(pixel, color, tolerance=28):
    return all(abs(a - b) <= tolerance for a, b in zip(pixel, color))


def teal(pixel):
    """Canal-like hue (green and blue well above red), whatever the blend with the page."""
    return pixel[1] - pixel[0] > 20 and pixel[2] - pixel[0] > 20


def count_teal(frame):
    return sum(1 for i in range(0, len(frame), 3) if teal(frame[i:i + 3]))


def count_color(frame, color, tolerance=28):
    return sum(1 for i in range(0, len(frame), 3) if near(frame[i:i + 3], color, tolerance))


def centroid(frame, width, color):
    xs = ys = n = 0
    for i in range(0, len(frame), 3):
        if near(frame[i:i + 3], color):
            p = i // 3
            xs += p % width
            ys += p // width
            n += 1
    return (round(xs / n), round(ys / n)) if n >= 3 else None


class App:
    def __init__(self, binary, env, args, log):
        self.process = subprocess.Popen([str(binary), "--service", *args], stdin=subprocess.PIPE,
                                        stdout=subprocess.PIPE, stderr=log, text=True, bufsize=1, env=env)
        self.responses = queue.Queue()
        self.counter = 0
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self):
        for line in self.process.stdout:
            try:
                self.responses.put(json.loads(line))
            except ValueError:
                print("Non-JSON stdout:", line, file=sys.stderr)

    def call(self, method, params=None, ok=True):
        self.counter += 1
        request = {"id": str(self.counter), "method": method}
        if params is not None:
            request["params"] = params
        self.process.stdin.write(json.dumps(request) + "\n")
        self.process.stdin.flush()
        reply = self.responses.get(timeout=90)
        # A request that does not parse (unknown field) is answered with id "invalid".
        assert reply["id"] == str(self.counter) or (not ok and reply["id"] == "invalid"), reply
        if ok:
            assert reply["ok"], (method, params, reply)
            return reply["result"]
        assert not reply["ok"], (method, params, reply)
        return reply["error"]

    def stop_recording(self, space):
        return self.stop_recording_with(space, {})

    def stop_recording_with(self, space, extra):
        """`record stop`, then wait for the worker when finalization outlived the stop
        budget (`state:"stopping"`, a loaded machine)."""
        result = self.call("record", {"space": space, "action": "stop", **extra})["recording"]
        if result["state"] == "stopped":
            return result
        end = time.monotonic() + 60
        while time.monotonic() < end:
            time.sleep(0.2)
            live = self.call("status", {"space": space})["recording"]
            if live and live["state"] == "stopped" and live["id"] == result["id"]:
                return live
        return result

    def stop(self):
        if self.process.poll() is not None:
            return self.process.returncode
        try:
            self.call("shutdown")
            self.process.wait(timeout=20)
        except Exception:  # noqa: BLE001 - best effort
            self.process.terminate()
            try:
                self.process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                self.process.kill()
                self.process.wait()
        return self.process.returncode


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    parser.add_argument("--samples", help="copy demo videos (webm + mp4) into this folder")
    args = parser.parse_args()
    for tool in ("ffprobe", "ffmpeg"):
        if not shutil.which(tool):
            raise SystemExit(f"{tool} not found in PATH")
    binary = pathlib.Path(args.binary).resolve()
    session = pathlib.Path(f"/tmp/nautaz-e2e-rec019-{os.getpid()}")
    session.mkdir(mode=0o700)
    for sub in ("home", "tmp", "artifacts", "config", "media"):
        (session / sub).mkdir()
    Fixture.media = session / "media"
    print(f"session: {session}")
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Fixture)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    base = f"http://127.0.0.1:{server.server_port}"
    results = []
    metrics = {}
    apps = []

    def check(name, condition, detail=""):
        results.append((name, bool(condition)))
        print(("PASS " if condition else "FAIL ") + name + (f"  [{str(detail)[:600]}]" if detail and not condition else ""))

    env = {k: v for k, v in os.environ.items() if k not in ("DISPLAY", "WAYLAND_DISPLAY")}
    env["LD_LIBRARY_PATH"] = str(binary.parent) + (":" + env["LD_LIBRARY_PATH"] if env.get("LD_LIBRARY_PATH") else "")
    env.update(HOME=str(session / "home"), TMPDIR=str(session / "tmp"),
               XDG_CONFIG_HOME=str(session / "home" / ".config"), XDG_CACHE_HOME=str(session / "home" / ".cache"),
               NAUTAZ_ARTIFACTS=str(session / "artifacts"), NAUTAZ_CONFIG_DIR=str(session / "config"),
               NAUTAZ_PROFILE=str(session / "profile"), LANG="es_ES.UTF-8", LC_ALL="", LC_MESSAGES="")
    for key in ("NAUTAZ_RECORDINGS_DIR", "NAUTAZ_SCREENSHOTS_DIR", "NAUTAZ_PDF_DIR", "NAUTAZ_EVIDENCE_DIR", "NAUTAZ_FFMPEG"):
        env.pop(key, None)
    recordings = session / "artifacts" / "recordings"
    ffmpeg_available = False
    try:
        log = open(session / "app.log", "wb")
        app = App(binary, env, [], log)
        apps.append(app)
        call = app.call

        caps = call("capabilities")
        rcaps = caps.get("recording", {})
        ffmpeg_available = bool(rcaps.get("ffmpeg", {}).get("available"))
        check("S019 capabilities: formats, containers, cursor/actions on by default, ffmpeg facts",
              rcaps.get("formats") == ["webm", "mp4"] and rcaps.get("containers") == {"webm": ["vp8", "vp9"], "mp4": ["vp9", "h264"]}
              and rcaps.get("cursor", {}).get("default") is True and rcaps.get("actions", {}).get("default") is True
              and isinstance(rcaps.get("ffmpeg"), dict) and rcaps.get("defaultFormat") == "webm"
              and (("h264" in rcaps.get("codecs", [])) == ffmpeg_available), rcaps)
        check("S019 capabilities: artifacts command and effective folders",
              "artifacts" in caps["commands"] and caps["artifacts"]["folders"]["dirs"]["recordings"]["path"] == str(recordings)
              and caps["artifacts"]["folders"]["dirs"]["recordings"]["via"] == "artifacts"
              and rcaps.get("dir") == str(recordings), caps.get("artifacts"))

        space = call("space.create", {"viewport": {"width": 1280, "height": 800}})["space"]
        call("navigate", {"space": space, "url": base + "/page"})
        assert wait_until(lambda: call("status", {"space": space})["phase"] == "loaded"), "load timeout"
        time.sleep(0.4)

        # ---- A. overlay ---------------------------------------------------------------
        started = call("record", {"space": space, "action": "start", "fps": 15})["recording"]
        check("S019 record defaults: webm/vp8 with cursor and actions on",
              started["format"] == "webm" and started["codec"] == "vp8" and started["cursor"] is True
              and started["actions"] is True and started["encoder"] is None, started)
        time.sleep(0.3)
        t0 = time.monotonic()
        call("click", {"space": space, "x": 160, "y": 65})
        first_click_s = time.monotonic() - t0
        time.sleep(0.6)
        call("click", {"space": space, "x": 490, "y": 58})
        call("type", {"space": space, "text": "hola nautaz"})
        call("press", {"space": space, "key": "ctrl+a"})
        time.sleep(0.4)
        call("click", {"space": space, "x": 490, "y": 138})
        call("type", {"space": space, "text": SECRET})
        time.sleep(0.4)
        call("click", {"space": space, "x": 160, "y": 65, "clickCount": 2})
        time.sleep(0.4)
        call("click", {"space": space, "x": 160, "y": 65, "button": "right"})
        time.sleep(0.4)
        call("drag", {"space": space, "from": {"x": 800, "y": 330}, "to": {"x": 1100, "y": 600}, "steps": 8})
        call("wheel", {"space": space, "x": 640, "y": 450, "deltaY": -240})
        time.sleep(0.8)
        call("scrollTo", {"space": space, "edge": "top"})
        time.sleep(0.3)
        title = call("status", {"space": space})["title"]
        stopped = app.stop_recording(space)
        main = pathlib.Path(stopped["path"])
        sidecar = json.loads(main.with_suffix(".json").read_text())
        sidecar_text = main.with_suffix(".json").read_text()
        overlay = sidecar.get("overlay", {})
        captions = overlay.get("captions", [])
        check("S019 actions reached the page while gliding", title == "context", title)
        check("S019 a pointer action waits for the cursor glide (bounded)", 0.15 <= first_click_s <= 1.5, first_click_s)
        check("S019 sidecar logs the captions: visible text, key chord and masked password",
              "Escribiendo «hola nautaz»" in captions and "Ctrl+A" in captions and "Escribiendo •••" in captions, captions)
        check("S019 the typed secret never reaches the sidecar or status",
              SECRET not in sidecar_text and SECRET not in json.dumps(stopped), captions)
        marks = overlay.get("marks", {})
        check("S019 marks per kind (click, drag, wheel, caption, move)",
              marks.get("click", 0) >= 5 and marks.get("drag") == 1 and marks.get("wheel") == 1
              and marks.get("caption", 0) >= 3 and marks.get("move", 0) >= 4, marks)
        check("S019 synthesized frames keep the overlay animated on a static page",
              stopped["synthesized"] > 5 and stopped["captured"] + stopped["synthesized"]
              == stopped["encoded"] + stopped["droppedQueue"] + stopped["droppedLimit"], stopped)
        probe = ffprobe(main)
        rc, errors = decode_errors(main)
        check("S019 overlay recording is a valid WebM (frames == encoded)",
              probe and probe["codec"] == "vp8" and probe["frames"] == stopped["encoded"] and rc == 0,
              (probe, stopped["encoded"], errors[:200]))
        small = frames_rgb(main, 320, 200, "scale=320:200:flags=neighbor")
        positions = {c for c in (centroid(f, 320, CANAL) for f in small) if c}
        check("S019 the cursor moves through many positions (eased glides, not jumps)",
              len(positions) >= 12, sorted(positions)[:40])
        # Ripple: Canal pixels up-left of the button click point (the cursor arrow extends
        # down-right of its tip, so only a ring paints there).
        ring = frames_rgb(main, 24, 24, "crop=24:24:130:35")
        ring_max = max((count_teal(f) for f in ring), default=0)
        check("S019 click ripple painted around the click point", ring_max >= 12, ring_max)
        caption = frames_rgb(main, 400, 70, "crop=400:70:440:700")
        caption_max = max((count_color(f, TINTA, 24) for f in caption), default=0)
        check("S019 caption chip painted at the bottom center", caption_max >= 1500, caption_max)
        metrics.update(encode_avg_ms=stopped["encodeAvgUs"] / 1000, encode_max_ms=stopped["encodeMaxUs"] / 1000,
                       synthesized=stopped["synthesized"], encoded=stopped["encoded"], first_click_s=round(first_click_s, 3))
        check("S019 overlay keeps the encoder within budget (avg < 33 ms)", stopped["encodeAvgUs"] < 33_000, metrics)

        # Off: no cursor, no actions -> no Canal pixels at all.
        call("record", {"space": space, "action": "start", "fps": 10, "cursor": False, "actions": False})
        call("click", {"space": space, "x": 160, "y": 65})
        time.sleep(0.5)
        plain = app.stop_recording(space)
        plain_frames = frames_rgb(plain["path"], 320, 200, "scale=320:200:flags=neighbor")
        check("S019 cursor:false + actions:false draws nothing and never glides",
              # At most one synthesized frame: the last picture repeated at the end of the tail.
              plain["cursor"] is False and plain["actions"] is False and plain["synthesized"] <= 1
              and all(count_teal(f) < 3 for f in plain_frames), plain)

        # ---- B. MP4 -----------------------------------------------------------------
        errors = [call("record", {"space": space, "action": "start", "format": "mp4", "codec": "vp8"}, ok=False)["code"],
                  call("record", {"space": space, "action": "start", "format": "webm", "codec": "h264"}, ok=False)["code"],
                  call("record", {"space": space, "action": "start", "format": "mkv"}, ok=False)["code"]]
        check("S019 mp4+vp8, webm+h264 and unknown formats are INVALID_ARGUMENT", errors == ["INVALID_ARGUMENT"] * 3, errors)
        mp4_start = call("record", {"space": space, "action": "start", "format": "mp4", "fps": 15})["recording"]
        call("click", {"space": space, "x": 490, "y": 58})
        call("type", {"space": space, "text": " mp4"})
        time.sleep(0.8)
        mp4 = app.stop_recording(space)
        mp4_path = pathlib.Path(mp4["path"])
        mprobe = ffprobe(mp4_path)
        mrc, merr = decode_errors(mp4_path)
        check("S019 format mp4 takes VP9 by default", mp4_start["codec"] == "vp9" and mp4["format"] == "mp4", mp4_start)
        check("S019 MP4 VP9: ffprobe mov/mp4, vp9, 1280x800, frames == encoded, clean decode",
              mprobe and "mp4" in mprobe["format"] and mprobe["codec"] == "vp9" and mprobe["width"] == 1280
              and mprobe["frames"] == mp4["encoded"] and mrc == 0, (mprobe, mp4["encoded"], merr[:300]))
        check("S019 MP4 duration matches the timeline",
              mprobe and abs(mprobe["duration"] * 1000 - mp4["durationMs"]) <= 80, (mprobe, mp4["durationMs"]))
        check("S019 MP4 layout ftyp, mdat, moov (moov at the end) and 0600",
              top_boxes(mp4_path) == ["ftyp", "mdat", "moov"] and (mp4_path.stat().st_mode & 0o777) == 0o600
              and mp4_path.suffix == ".mp4", top_boxes(mp4_path))
        # Chromium plays its own recordings (MP4 VP9 and WebM).
        for path, label in ((mp4_path, "mp4"), (main, "webm")):
            shutil.copy(path, session / "media" / path.name)
            viewer = call("space.create", {"viewport": {"width": 640, "height": 400}})["space"]
            call("navigate", {"space": viewer, "url": f"{base}/video/{path.name}"})
            played = wait_until(lambda: (lambda t: t if t.startswith(("meta:", "err:")) else None)(
                call("status", {"space": viewer})["title"]), 20)
            ok = bool(played) and played.startswith("meta:") and played.endswith(":1280x800")
            duration = float(played.split(":")[1]) if ok else 0
            check(f"S019 Chromium <video> loads the {label} recording (metadata + size)",
                  ok and duration > 0.3, played)
            call("space.close", {"space": viewer})

        if ffmpeg_available:
            h264_start = call("record", {"space": space, "action": "start", "codec": "h264", "fps": 10})["recording"]
            call("click", {"space": space, "x": 160, "y": 65})
            time.sleep(1.2)
            h264 = app.stop_recording(space)
            hpath = pathlib.Path(h264["path"] or "/nonexistent")
            hprobe = ffprobe(hpath) if hpath.exists() else None
            hrc, herr = decode_errors(hpath) if hprobe else (1, "no file")
            check("S019 H.264 through the system ffmpeg: mp4, encoder reported",
                  h264_start["format"] == "mp4" and h264_start["encoder"] in ("libopenh264", "libx264", "h264_nvenc", "h264_qsv")
                  and h264["stopReason"] == "requested", (h264_start, h264))
            check("S019 H.264 file: ffprobe h264 yuv420p, constant rate, faststart (moov first), clean decode",
                  hprobe and hprobe["codec"] == "h264" and hprobe["pix_fmt"] == "yuv420p"
                  and top_boxes(hpath)[:2] == ["ftyp", "moov"] and hrc == 0
                  and abs(hprobe["frames"] - hprobe["duration"] * 10) <= 2 and (hpath.stat().st_mode & 0o777) == 0o600,
                  (hprobe, top_boxes(hpath), herr[:200]))
        else:
            check("S019 H.264 refused with RECORDING_CODEC_UNAVAILABLE (no ffmpeg encoder here)",
                  call("record", {"space": space, "action": "start", "codec": "h264"}, ok=False)["code"] == "RECORDING_CODEC_UNAVAILABLE")

        if args.samples:
            # Demo: cursor glides, click ripples, typing caption and a drag, in both formats.
            samples = pathlib.Path(args.samples)
            samples.mkdir(parents=True, exist_ok=True)
            metrics["samples"] = []
            for fmt in ("webm", "mp4"):
                call("record", {"space": space, "action": "start", "format": fmt, "fps": 30})
                time.sleep(0.4)
                call("click", {"space": space, "x": 160, "y": 65})
                time.sleep(0.5)
                call("click", {"space": space, "x": 490, "y": 58})
                call("fill", {"space": space, "text": "hola desde Nautaz"})
                time.sleep(0.6)
                call("press", {"space": space, "key": "Enter"})
                time.sleep(0.4)
                call("drag", {"space": space, "from": {"x": 800, "y": 330}, "to": {"x": 1050, "y": 560}, "steps": 10})
                call("click", {"space": space, "x": 160, "y": 65, "clickCount": 2})
                time.sleep(1.2)
                demo = app.stop_recording(space)
                target = samples / f"s019-demo.{fmt}"
                shutil.copy(demo["path"], target)
                metrics["samples"].append(str(target))

        # ---- D. long sessions: limits, idle skipping, tail ------------------------------
        check("S019 capabilities: 2 h wall-clock limit, 30 min default, 1/4 GiB, idle and tail",
              rcaps.get("maxDurationMs") == 7_200_000 and rcaps.get("defaultMaxDurationMs") == 1_800_000
              and rcaps.get("defaultMaxBytes") == 1 << 30 and rcaps.get("maxBytes") == 4 << 30
              and rcaps.get("maxDurationClock") == "wall"
              and rcaps.get("idle", {}).get("default") == "skip"
              and rcaps.get("tailMs", {}).get("default") == 2000, rcaps)
        long_ok = call("record", {"space": space, "action": "start", "maxDurationMs": 3_600_000,
                                  "maxBytes": 3 << 30})["recording"]
        call("record", {"space": space, "action": "stop", "tailMs": 0})
        check("S019 maxDurationMs above the old 10 min cap is accepted (1 h, 3 GiB)",
              long_ok["maxDurationMs"] == 3_600_000 and long_ok["maxBytes"] == 3 << 30, long_ok)
        check("S019 maxDurationMs over 2 h / idleThresholdMs with keep refused",
              call("record", {"space": space, "action": "start", "maxDurationMs": 7_200_001}, ok=False)["code"] == "INVALID_ARGUMENT"
              and call("record", {"space": space, "action": "start", "idle": "keep", "idleThresholdMs": 2000},
                       ok=False)["code"] == "INVALID_ARGUMENT")

        def idle_session(extra, pause, fmt="webm", codec=None):
            params = {"space": space, "action": "start", "fps": 10, "format": fmt, **extra}
            if codec:
                params["codec"] = codec
            begun = call("record", params)["recording"]
            t_start = time.monotonic()
            call("click", {"space": space, "x": 160, "y": 65})
            time.sleep(pause)
            call("click", {"space": space, "x": 160, "y": 65})
            time.sleep(0.3)
            done = app.stop_recording_with(space, {"tailMs": 0})
            wall = time.monotonic() - t_start
            return begun, done, ffprobe(done["path"]), wall

        begun, skipped, sprobe, swall = idle_session({}, 5.0)
        check("S019 idle skip (default): a 5 s pause is cut, video much shorter than the wall clock",
              begun["idle"] == "skip" and sprobe and sprobe["duration"] < swall - 3.0
              and skipped["idleSkips"] >= 1 and skipped["idleSkippedMs"] >= 3500
              and skipped["elapsedMs"] >= 5000 and skipped["durationMs"] < skipped["elapsedMs"] - 3000,
              (skipped, sprobe, swall))
        sidecar = json.loads(pathlib.Path(skipped["path"]).with_suffix(".json").read_text())
        check("S019 idle skip: sidecar reports wall/video time and the cut pauses",
              sidecar.get("wallMs", 0) >= 5000 and sidecar["idle"]["mode"] == "skip"
              and sidecar["idle"]["skips"] >= 1 and sidecar["idle"]["skippedMs"] >= 3500
              and sidecar["durationMs"] < sidecar["wallMs"], sidecar)
        _, kept, kprobe, kwall = idle_session({"idle": "keep"}, 5.0)
        check("S019 idle keep: the pause stays in the video",
              kprobe and kprobe["duration"] >= 5.0 and kept["idleSkips"] == 0 and kept["idleSkippedMs"] == 0,
              (kept, kprobe, kwall))
        metrics["idle"] = {"skipWall": round(swall, 2), "skipVideo": sprobe and sprobe["duration"],
                           "keepWall": round(kwall, 2), "keepVideo": kprobe and kprobe["duration"]}
        if ffmpeg_available:
            _, hskip, hprobe2, hwall = idle_session({}, 4.0, fmt="mp4", codec="h264")
            check("S019 idle skip with H.264 (constant frame rate): no repeated frames for the pause",
                  hprobe2 and hprobe2["duration"] < hwall - 2.0 and hskip["idleSkips"] >= 1, (hskip, hprobe2, hwall))

        def tail_session(stop_params):
            call("record", {"space": space, "action": "start", "fps": 10})
            time.sleep(0.2)
            call("click", {"space": space, "x": 160, "y": 65})
            t_stop = time.monotonic()
            done = app.stop_recording_with(space, stop_params)
            return done, ffprobe(done["path"]), time.monotonic() - t_stop

        no_tail, ntprobe, ntwait = tail_session({"tailMs": 0})
        tail, tprobe, twait = tail_session({})
        check("S019 tail: `record stop` keeps recording ~2 s by default and still returns path/sha256",
              tail["tailMs"] == 2000 and twait >= 1.9 and tail["state"] == "stopped" and tail["sha256"]
              and tprobe and ntprobe and tprobe["duration"] - ntprobe["duration"] >= 1.2
              and tprobe["duration"] >= 2.0, (tail, tprobe, twait, ntprobe))
        metrics["tail"] = {"withTail": tprobe and tprobe["duration"], "noTail": ntprobe and ntprobe["duration"],
                           "stopWaitS": round(twait, 2)}
        code, err = decode_errors(tail["path"])
        check("S019 tail/idle videos decode without errors", code == 0 and not err, err[:300])

        # ---- C. folders ---------------------------------------------------------------
        dirs = call("artifacts", {"action": "dirs"})
        check("S019 artifacts dirs: NAUTAZ_ARTIFACTS layout, config path, defaults",
              dirs["dirs"]["recordings"] == {**dirs["dirs"]["recordings"], "path": str(recordings), "via": "artifacts"}
              and dirs["dirs"]["screenshots"]["path"] == str(session / "artifacts")
              and dirs["config"] == str(session / "config" / "artifacts.json")
              and dirs["recordingDefaults"] == {"format": "webm", "codec": "vp8", "via": "default"}, dirs)
        videos = session / "Videos" / "nautaz"
        pictures = session / "Pictures"
        changed = call("artifacts", {"action": "setDirs", "recordings": str(videos), "screenshots": str(pictures)})
        check("S019 setDirs applies at once (via config), creates 0700 folders and saves 0600",
              changed["dirs"]["recordings"]["via"] == "config" and changed["dirs"]["recordings"]["path"] == str(videos)
              and (videos.stat().st_mode & 0o777) == 0o700
              and (session / "config" / "artifacts.json").stat().st_mode & 0o777 == 0o600, changed)
        call("record", {"space": space, "action": "start", "fps": 10})
        time.sleep(0.4)
        moved = app.stop_recording(space)
        shot = call("screenshot", {"space": space})
        check("S019 new recordings and screenshots land in the new folders without restart",
              pathlib.Path(moved["path"]).parent == videos and pathlib.Path(shot["path"]).parent == pictures,
              (moved.get("path"), shot.get("path")))
        caps = call("capabilities")
        check("S019 capabilities report the new folders and recording.dir",
              caps["recording"]["dir"] == str(videos)
              and caps["artifacts"]["folders"]["dirs"]["screenshots"]["path"] == str(pictures)
              and caps["artifacts"]["usage"]["screenshots"] > 0, caps["artifacts"])
        (session / "link").symlink_to(videos)
        refused = [call("artifacts", {"action": "setDirs", "recordings": value}, ok=False)
                   for value in ("/etc/nautaz", "/", str(session / "profile" / "out"), str(session / "link"), "relative/dir")]
        codes = [error["code"] for error in refused]
        check("S019 system folder, root, profile, symlink and relative paths are refused",
              codes == ["ARTIFACT_DIR_REFUSED"] * 4 + ["INVALID_ARGUMENT"], refused)
        check("S019 a refused setDirs changes nothing",
              call("artifacts", {"action": "dirs"})["dirs"]["recordings"]["path"] == str(videos))
        check("S019 artifacts takes no space, lease or extra folder kinds",
              "unknown field `space`" in call("artifacts", {"action": "dirs", "space": space}, ok=False)["message"]
              and "unknown field `lease`" in call("artifacts", {"action": "dirs", "lease": "x"}, ok=False)["message"]
              and "unknown field `downloads`" in call("artifacts", {"action": "setDirs", "downloads": "/x/y"}, ok=False)["message"])
        defaults = call("artifacts", {"action": "setDefaults", "format": "mp4"})
        by_default = call("record", {"space": space, "action": "start", "fps": 10})["recording"]
        time.sleep(0.3)
        default_stop = app.stop_recording(space)
        check("S019 saved default format: record without format writes MP4 VP9",
              defaults["recordingDefaults"] == {"format": "mp4", "codec": "vp9", "via": "config"}
              and by_default["format"] == "mp4" and default_stop["path"].endswith(".mp4"), (defaults, by_default))
        explicit = call("record", {"space": space, "action": "start", "codec": "vp8"})["recording"]
        app.stop_recording(space)
        check("S019 an explicit codec still picks its own container (vp8 -> webm)", explicit["format"] == "webm", explicit)

        # Retention over a custom folder: only Nautaz names are units.
        (pictures / "holiday.png").write_bytes(b"\x89PNG user file")
        old = time.time() - 7200
        os.utime(shot["path"], (old, old))
        os.utime(pictures / "holiday.png", (old, old))
        prune_env = dict(env)
        pruned = json.loads(subprocess.run([str(binary), "artifacts", "prune", "--max-age-secs", "600"],
                                           capture_output=True, text=True, env=prune_env, check=False).stdout)
        check("S019 artifacts prune scans the saved folders and never touches the user's files",
              pruned["ok"] and any(shot["path"] in d["paths"] for d in pruned["deleted"])
              and not pathlib.Path(shot["path"]).exists() and (pictures / "holiday.png").exists(), pruned)
        reset = call("artifacts", {"action": "reset"})
        call("artifacts", {"action": "setDefaults", "reset": True})
        check("S019 reset returns every kind to the artifacts layout",
              all(reset["dirs"][kind]["via"] == "artifacts" for kind in ("recordings", "screenshots", "pdf", "evidence"))
              and call("record", {"space": space, "action": "start"})["recording"]["format"] == "webm", reset)
        app.stop_recording(space)
        # Save one folder again for the precedence run below.
        call("artifacts", {"action": "setDirs", "recordings": str(videos), "pdf": str(session / "Docs")})
        check("S019 clean shutdown", app.stop() == 0)

        # ---- second process: flag > env > saved, ffmpeg hidden from PATH --------------
        env2 = dict(env)
        env2["PATH"] = "/nonexistent-bin"
        env2["NAUTAZ_SCREENSHOTS_DIR"] = str(session / "EnvShots")
        flag_dir = session / "FlagVideos"
        log2 = open(session / "app2.log", "wb")
        second = App(binary, env2, ["--recordings-dir", str(flag_dir)], log2)
        apps.append(second)
        dirs2 = second.call("artifacts", {"action": "dirs"})["dirs"]
        check("S019 precedence: flag over saved, env over default, saved kept for pdf",
              dirs2["recordings"]["via"] == "flag" and dirs2["recordings"]["path"] == str(flag_dir)
              and dirs2["recordings"]["overriddenBy"] == "flag" and dirs2["recordings"]["saved"] == str(videos)
              and dirs2["screenshots"]["via"] == "env" and dirs2["pdf"]["via"] == "config"
              and dirs2["evidence"]["via"] == "artifacts", dirs2)
        caps2 = second.call("capabilities")["recording"]
        check("S019 without ffmpeg in PATH: capabilities say why and drop h264",
              caps2["ffmpeg"]["available"] is False and "h264" not in caps2["codecs"] and caps2["ffmpeg"]["reason"], caps2["ffmpeg"])
        space2 = second.call("space.create", {"viewport": {"width": 640, "height": 400}})["space"]
        second.call("navigate", {"space": space2, "url": base + "/page"})
        wait_until(lambda: second.call("status", {"space": space2})["phase"] == "loaded")
        unavailable = second.call("record", {"space": space2, "action": "start", "codec": "h264"}, ok=False)
        check("S019 h264 without ffmpeg is RECORDING_CODEC_UNAVAILABLE with details",
              unavailable["code"] == "RECORDING_CODEC_UNAVAILABLE"
              and unavailable["ffmpeg"]["available"] is False and unavailable["codec"] == "h264", unavailable)
        second.call("record", {"space": space2, "action": "start", "fps": 5})
        time.sleep(0.3)
        flagged = second.stop_recording(space2)
        check("S019 the flag folder receives the recording", pathlib.Path(flagged["path"]).parent == flag_dir, flagged)
        check("S019 second clean shutdown", second.stop() == 0)
    finally:
        for app in apps:
            if app.process.poll() is None:
                app.process.terminate()
                try:
                    app.process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    app.process.kill()
        server.shutdown()
        server.server_close()

    print("\nmetrics:", json.dumps(metrics, ensure_ascii=False))
    failed = [name for name, ok in results if not ok]
    print(f"\n{len(results) - len(failed)}/{len(results)} checks passed")
    if failed:
        print("evidence kept at", session)
        sys.exit(1)
    print("PASS spec 019")
    shutil.rmtree(session, ignore_errors=True)
    sys.exit(0)


if __name__ == "__main__":
    main()
