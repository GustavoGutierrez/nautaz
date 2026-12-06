#!/usr/bin/env python3
"""F31 on-demand WebM recording E2E with real CEF (UC10).

Records an animated local fixture while the agent acts on it, stops, and validates the
file with ffprobe/ffmpeg: WebM container, VP8 (and VP9 opt-in), frame count equal to
`encoded`, declared duration matching the real timeline, strictly increasing packet
timestamps and a clean decode. Also covers drop accounting, the maxBytes quota and the
maxDurationMs autostop, RECORDING_ACTIVE/NO_RECORDING/RECORDING_LIMIT, lease gating,
finalization on space close and shutdown, and engine responsiveness while encoding
(status latency and process CPU). Spec 019: the agent cursor and action marks are on by
default (`cursor:false`/`actions:false` disable them); synthesized frames are accounted.
Requires a binary built with
`--features cef-engine,recording` and `ffprobe`/`ffmpeg` in PATH. Runs on the existing
display with --service (no window); never pass --xephyr in automated runs.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  export DISPLAY=${DISPLAY:-:1}
  python3 examples/e2e_s2_recording.py $PWD/target/debug/nautaz
"""
import argparse
import hashlib
import http.server
import json
import os
import pathlib
import queue
import shutil
import statistics
import subprocess
import sys
import threading
import time

PAGE = """<!doctype html><meta charset="utf-8"><title>rec</title>
<style>
body{margin:0;font:18px sans-serif;background:#f4f1ea;height:3000px}
#box{position:absolute;left:0;top:120px;width:160px;height:100px;background:#236f7a;
 animation:slide 2s linear infinite alternate}
@keyframes slide{from{transform:translateX(0)}to{transform:translateX(1000px)}}
#btn{position:absolute;left:20px;top:20px;width:200px;height:50px}
#field{position:absolute;left:260px;top:20px;width:300px;height:40px;font-size:20px}
canvas{position:absolute;left:0;top:260px}
</style>
<button id="btn" onclick="document.title='clicked:'+(++window.n)">click</button>
<input id="field">
<div id="box"></div>
<canvas id="c" width="1280" height="500"></canvas>
<script>
window.n=0;
const c=document.getElementById('c').getContext('2d');
function draw(t){
  for(let i=0;i<40;i++){
    c.fillStyle='hsl('+((t/10+i*9)%360)+',70%,50%)';
    c.fillRect((i*32+t/5)%1280,(i*12)%500,30,30);
  }
  c.fillStyle='rgba(244,241,234,0.08)';c.fillRect(0,0,1280,500);
  requestAnimationFrame(draw);
}
requestAnimationFrame(draw);
</script>"""

STATIC = """<!doctype html><meta charset="utf-8"><title>static</title><p>static page</p>"""


