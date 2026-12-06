#!/usr/bin/env python3
"""F35 controlled downloads and uploads E2E with real CEF.

Covers Content-Disposition downloads under deny (default) and allow, sanitized and
contained paths, sha256, name collisions, per-file and per-space quotas, uploads via
<input type=file> read back by FileReader, multiple files, traversal/absolute/symlink
rejections (PATH_NOT_ALLOWED), a chooser with nothing armed and lease gating. The OS
save/open dialogs must never appear. Runs on the existing display with --service (no
window); never pass --xephyr in automated runs.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  export DISPLAY=${DISPLAY:-:1}
  python3 examples/e2e_s2_files.py $PWD/target/debug/nautaz
"""
import argparse
import hashlib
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

BUTTONS = ["small", "big", "unknown", "single", "multi"]

SMALL = b"Nautaz F35 small download\n" * 8
BIG = bytes(range(256)) * 40  # 10240 bytes
UNKNOWN = b"u" * 6000  # sent without Content-Length

PAGE = """<!doctype html><meta charset="utf-8"><title>files</title>
<style>
body{margin:0;font:16px sans-serif}
.b{position:absolute;left:20px;width:200px;height:40px;display:block;background:#ddd}
</style>
<a class="b" id="small" style="top:20px" href="/download/small?token=s3cret">small</a>
<a class="b" id="big" style="top:70px" href="/download/big">big</a>
<a class="b" id="unknown" style="top:120px" href="/download/unknown">unknown size</a>
<input class="b" id="single" style="top:170px" type="file">
<input class="b" id="multi" style="top:220px" type="file" multiple>
<pre id="out"></pre>
<script>
function read(input) {
  const files = Array.from(input.files);
  Promise.all(files.map(f => new Promise(ok => {
    const r = new FileReader();
    r.onload = () => ok(f.name + '=' + r.result);
    r.readAsText(f);
  }))).then(parts => {
    document.getElementById('out').textContent = parts.join('|');
    document.title = input.id + ':' + parts.join('|');
  });
}
document.getElementById('single').onchange = (e) => read(e.target);
document.getElementById('multi').onchange = (e) => read(e.target);
document.getElementById('single').oncancel = () => { document.title = 'single:cancel'; };
</script>"""


