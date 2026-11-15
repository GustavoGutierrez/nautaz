#!/usr/bin/env python3
"""Spec 011 E2E: memory per space and for the whole app, checked against /proc (real CEF).

Starts `nautaz serve --headless` (default, no display) or, with `--window`, the desktop
window with `--socket` on the existing display, and drives it with `nautaz cli`:
  - M1 `capabilities.memory` (linux-proc, PSS, process scope) and the `memory` command.
  - M2 four spaces: one page with a cross-origin iframe (two local ports => OOPIF), a
    same-site pair, and a page that allocates ~200 MB.
  - M3 every renderer of a space exists, is a descendant of the browser process, carries the
    `nautaz-r<rendererId>` marker and its bytes match /proc/<pid>/smaps_rollup PSS.
  - M4 the OOPIF space reports two renderers; the same-site pair reports whether Chromium
    shared a process (`shared-process` + `sharedWith`) or not (`process`), consistently.
  - M5 the app total counts each process once (= sum of its processes, = by-type sum),
    matches an independent /proc walk of the tree and is >= the distinct space processes.
  - M6 the 200 MB allocation shows up in that space only.
  - M7 `status.memory` == `space.list[].memory` == `memory {space}`; bad params rejected.
  - M8 a killed renderer turns the space into `available:false` (`no-process`) with its last
    measurement (never `0`); `navigate` brings a measured renderer back.
  - M9 a closed space leaves the report.
  - With `--window --shot PATH`: captures the window (ImageMagick `import`) for review.

Usage:
  python3 examples/e2e_s3_memory.py $PWD/target/debug/nautaz            # headless serve
  DISPLAY=:0 python3 examples/e2e_s3_memory.py $PWD/target/debug/nautaz --window --shot /tmp/w.png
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

FRAME = "<!doctype html><title>frame</title><p>cross-origin frame</p>"
HEAVY = """<!doctype html><title>heavy</title><script>
window.big = new Uint8Array(200 * 1024 * 1024);
for (let i = 0; i < big.length; i += 4096) big[i] = 1;
document.title = 'heavy-ready';
</script><p>200 MB allocated</p>"""


def page(title, body=""):
    return f"<!doctype html><title>{title}</title><h1>{title}</h1>{body}"


class Results:
    def __init__(self):
        self.items = []

    def check(self, name, condition, detail=""):
        self.items.append((name, bool(condition)))
        suffix = f"  [{str(detail)[:500]}]" if detail and not condition else ""
        print(("PASS " if condition else "FAIL ") + name + suffix, flush=True)


def serve(routes):
    class Handler(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            body = routes.get(self.path.split("?")[0], "not found").encode()
            self.send_response(200 if self.path.split("?")[0] in routes else 404)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def log_message(self, *_):
            pass

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server


def proc_pss(pid):
    try:
        for line in open(f"/proc/{pid}/smaps_rollup"):
            if line.startswith("Pss:"):
                return int(line.split()[1]) * 1024
    except OSError:
        return None
    return None


def proc_comm(pid):
    try:
        return open(f"/proc/{pid}/comm").read().strip()
    except OSError:
        return None


def tree(root):
    children = {}
    for name in os.listdir("/proc"):
        if not name.isdigit():
            continue
        try:
            stat = open(f"/proc/{name}/stat").read()
        except OSError:
            continue
        ppid = int(stat[stat.rfind(")") + 2:].split()[1])
        children.setdefault(ppid, []).append(int(name))
    result, index = [root], 0
    while index < len(result):
        result.extend(children.get(result[index], []))
        index += 1
    return result


def close_enough(a, b, rel=0.15, absolute=8_000_000):
    return a is not None and b is not None and abs(a - b) <= max(absolute, rel * max(a, b))


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    parser.add_argument("--window", action="store_true", help="desktop window instead of serve")
    parser.add_argument("--shot", help="with --window: save a capture of the window here")
    options = parser.parse_args()
    binary = os.path.abspath(options.binary)
    r = Results()
    work = pathlib.Path(tempfile.mkdtemp(prefix="nz-mem-"))
    os.chmod(work, 0o700)
    sock = work / "m.sock"
    env = dict(os.environ, NAUTAZ_ARTIFACTS=str(work / "artifacts"),
               NAUTAZ_CONFIG_DIR=str(work / "config"), NAUTAZ_LOG="info")
    libdir = os.path.dirname(binary)
    if os.path.exists(os.path.join(libdir, "libcef.so")):
        env["LD_LIBRARY_PATH"] = libdir + os.pathsep + env.get("LD_LIBRARY_PATH", "")
    if options.window:
        if not env.get("DISPLAY"):
            print("GAP --window needs DISPLAY")
            return 2
        args = [binary, "--socket", str(sock)]
    else:
        for name in ("DISPLAY", "WAYLAND_DISPLAY"):
            env.pop(name, None)
        args = [binary, "serve", "--headless", "--socket", str(sock)]

    other = serve({"/frame": FRAME})
    frame_url = f"http://127.0.0.1:{other.server_address[1]}/frame"
    main_server = serve({
        "/a": page("oopif", f'<iframe src="{frame_url}" width="400" height="120"></iframe>'),
        "/b": page("same-site-b"),
        "/c": page("same-site-c"),
        "/heavy": HEAVY,
    })
    base = f"http://localhost:{main_server.server_address[1]}"

    process = subprocess.Popen(args, stdin=subprocess.PIPE, stdout=subprocess.DEVNULL,
                               stderr=open(work / "nautaz.err", "wb"), env=env)

    def cli(method, params=None, timeout=60):
        argv = [binary, "cli", method]
        if params is not None:
            argv.append(json.dumps(params))
        argv += ["--socket", str(sock)]
        out = subprocess.run(argv, capture_output=True, text=True, timeout=timeout, env=env)
        try:
            return json.loads(out.stdout)
        except ValueError:
            return {"ok": False, "error": {"code": "CLI", "message": out.stdout + out.stderr}}

    def memory(space=None):
        reply = cli("memory", {"space": space} if space else {})
        return reply.get("result") if reply.get("ok") else None

    def space_memory(report, space):
        for entry in (report or {}).get("spaces", []):
            if entry["space"] == space:
                return entry["memory"]
        return None

    def wait_for(predicate, timeout=12.0):
        deadline = time.time() + timeout
        value = None
        while time.time() < deadline:
            value = predicate()
            if value:
                return value
            time.sleep(0.25)
        return value

    try:
        caps = wait_for(lambda: cli("capabilities").get("result"), 30)
        r.check("M1 daemon answers capabilities", caps, caps)
        if not caps:
            raise SystemExit(f"nautaz did not start; see {work / 'nautaz.err'}")
        browser_pid = process.pid
        cap = caps.get("memory", {})
        r.check("M1 capabilities.memory linux-proc/pss/process",
                cap.get("supported") and cap.get("source") == "linux-proc"
                and cap.get("metric") == "pss" and cap.get("scope") == "process"
                and cap.get("jsHeap") is False, cap)
        r.check("M1 `memory` listed in capabilities.commands", "memory" in caps.get("commands", []))

        spaces = {}
        for name, path in [("oopif", "/a"), ("b", "/b"), ("c", "/c"), ("heavy", "/heavy")]:
            created = cli("space.create", {})
            spaces[name] = created["result"]["space"]
            cli("navigate", {"space": spaces[name], "url": base + path})
        for name, space in spaces.items():
            cli("wait", {"space": space, "condition": {"kind": "load"}, "timeoutMs": 15000})
        wait_for(lambda: cli("status", {"space": spaces["heavy"]}).get("result", {})
                 .get("title") == "heavy-ready", 20)
        # Fresh sample after every page settled (interval 2 s).
        time.sleep(4.5)

        report = wait_for(lambda: (lambda m: m if m and all(
            (space_memory(m, s) or {}).get("available") for s in spaces.values()) else None)(memory()))
        r.check("M2 every space measured", report, report)
        report = report or memory() or {}
        app = report.get("app", {})
        pids_in_tree = set(tree(browser_pid))

        for name, space in spaces.items():
            mem = space_memory(report, space) or {}
            processes = mem.get("processes", [])
            ok_tree = all(p["pid"] in pids_in_tree for p in processes)
            ok_marker = all(proc_comm(p["pid"]) == f"nautaz-r{p['rendererId']}" for p in processes)
            fresh = [(p["bytes"], proc_pss(p["pid"])) for p in processes]
            ok_pss = all(close_enough(a, b) for a, b in fresh)
            r.check(f"M3 {name}: renderers are descendants of the browser process", processes and ok_tree, mem)
            r.check(f"M3 {name}: /proc comm marker matches rendererId", ok_marker,
                    [(p["pid"], proc_comm(p["pid"])) for p in processes])
            r.check(f"M3 {name}: bytes match /proc PSS", ok_pss, fresh)
            r.check(f"M3 {name}: metric pss, bytes = sum of its processes",
                    mem.get("metric") == "pss" and mem.get("bytes") == sum(p["bytes"] for p in processes), mem)
            print(f"INFO {name}: {mem.get('bytes', 0) / 1e6:.1f} MB scope={mem.get('scope')} "
                  f"pids={[p['pid'] for p in processes]} /proc={[round((b or 0) / 1e6, 1) for _, b in fresh]} MB",
                  flush=True)

        oopif = space_memory(report, spaces["oopif"]) or {}
        r.check("M4 OOPIF space uses two renderer processes",
                len({p["pid"] for p in oopif.get("processes", [])}) >= 2, oopif)
        b, c = space_memory(report, spaces["b"]) or {}, space_memory(report, spaces["c"]) or {}
        b_pids = {p["pid"] for p in b.get("processes", [])}
        c_pids = {p["pid"] for p in c.get("processes", [])}
        shared = b_pids & c_pids
        if shared:
            r.check("M4 same-site pair shares a process: both shared-process with sharedWith",
                    b.get("scope") == c.get("scope") == "shared-process"
                    and any(spaces["c"] in p.get("sharedWith", []) for p in b["processes"]), (b, c))
        else:
            r.check("M4 same-site pair in separate processes: scope process, no sharedWith",
                    b.get("scope") == c.get("scope") == "process"
                    and not any(p.get("sharedWith") for p in b.get("processes", []) + c.get("processes", [])),
                    (b, c))
        print(f"INFO same-site pair shared a renderer: {bool(shared)} (each space has its own "
              f"request context, so Chromium cannot share renderers between spaces)", flush=True)

        app_processes = app.get("processes", [])
        app_pids = [p["pid"] for p in app_processes]
        r.check("M5 app total available, pss", app.get("available") and app.get("metric") == "pss", app)
        r.check("M5 app counts every process once", len(app_pids) == len(set(app_pids)), app_pids)
        r.check("M5 app bytes = sum of its processes = sum by type",
                app.get("bytes") == sum(p["bytes"] for p in app_processes) == sum(app.get("byType", {}).values()))
        r.check("M5 app processes are the browser tree (browser pid included)",
                browser_pid in app_pids and set(app_pids) <= pids_in_tree, (browser_pid, app_pids))
        walk = sum(filter(None, (proc_pss(pid) for pid in tree(browser_pid))))
        r.check("M5 app total matches an independent /proc PSS walk", close_enough(app.get("bytes"), walk, 0.10),
                (app.get("bytes"), walk))
        distinct = {}
        for space in spaces.values():
            for p in (space_memory(report, space) or {}).get("processes", []):
                distinct[p["pid"]] = p["bytes"]
        r.check("M5 app total >= distinct space processes (no double count)",
                app.get("bytes", 0) >= sum(distinct.values()), (app.get("bytes"), sum(distinct.values())))
        for kind in ("browser", "renderer", "gpu", "utility"):
            r.check(f"M5 app byType has {kind}", app.get("byType", {}).get(kind, 0) > 0, app.get("byType"))
        print(f"INFO app: {app.get('bytes', 0) / 1e6:.1f} MB in {app.get('processCount')} processes; "
              f"/proc walk {walk / 1e6:.1f} MB; byType "
              + ", ".join(f"{k} {v / 1e6:.1f}" for k, v in app.get("byType", {}).items()), flush=True)

        heavy = space_memory(report, spaces["heavy"]) or {}
        light = [space_memory(report, spaces[n]) or {} for n in ("b", "c")]
        r.check("M6 the 200 MB allocation is attributed to its space",
                heavy.get("bytes", 0) >= 180_000_000
                and all(m.get("bytes", 0) < heavy.get("bytes", 0) - 150_000_000 for m in light),
                (heavy.get("bytes"), [m.get("bytes") for m in light]))

        status = cli("status", {"space": spaces["b"]}).get("result", {})
        listed = next((s for s in cli("space.list").get("result", []) if s["id"] == spaces["b"]), {})
        single = memory(spaces["b"]) or {}
        same = lambda m: {k: v for k, v in (m or {}).items() if k != "ageMs"}
        r.check("M7 status.memory == space.list memory == memory {space}",
                same(status.get("memory")) == same(listed.get("memory")) == same(space_memory(single, spaces["b"])),
                (status.get("memory"), listed.get("memory")))
        r.check("M7 memory {space} returns only that space and the app",
                len(single.get("spaces", [])) == 1 and single.get("app", {}).get("available"))
        r.check("M7 unknown space rejected", not cli("memory", {"space": "nope"}).get("ok"))
        bad = cli("memory", {"space": ""})
        r.check("M7 empty space INVALID_ARGUMENT", bad.get("error", {}).get("code") == "INVALID_ARGUMENT", bad)

        victim = (space_memory(memory(), spaces["c"]) or {}).get("processes", [{}])[0].get("pid")
        if victim:
            os.kill(victim, signal.SIGKILL)
            gone = wait_for(lambda: (lambda m: m if m and not m.get("available") else None)(
                space_memory(memory(), spaces["c"])), 12)
            r.check("M8 killed renderer: available:false no-process, no bytes",
                    gone and gone.get("reason") == "no-process" and "bytes" not in gone, gone)
            r.check("M8 keeps the last measurement and its time",
                    gone and gone.get("lastBytes", 0) > 0 and gone.get("lastMeasuredAt"), gone)
            cli("navigate", {"space": spaces["c"], "url": base + "/c?again"})
            cli("wait", {"space": spaces["c"], "condition": {"kind": "load"}, "timeoutMs": 15000})
            back = wait_for(lambda: (lambda m: m if m and m.get("available") else None)(
                space_memory(memory(), spaces["c"])), 12)
            r.check("M8 navigate brings back a measured renderer",
                    back and back["processes"][0]["pid"] != victim, back)
        else:
            r.check("M8 renderer pid known", False)

        if options.window and options.shot:
            time.sleep(1.0)
            found = subprocess.run(["xwininfo", "-name", "Nautaz Browser"], capture_output=True, text=True).stdout
            wid = next((line.split()[3] for line in found.splitlines() if "Window id:" in line), None)
            if wid and shutil.which("import"):
                subprocess.run(["import", "-window", wid, options.shot], check=False)
                r.check("window capture saved", os.path.exists(options.shot), options.shot)
            else:
                print("GAP window capture: xwininfo/import unavailable", flush=True)

        closed = spaces.pop("heavy")
        cli("space.close", {"space": closed})
        r.check("M9 closed space leaves the memory report",
                wait_for(lambda: space_memory(memory(), closed) is None, 6))
    finally:
        cli("shutdown")
        try:
            process.wait(timeout=20)
        except subprocess.TimeoutExpired:
            process.kill()
        main_server.shutdown()
        other.shutdown()

    failed = [name for name, ok in r.items if not ok]
    print(f"\n{len(r.items) - len(failed)} PASS / {len(failed)} FAIL")
    print(f"logs: {work}")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