class Fixture(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        body = (PAGE if self.path.startswith("/anim") else STATIC).encode()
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


def cpu_seconds(pid):
    """utime+stime of the browser (main) process, where the encoder worker runs."""
    fields = pathlib.Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
    return (int(fields[11]) + int(fields[12])) / os.sysconf("SC_CLK_TCK")


def ffprobe(path):
    out = subprocess.run(
        ["ffprobe", "-v", "error", "-count_frames", "-show_entries",
         "format=format_name,duration:stream=codec_name,width,height,nb_read_frames",
         "-of", "json", str(path)],
        capture_output=True, text=True, check=False,
    )
    if out.returncode != 0:
        return None
    data = json.loads(out.stdout)
    stream = data["streams"][0]
    return {
        "format": data["format"]["format_name"],
        "duration": float(data["format"].get("duration", 0)),
        "codec": stream["codec_name"],
        "width": stream["width"],
        "height": stream["height"],
        "frames": int(stream.get("nb_read_frames", 0)),
    }


def packet_pts(path):
    out = subprocess.run(
        ["ffprobe", "-v", "error", "-select_streams", "v", "-show_entries",
         "packet=pts_time", "-of", "csv=p=0", str(path)],
        capture_output=True, text=True, check=False,
    )
    return [float(line) for line in out.stdout.split() if line.strip()]


def decode_errors(path):
    # The file is VFR with millisecond blocks. Without `-enc_time_base -1` ffmpeg re-times
    # frames onto a 1/fps output timebase, two frames can round to the same tick, and the
    # null muxer reports a spurious "non monotonically increasing dts".
    out = subprocess.run(
        ["ffmpeg", "-v", "error", "-i", str(path), "-enc_time_base", "-1", "-f", "null", "-"],
        capture_output=True, text=True, check=False,
    )
    return out.returncode, out.stderr.strip()


def sha256(path):
    return hashlib.sha256(pathlib.Path(path).read_bytes()).hexdigest()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    parser.add_argument("--display")
    args = parser.parse_args()
    for tool in ("ffprobe", "ffmpeg"):
        if not shutil.which(tool):
            raise SystemExit(f"{tool} not found in PATH")

    binary = pathlib.Path(args.binary).resolve()
    session = pathlib.Path(f"/tmp/nautaz-e2e-recording-{os.getpid()}")
    session.mkdir(mode=0o700)
    for sub in ("home", "tmp", "artifacts"):
        (session / sub).mkdir()
    recordings = session / "artifacts" / "recordings"
    print(f"session: {session}")

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Fixture)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    base = f"http://127.0.0.1:{server.server_port}"
    app = None
    results = []
    metrics = {}

    def check(name, condition, detail=""):
        results.append((name, bool(condition)))
        print(("PASS " if condition else "FAIL ") + name + (f"  [{detail}]" if detail and not condition else ""))

    try:
        display = args.display or os.environ.get("DISPLAY")
        env = os.environ.copy()
        if display:
            env["DISPLAY"] = display
        else:
            # Spec 004 F43: without a display the binary runs native headless.
            env.pop("WAYLAND_DISPLAY", None)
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
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=log,
            text=True, bufsize=1, env=env,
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

        def timed_status(space):
            begin = time.monotonic()
            result = call("status", {"space": space})
            return result, (time.monotonic() - begin) * 1000

        def load(space, path="/anim"):
            call("navigate", {"space": space, "url": base + path})
            assert wait_until(lambda: call("status", {"space": space})["phase"] == "loaded"), "load timeout"
            time.sleep(0.5)

        def record(space, action, **extra):
            return call("record", {"space": space, "action": action, **extra})

        def record_error(space, action, **extra):
            return call("record", {"space": space, "action": action, **extra}, ok=False)

        def autostopped(space):
            return wait_until(
                lambda: (lambda r: r if r and r["state"] == "stopped" else None)(
                    call("status", {"space": space})["recording"]),
                15,
            )

        def valid_file(rec, codec):
            probe = ffprobe(rec["path"]) if rec.get("path") else None
            rc, errors = decode_errors(rec["path"]) if probe else (1, "no file")
            return probe, rc, errors

        caps = call("capabilities")
        rcaps = caps.get("recording", {})
        check(
            "capabilities advertise record with VP8 default, VP9 opt-in and limits",
            "record" in caps["commands"] and rcaps.get("available") is True
            # Spec 019: h264 is listed too when the system ffmpeg has an H.264 encoder.
            and rcaps.get("codecs", [])[:2] == ["vp8", "vp9"] and rcaps.get("defaultCodec") == "vp8"
            and rcaps["fps"] == {"min": 1, "max": 30, "default": 10}
            and rcaps.get("container") == "webm" and rcaps.get("dir") == str(recordings),
            rcaps,
        )

        space = call("space.create", {"viewport": {"width": 1280, "height": 800}})["space"]
        load(space)

        errors = [
            record_error(space, "start", fps=0)["code"],
            record_error(space, "start", fps=31)["code"],
            record_error(space, "start", codec="av1")["code"],
            record_error(space, "start", maxBytes=1000)["code"],
            record_error(space, "stop", fps=10)["code"],
        ]
        check("invalid fps/codec/maxBytes/stop options are INVALID_ARGUMENT",
              errors == ["INVALID_ARGUMENT"] * 5, errors)
        check("stop without a recording is NO_RECORDING",
              record_error(space, "stop")["code"] == "NO_RECORDING")
        check("status has recording:null before any recording",
              call("status", {"space": space})["recording"] is None)

        # Baseline: same animation and actions, no recording.
        pid = app.pid
        def drive(seconds):
            latencies = []
            end = time.monotonic() + seconds
            step = 0
            while time.monotonic() < end:
                step += 1
                if step % 5 == 0:
                    call("click", {"space": space, "x": 120, "y": 45})
                elif step % 5 == 1:
                    call("mouseMove", {"space": space, "x": 200 + (step * 37) % 900, "y": 300})
                elif step % 5 == 2:
                    call("click", {"space": space, "x": 400, "y": 40})
                    call("type", {"space": space, "text": "nautaz "})
                _, latency = timed_status(space)
                latencies.append(latency)
                time.sleep(0.08)
            return latencies

        gen0 = call("status", {"space": space})["frameGeneration"]
        cpu0, wall0 = cpu_seconds(pid), time.monotonic()
        base_lat = drive(3.0)
        base_wall = time.monotonic() - wall0
        base_cores = (cpu_seconds(pid) - cpu0) / base_wall
        paint_rate = (call("status", {"space": space})["frameGeneration"] - gen0) / base_wall

        # Main recording: VP8, 30 fps, cursor on, ~4 s with actions.
        started = record(space, "start", fps=30, cursor=True)["recording"]
        check(
            "start returns a live VP8 recording fixed to the viewport",
            started["state"] == "recording" and started["codec"] == "vp8" and started["fps"] == 30
            and started["width"] == 1280 and started["height"] == 800 and started["cursor"] is True,
            started,
        )
        check("second start on the same space is RECORDING_ACTIVE",
              record_error(space, "start")["code"] == "RECORDING_ACTIVE")
        cpu1, wall1 = cpu_seconds(pid), time.monotonic()
        rec_lat = drive(4.0)
        rec_cores = (cpu_seconds(pid) - cpu1) / (time.monotonic() - wall1)
        live = call("status", {"space": space})["recording"]
        check(
            "status.recording is live while encoding",
            live["state"] == "recording" and live["captured"] > 30 and live["encoded"] > 0,
            live,
        )
        live_record = record(space, "status")["recording"]
        check("record status mirrors status.recording", live_record["id"] == live["id"], live_record)
        title = call("status", {"space": space})["title"]
        check("actions reached the page during recording", title.startswith("clicked:"), title)

        # Spec 019: no tail here, the checks below measure the real ~4 s timeline.
        stopped = record(space, "stop", tailMs=0)["recording"]
        path = pathlib.Path(stopped.get("path") or "/nonexistent")
        # Spec 019: frames repeated for the overlay animation are encoded too.
        accounted = stopped["encoded"] + stopped["droppedQueue"] + stopped["droppedLimit"] - stopped["synthesized"]
        check(
            "stop returns path, counters, duration, bytes and sha256",
            stopped["state"] == "stopped" and stopped["stopReason"] == "requested"
            and path.suffix == ".webm" and path.parent == recordings and path.exists()
            and stopped["bytes"] == path.stat().st_size and stopped["sha256"] == sha256(path),
            stopped,
        )
        check(
            "dropped frames are reported and every captured frame is accounted for",
            all(key in stopped for key in ("droppedQueue", "droppedLimit", "skippedByFps"))
            and stopped["captured"] == accounted and stopped["skippedByFps"] >= 0,
            stopped,
        )
        check("recording file is private (0600)", (path.stat().st_mode & 0o777) == 0o600,
              oct(path.stat().st_mode))
        probe, rc, errs = valid_file(stopped, "vp8")
        check(
            "ffprobe: WebM VP8 1280x800 with nb_read_frames == encoded",
            probe and "webm" in probe["format"] and probe["codec"] == "vp8"
            and probe["width"] == 1280 and probe["height"] == 800
            and probe["frames"] == stopped["encoded"],
            (probe, stopped["encoded"]),
        )
        check(
            "declared duration matches the real timeline (~4 s)",
            probe and 3.5 <= probe["duration"] <= 6.0
            and abs(probe["duration"] * 1000 - stopped["durationMs"]) <= 50,
            (probe, stopped["durationMs"]),
        )
        pts = packet_pts(path)
        gaps = [b - a for a, b in zip(pts, pts[1:])]
        check(
            "packet timestamps start at 0 and strictly increase",
            pts and pts[0] == 0 and all(g > 0 for g in gaps) and max(gaps) < 0.5,
            (pts[:5], max(gaps) if gaps else None),
        )
        check("full decode without errors", rc == 0 and errs == "", errs[:300])
        sidecar = json.loads(path.with_suffix(".json").read_text())
        check("sidecar json records config, counters and stop reason",
              sidecar["stopReason"] == "requested" and sidecar["counts"]["encoded"] == stopped["encoded"]
              and sidecar["config"]["codec"] == "vp8", sidecar)
        effective_fps = stopped["encoded"] / max(stopped["durationMs"] / 1000, 0.001)
        metrics.update(
            encoded=stopped["encoded"], captured=stopped["captured"],
            dropped_queue=stopped["droppedQueue"], skipped_by_fps=stopped["skippedByFps"],
            effective_fps=round(effective_fps, 1), bytes=stopped["bytes"],
            encode_avg_ms=stopped["encodeAvgUs"] / 1000, encode_max_ms=stopped["encodeMaxUs"] / 1000,
            cef_paints_per_s=round(paint_rate, 1),
            cpu_cores_baseline=round(base_cores, 2), cpu_cores_recording=round(rec_cores, 2),
            status_p50_baseline_ms=round(statistics.median(base_lat), 1),
            status_p50_recording_ms=round(statistics.median(rec_lat), 1),
            status_max_recording_ms=round(max(rec_lat), 1),
        )
        check(
            "encoder keeps up at 30 fps (avg encode under the 33 ms budget)",
            stopped["encodeAvgUs"] < 33_000 and effective_fps >= 10, metrics,
        )
        check(
            "engine stays responsive while recording (status p50 < 50 ms, max < 500 ms)",
            statistics.median(rec_lat) < 50 and max(rec_lat) < 500, metrics,
        )
        check("stop again returns the same stopped result",
              record(space, "stop")["recording"]["id"] == stopped["id"])

        # Quota: smallest allowed maxBytes autostops with a valid, bounded file.
        record(space, "start", fps=30, maxBytes=262144)
        quota = autostopped(space)
        qprobe, qrc, qerrs = valid_file(quota, "vp8") if quota else (None, 1, "no result")
        check(
            "maxBytes quota autostops (maxBytes) with a valid file under the limit",
            quota and quota["stopReason"] == "maxBytes" and quota["bytes"] <= 262144
            and qprobe and qprobe["frames"] == quota["encoded"] and qrc == 0,
            (quota, qprobe, qerrs[:200]),
        )

        # Duration: autostop at maxDurationMs.
        record(space, "start", fps=10, maxDurationMs=1000)
        timed = autostopped(space)
        tprobe, trc, _ = valid_file(timed, "vp8") if timed else (None, 1, "")
        check(
            "maxDurationMs autostops (maxDuration) near 1 s",
            timed and timed["stopReason"] == "maxDuration" and tprobe
            and 0.8 <= tprobe["duration"] <= 1.3 and trc == 0,
            (timed, tprobe),
        )

        # VP9 opt-in.
        record(space, "start", fps=15, codec="vp9")
        time.sleep(1.5)
        vp9 = record(space, "stop")["recording"]
        vprobe, vrc, _ = valid_file(vp9, "vp9")
        check("VP9 opt-in produces a valid WebM VP9",
              vprobe and vprobe["codec"] == "vp9" and vprobe["frames"] == vp9["encoded"] and vrc == 0,
              (vp9, vprobe))

        # Static page: VFR, the start frame still yields a playable file.
        load(space, "/static")
        record(space, "start", fps=30)
        time.sleep(1.0)
        still = record(space, "stop")["recording"]
        sprobe, src, _ = valid_file(still, "vp8")
        check("static page records few frames (VFR) and stays playable",
              still["encoded"] >= 1 and still["encoded"] < 15 and sprobe and src == 0,
              (still, sprobe))
        load(space)

        # Lease gating.
        token = call("space.claim", {"space": space, "owner": "rec-test"})["lease"]
        gated = record_error(space, "start")["code"]
        record(space, "start", lease=token)
        record(space, "stop", lease=token)
        call("space.release", {"space": space, "lease": token})
        check("record is lease-gated", gated == "LEASE_REQUIRED", gated)

        # Concurrency limit, close and shutdown finalization.
        second = call("space.create", {"viewport": {"width": 1280, "height": 800}})["space"]
        third = call("space.create", {"viewport": {"width": 1280, "height": 800}})["space"]
        load(second)
        load(third)
        record(space, "start", fps=10)
        record(second, "start", fps=10)
        limit = record_error(third, "start")["code"]
        check("third simultaneous recording is RECORDING_LIMIT", limit == "RECORDING_LIMIT", limit)
        closing_id = call("status", {"space": second})["recording"]["id"]
        time.sleep(0.5)
        call("space.close", {"space": second})
        closed_sidecar = recordings / f"{closing_id}.json"
        # Closing waits at most 2 s for the worker; on a loaded machine it ends just after.
        wait_until(closed_sidecar.exists, 15)
        check("closing a recording space finalizes it (spaceClosed)",
              closed_sidecar.exists()
              and json.loads(closed_sidecar.read_text())["stopReason"] == "spaceClosed"
              and ffprobe(recordings / f"{closing_id}.webm"), closed_sidecar)
        shutdown_id = call("status", {"space": space})["recording"]["id"]
        time.sleep(0.5)

        call("shutdown")
        app.wait(timeout=20)
        check("clean shutdown", app.returncode == 0, app.returncode)
        app = None
        shut_sidecar = recordings / f"{shutdown_id}.json"
        check("shutdown finalizes the active recording (shutdown)",
              shut_sidecar.exists() and json.loads(shut_sidecar.read_text())["stopReason"] == "shutdown"
              and ffprobe(recordings / f"{shutdown_id}.webm"), shut_sidecar)
        check("no partial files remain", not list(recordings.glob("*.part")),
              list(recordings.glob("*.part")))
    finally:
        terminate(app, "nautaz")
        server.shutdown()
        server.server_close()
        for pid_file in session.glob("*.pid"):
            pid_file.unlink()

    print("\nmetrics:", json.dumps(metrics))
    failed = [name for name, ok in results if not ok]
    print(f"\n{len(results) - len(failed)}/{len(results)} checks passed")
    if failed:
        print("evidence kept at", session)
        sys.exit(1)
    print("PASS F31 recording")
    shutil.rmtree(session, ignore_errors=True)
    sys.exit(0)


if __name__ == "__main__":
    main()