class Fixture(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        path = urllib.parse.urlparse(self.path).path
        if path == "/files":
            body = PAGE.encode()
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return
        downloads = {
            # Chromium already maps "/" to "_"; Nautaz sanitizes again before choosing the path.
            "/download/small": (SMALL, "../../etc/evil name.txt", True),
            "/download/big": (BIG, "big.bin", True),
            "/download/unknown": (UNKNOWN, "unknown.bin", False),
        }
        if path not in downloads:
            self.send_response(404)
            self.end_headers()
            return
        body, name, length = downloads[path]
        self.send_response(200)
        self.send_header("Content-Type", "application/octet-stream")
        self.send_header("Content-Disposition", f'attachment; filename="{name}"')
        if length:
            self.send_header("Content-Length", str(len(body)))
        else:
            self.send_header("Connection", "close")
        self.end_headers()
        self.wfile.write(body)
        if not length:
            self.close_connection = True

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


def safe_name(name):
    """One path component: no separators, no leading dot, no control characters."""
    return (
        bool(name) and "/" not in name and "\\" not in name and not name.startswith(".")
        and all(ord(c) >= 32 and ord(c) != 127 for c in name)
    )


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    parser.add_argument("--display")
    args = parser.parse_args()

    binary = pathlib.Path(args.binary).resolve()
    session = pathlib.Path(f"/tmp/nautaz-e2e-files-{os.getpid()}")
    session.mkdir(mode=0o700)
    for sub in ("home", "tmp", "artifacts", "downloads", "uploads"):
        (session / sub).mkdir()
    print(f"session: {session}")

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Fixture)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    base = f"http://127.0.0.1:{server.server_port}"
    app = None
    results = []

    def check(name, condition, detail=""):
        results.append((name, bool(condition)))
        print(("PASS " if condition else "FAIL ") + name + (f"  [{detail}]" if detail and not condition else ""))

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
        env["NAUTAZ_DOWNLOADS"] = str(session / "downloads")
        env["NAUTAZ_UPLOADS"] = str(session / "uploads")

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

        def status(space):
            return call("status", {"space": space})

        def loaded(space, suffix="/files"):
            def done():
                s = status(space)
                assert s["phase"] != "failed", s
                return s["phase"] == "loaded" and s["url"].split("?")[0].endswith(suffix)
            assert wait_until(done), f"load timeout {suffix}"
            time.sleep(0.2)

        def load(space):
            call("navigate", {"space": space, "url": base + "/files"})
            loaded(space)

        def press(space, name):
            index = BUTTONS.index(name)
            return call("click", {"space": space, "x": 120, "y": 40 + index * 50})

        def title_is(space, title):
            return wait_until(lambda: status(space)["title"] == title, 10)

        def downloads(space, count):
            return wait_until(
                lambda: (lambda s: s["downloads"] if len(s["downloads"]) >= count
                         and s["downloads"][count - 1]["state"] != "inProgress" else None)(status(space)),
                15,
            )

        def choosers(space, count):
            return wait_until(
                lambda: (lambda s: s["fileChooserEvents"] if len(s["fileChooserEvents"]) >= count else None)(status(space)),
                10,
            )

        caps = call("capabilities")
        check(
            "capabilities advertise upload and F35 defaults without native dialogs",
            "upload" in caps["commands"]
            and caps["downloads"]["default"] == "deny"
            and caps["downloads"]["nativeDialog"] is False
            and caps["downloads"]["hash"] == "sha256"
            and caps["uploads"]["nativeDialog"] is False
            and caps["downloads"]["dir"] == str(session / "downloads")
            and caps["uploads"]["dir"] == str(session / "uploads"),
            caps,
        )

        space = call("space.create", {"viewport": {"width": 800, "height": 600}})["space"]
        space_dir = session / "downloads" / space
        load(space)
        initial = status(space)
        check(
            "default policy denies downloads with default quotas and nothing armed",
            initial["policies"]["downloads"] == "deny"
            and initial["policies"]["downloadMaxBytes"] == caps["downloads"]["defaultMaxBytes"]
            and initial["policies"]["downloadQuotaBytes"] == caps["downloads"]["defaultQuotaBytes"]
            and initial["downloads"] == [] and initial["uploadArmed"] == []
            and initial["fileChooserEvents"] == [] and initial["downloadBytesUsed"] == 0,
            initial,
        )

        # deny (default)
        press(space, "small")
        denied = downloads(space, 1)
        record = denied and denied[0]
        check(
            "download under deny is cancelled with POLICY_DENY and writes nothing",
            record and record["state"] == "cancelled" and record["reason"] == "POLICY_DENY"
            and record["path"] is None and "s3cret" not in record["url"]
            and (not space_dir.exists() or not any(space_dir.iterdir())),
            denied,
        )
        check("page stays usable after a denied download", status(space)["url"].endswith("/files"), status(space)["url"])

        # allow
        call("policy", {"space": space, "downloads": "allow"})
        press(space, "small")
        done = downloads(space, 2)
        record = done and done[1]
        first_allowed = record
        saved = pathlib.Path(record["path"]) if record and record["path"] else None
        check(
            "allowed download completes with a sanitized filename",
            record and record["state"] == "complete"
            and safe_name(record["filename"]) and record["filename"].endswith("evil name.txt")
            and record["receivedBytes"] == len(SMALL) and record["reason"] is None
            and "s3cret" not in record["url"] and "redacted" in record["url"],
            done,
        )
        check(
            "saved path is contained in the space download directory",
            saved is not None and saved.resolve().parent == space_dir.resolve()
            and saved.name == record["filename"],
            record,
        )
        check(
            "sha256 matches the served bytes and the file on disk",
            saved is not None and saved.read_bytes() == SMALL
            and record["sha256"] == hashlib.sha256(SMALL).hexdigest(),
            record,
        )
        press(space, "small")
        again = downloads(space, 3)
        record2 = again and again[2]
        check(
            "second download with the same name does not overwrite",
            record2 and record2["state"] == "complete"
            and pathlib.Path(record2["path"]).name == record["filename"].replace(".txt", " (1).txt")
            and saved.read_bytes() == SMALL,
            again,
        )
        check(
            "downloadBytesUsed accounts completed files",
            status(space)["downloadBytesUsed"] == 2 * len(SMALL),
            status(space)["downloadBytesUsed"],
        )

        # per-file limit (known size)
        call("policy", {"space": space, "downloadMaxBytes": 4096})
        press(space, "big")
        big = downloads(space, 4)
        record = big and big[3]
        leftovers = [p.name for p in space_dir.iterdir() if p.name.startswith("big") or p.suffix == ".crdownload"]
        check(
            "download over downloadMaxBytes is cancelled with FILE_TOO_LARGE and removed",
            record and record["state"] == "cancelled" and record["reason"] == "FILE_TOO_LARGE"
            and record["sha256"] is None and leftovers == [],
            (big, leftovers),
        )

        # per-file limit with unknown size (checked as bytes arrive)
        press(space, "unknown")
        unknown = downloads(space, 5)
        record = unknown and unknown[4]
        leftovers = [p.name for p in space_dir.iterdir() if p.name.startswith("unknown") or p.suffix == ".crdownload"]
        check(
            "download without Content-Length is stopped once it exceeds the limit",
            record and record["state"] == "cancelled" and record["reason"] == "FILE_TOO_LARGE"
            and leftovers == [],
            (unknown, leftovers),
        )

        # per-space quota
        used = status(space)["downloadBytesUsed"]
        call("policy", {"space": space, "downloadMaxBytes": 1_000_000, "downloadQuotaBytes": used + 100})
        press(space, "big")
        quota = downloads(space, 6)
        record = quota and quota[5]
        check(
            "download beyond the space quota is cancelled with QUOTA_EXCEEDED",
            record and record["state"] == "cancelled" and record["reason"] == "QUOTA_EXCEEDED"
            and status(space)["downloadBytesUsed"] == used,
            quota,
        )
        record = first_allowed
        files_on_disk = sorted(p.name for p in space_dir.iterdir())
        check(
            "only the two allowed files exist in the download directory",
            files_on_disk == sorted([record["filename"], pathlib.Path(record2["path"]).name]),
            files_on_disk,
        )

        # uploads
        uploads = session / "uploads"
        (uploads / "hello.txt").write_text("hola nautaz")
        (uploads / "sub").mkdir()
        (uploads / "sub" / "two.txt").write_text("dos")
        (session / "secret.txt").write_text("top secret")
        (uploads / "link.txt").symlink_to(session / "secret.txt")

        armed = call("upload", {"space": space, "files": ["hello.txt"]})
        check(
            "upload arms canonical paths under the uploads directory",
            armed["count"] == 1 and armed["armed"] == [str((uploads / "hello.txt").resolve())]
            and status(space)["uploadArmed"] == armed["armed"],
            armed,
        )
        press(space, "single")
        title = title_is(space, "single:hello.txt=hola nautaz")
        events = choosers(space, 1)
        check(
            "file input receives the armed file and the page reads its content",
            title and events and events[0]["result"] == "provided" and events[0]["mode"] == "open"
            and events[0]["files"] == armed["armed"],
            (status(space)["title"], events),
        )
        check("armed files are consumed by the chooser", status(space)["uploadArmed"] == [], status(space)["uploadArmed"])

        call("upload", {"space": space, "files": ["hello.txt", "sub/two.txt"]})
        press(space, "multi")
        title = title_is(space, "multi:hello.txt=hola nautaz|two.txt=dos")
        events = choosers(space, 2)
        check(
            "multiple file input receives every armed file",
            title and events and events[1]["result"] == "provided" and events[1]["mode"] == "openMultiple"
            and len(events[1]["files"]) == 2,
            (status(space)["title"], events),
        )

        rejections = {
            "../secret.txt": call("upload", {"space": space, "files": ["../secret.txt"]}, ok=False),
            "sub/../../secret.txt": call("upload", {"space": space, "files": ["sub/../../secret.txt"]}, ok=False),
            "absolute": call("upload", {"space": space, "files": [str(session / "secret.txt")]}, ok=False),
            "/etc/passwd": call("upload", {"space": space, "files": ["/etc/passwd"]}, ok=False),
            "symlink": call("upload", {"space": space, "files": ["link.txt"]}, ok=False),
            "backslash": call("upload", {"space": space, "files": ["..\\secret.txt"]}, ok=False),
        }
        check(
            "traversal, absolute, symlink and backslash paths are rejected with PATH_NOT_ALLOWED",
            all(error["code"] == "PATH_NOT_ALLOWED" for error in rejections.values())
            and status(space)["uploadArmed"] == [],
            rejections,
        )
        missing = call("upload", {"space": space, "files": ["missing.txt"]}, ok=False)
        too_many = call("upload", {"space": space, "files": ["hello.txt"] * 9}, ok=False)
        check(
            "missing file and too many files are rejected",
            missing["code"] == "UPLOAD_NOT_FOUND" and too_many["code"] == "INVALID_ARGUMENT",
            (missing, too_many),
        )

        # configurable upload size limits (artifacts setUploadLimits), applied at once
        mib = 1024 * 1024
        with open(uploads / "big.bin", "wb") as handle:
            handle.truncate(3 * mib)
        with open(uploads / "mid.bin", "wb") as handle:
            handle.truncate(3 * mib // 2)
        defaults = call("artifacts", {"action": "uploadLimits"})["uploadLimits"]
        check(
            "upload limits default to 4 GiB per file and 8 GiB per upload",
            defaults["maxFileBytes"] == 4 * 1024 * mib and defaults["maxTotalBytes"] == 8 * 1024 * mib
            and defaults["via"] == {"maxFileBytes": "default", "maxTotalBytes": "default"}
            and caps["uploads"]["maxFileBytes"] == defaults["maxFileBytes"]
            and caps["uploads"]["configure"] == "artifacts setUploadLimits",
            (defaults, caps["uploads"]),
        )
        accepted = call("upload", {"space": space, "files": ["big.bin"]})
        call("upload", {"space": space, "files": []})
        small = call("artifacts", {"action": "setUploadLimits", "maxFileBytes": 2 * mib, "maxTotalBytes": 2 * mib})
        too_big = call("upload", {"space": space, "files": ["big.bin"]}, ok=False)
        too_many_bytes = call("upload", {"space": space, "files": ["mid.bin", "mid.bin"]}, ok=False)
        caps_small = call("capabilities")["uploads"]
        check(
            "a lower limit applies to the next upload with UPLOAD_TOO_LARGE naming it",
            accepted["count"] == 1
            and small["uploadLimits"]["via"]["maxFileBytes"] == "config"
            and too_big["code"] == "UPLOAD_TOO_LARGE"
            and too_big["limit"] == "maxFileBytes"
            and too_big["maxFileBytes"] == 2 * mib
            and "setUploadLimits" in too_big["message"]
            and too_many_bytes["code"] == "UPLOAD_TOO_LARGE"
            and too_many_bytes["limit"] == "maxTotalBytes"
            and caps_small["maxFileBytes"] == 2 * mib
            and status(space)["uploadArmed"] == [],
            (small.get("uploadLimits"), too_big, too_many_bytes, caps_small),
        )
        invalid = call("artifacts", {"action": "setUploadLimits", "maxFileBytes": 10}, ok=False)
        below = call("artifacts", {"action": "setUploadLimits", "maxTotalBytes": mib}, ok=False)
        reset = call("artifacts", {"action": "setUploadLimits", "reset": True})
        again = call("upload", {"space": space, "files": ["big.bin"]})
        call("upload", {"space": space, "files": []})
        saved = (session / "home" / ".config" / "nautaz" / "artifacts.json").read_text()
        check(
            "out-of-range limits are refused, reset restores the defaults and accepts again",
            invalid["code"] == "INVALID_ARGUMENT" and below["code"] == "INVALID_ARGUMENT"
            and reset["uploadLimits"]["saved"] is None
            and reset["uploadLimits"]["maxFileBytes"] == 4 * 1024 * mib
            and again["count"] == 1 and "uploads" not in saved,
            (invalid, below, reset.get("uploadLimits"), again, saved),
        )

        # chooser with nothing armed: cancelled, recorded, never hangs
        before = status(space)["title"]
        started = time.monotonic()
        press(space, "single")
        events = choosers(space, 3)
        elapsed = time.monotonic() - started
        check(
            "chooser with nothing armed is cancelled with NOT_ARMED without hanging",
            events and events[2]["result"] == "cancelled" and events[2]["reason"] == "NOT_ARMED"
            and events[2]["files"] == [] and elapsed < 5,
            (events, elapsed),
        )
        after = status(space)
        check(
            "page stays responsive and keeps the previous file after a cancelled chooser",
            after["phase"] == "loaded" and after["title"] in (before, "single:cancel"),
            after["title"],
        )

        # multiple armed for a single input is refused (armed list kept)
        call("upload", {"space": space, "files": ["hello.txt", "sub/two.txt"]})
        press(space, "single")
        events = choosers(space, 4)
        check(
            "single file input with two armed files is cancelled with MULTIPLE_NOT_ALLOWED",
            events and events[3]["result"] == "cancelled" and events[3]["reason"] == "MULTIPLE_NOT_ALLOWED"
            and len(status(space)["uploadArmed"]) == 2,
            events,
        )
        cleared = call("upload", {"space": space, "files": []})
        check("empty upload disarms", cleared["count"] == 0 and status(space)["uploadArmed"] == [], cleared)

        # lease gating
        token = call("space.claim", {"space": space, "owner": "files-test"})["lease"]
        gated_upload = call("upload", {"space": space, "files": ["hello.txt"]}, ok=False)
        gated_policy = call("policy", {"space": space, "downloads": "deny"}, ok=False)
        allowed = call("upload", {"space": space, "files": ["hello.txt"], "lease": token})
        call("upload", {"space": space, "files": [], "lease": token})
        call("space.release", {"space": space, "lease": token})
        check(
            "upload and download policy are lease-gated",
            gated_upload["code"] == "LEASE_REQUIRED" and gated_policy["code"] == "LEASE_REQUIRED"
            and allowed["count"] == 1,
            (gated_upload, gated_policy, allowed),
        )

        call("shutdown")
        app.wait(timeout=20)
        check("clean shutdown", app.returncode == 0, app.returncode)
        app = None
    finally:
        terminate(app, "nautaz")
        server.shutdown()
        server.server_close()
        for pid_file in session.glob("*.pid"):
            pid_file.unlink()

    failed = [name for name, ok in results if not ok]
    print(f"\n{len(results) - len(failed)}/{len(results)} checks passed")
    if failed:
        print("evidence kept at", session)
        sys.exit(1)
    print("PASS F35 downloads/uploads")
    shutil.rmtree(session, ignore_errors=True)
    sys.exit(0)


if __name__ == "__main__":
    main()
