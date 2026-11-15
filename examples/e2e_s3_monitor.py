#!/usr/bin/env python3
"""Spec 013 E2E: choose the monitor the desktop window opens on (real CEF, real window, X11).

For every monitor RandR reports, opens the real window with `--monitor <name>` and checks:
  - M1 `capabilities.window.monitors` matches RandR (python-xlib, independent of Nautaz) and
    `window.monitor` says placed=<name>, source=flag.
  - M2 the client area and the frame (`_NET_FRAME_EXTENTS`) lie inside that monitor, the
    window is not maximized.
  - M3 the focused window (`_NET_ACTIVE_WINDOW`) is the same before and after the window
    maps: opening on a configured monitor does not steal the focus.
  - M4 `nautaz cli shutdown --socket` closes it.
Then: `NAUTAZ_MONITOR` (source env), the saved preference in `desktop.json`
(`NAUTAZ_CONFIG_DIR`, source saved), the flag beating env and saved, `primary`, an unplugged
name (falls back to the window manager, warning on stderr, placed=null), invalid values
(exit 2 before CEF starts) and the `ui.settings` hook (`monitor` + `moveNow`: saved to the
file and the window moves to the other monitor).

`--with-default` also opens one window without any configuration (pre-013 behavior: the
window manager places it on the cursor monitor and may focus it; off by default because it
interrupts whoever uses the machine).

Needs a binary built with `--features desktop` (CI/release: `desktop,recording`), an X11
display with RandR 1.5 and python-xlib. Never pass --xephyr.

Usage:
  export DISPLAY=${DISPLAY:-:0}
  python3 examples/e2e_s3_monitor.py $PWD/target/debug/nautaz
"""
import argparse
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

try:
    from Xlib import X, display as xdisplay
    from Xlib.ext import randr
except ImportError:  # pragma: no cover
    print("SKIP: python-xlib is required (pip install python-xlib)")
    sys.exit(2)


class Results:
    def __init__(self):
        self.items = []

    def check(self, name, condition, detail=""):
        self.items.append((name, bool(condition)))
        suffix = f"  [{str(detail)[:400]}]" if detail and not condition else ""
        print(("PASS " if condition else "FAIL ") + name + suffix, flush=True)


class X11:
    def __init__(self):
        self.d = xdisplay.Display()
        self.root = self.d.screen().root
        self.atom = lambda n: self.d.intern_atom(n)

    def monitors(self):
        reply = randr.get_monitors(self.root, is_active=True)
        out = []
        for m in reply.monitors:
            out.append({
                "name": self.d.get_atom_name(m.name),
                "x": m.x, "y": m.y, "width": m.width_in_pixels, "height": m.height_in_pixels,
                "primary": bool(m.primary),
            })
        return out

    def prop(self, win, name, kind=X.AnyPropertyType):
        try:
            p = win.get_full_property(self.atom(name), kind)
        except Exception:
            return None
        return None if p is None else list(p.value)

    def active(self):
        value = self.prop(self.root, "_NET_ACTIVE_WINDOW")
        return value[0] if value else None

    def find(self, pid, timeout=30):
        deadline = time.time() + timeout
        while time.time() < deadline:
            for wid in self.prop(self.root, "_NET_CLIENT_LIST") or []:
                win = self.d.create_resource_object("window", wid)
                if (self.prop(win, "_NET_WM_PID") or [None])[0] == pid:
                    return win
            time.sleep(0.2)
        return None

    def geometry(self, win):
        g = win.get_geometry()
        pos = self.root.translate_coords(win, 0, 0)
        extents = self.prop(win, "_NET_FRAME_EXTENTS") or [0, 0, 0, 0]
        left, right, top, bottom = extents
        client = {"x": pos.x, "y": pos.y, "width": g.width, "height": g.height}
        frame = {"x": pos.x - left, "y": pos.y - top,
                 "width": g.width + left + right, "height": g.height + top + bottom}
        return client, frame

    def maximized(self, win):
        state = self.prop(win, "_NET_WM_STATE") or []
        names = {self.d.get_atom_name(a) for a in state}
        return bool(names & {"_NET_WM_STATE_MAXIMIZED_VERT", "_NET_WM_STATE_MAXIMIZED_HORZ"})


def inside(rect, mon):
    return (rect["x"] >= mon["x"] and rect["y"] >= mon["y"]
            and rect["x"] + rect["width"] <= mon["x"] + mon["width"]
            and rect["y"] + rect["height"] <= mon["y"] + mon["height"])


class Window:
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
                continue
            with self.cond:
                self.replies[reply.get("id")] = reply
                self.cond.notify_all()

    def raw(self, method, params=None, timeout=60):
        with self.cond:
            self.counter += 1
            rid = f"m{self.counter}"
        request = {"id": rid, "method": method}
        if params is not None:
            request["params"] = params
        self.process.stdin.write(json.dumps(request) + "\n")
        self.process.stdin.flush()
        with self.cond:
            if not self.cond.wait_for(lambda: rid in self.replies, timeout):
                return {"ok": False, "error": {"code": "CLIENT_TIMEOUT"}}
            return self.replies.pop(rid)

    def stderr(self):
        return pathlib.Path(self.log).read_text(errors="replace")

    def stop(self, binary, sock):
        if self.process.poll() is None:
            subprocess.run([binary, "cli", "shutdown", "--socket", sock],
                           capture_output=True, timeout=30)
        try:
            self.process.wait(timeout=20)
            return True
        except subprocess.TimeoutExpired:
            self.process.send_signal(signal.SIGTERM)
            try:
                self.process.wait(timeout=10)
            except subprocess.TimeoutExpired:
                self.process.kill()
            return False


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    parser.add_argument("--with-default", action="store_true",
                        help="also open one unconfigured window (may take the focus)")
    opts = parser.parse_args()
    binary = os.path.abspath(opts.binary)
    if not os.environ.get("DISPLAY") or os.environ.get("WAYLAND_DISPLAY"):
        print("SKIP: needs an X11 DISPLAY without WAYLAND_DISPLAY")
        return 2
    results = Results()
    x = X11()
    xr = x.monitors()
    print("RandR monitors:", json.dumps(xr), flush=True)
    base = tempfile.mkdtemp(prefix="nz-mon-", dir=os.environ.get("TMPDIR", "/tmp"))
    sock = os.path.join(base, "s.sock")
    cfg = os.path.join(base, "cfg")
    os.makedirs(cfg, mode=0o700)
    env = dict(os.environ)
    env.pop("NAUTAZ_MONITOR", None)
    env["NAUTAZ_CONFIG_DIR"] = cfg
    env.setdefault("LD_LIBRARY_PATH", os.path.dirname(binary))
    by_name = {m["name"]: m for m in xr}

    def launch(tag, args=(), extra_env=None):
        e = dict(env)
        e.update(extra_env or {})
        w = Window(binary, ["--socket", sock, *args], e, os.path.join(base, f"{tag}.log"))
        return w

    def open_and_check(tag, args, expect_name, expect_source, extra_env=None, check_focus=True):
        before = x.active()
        w = launch(tag, args, extra_env)
        caps = w.raw("capabilities", timeout=90)
        win = x.find(w.process.pid)
        time.sleep(1.5)  # let the WM finish placing (and possibly focusing) the window
        after = x.active()
        window = (caps.get("result") or {}).get("window") or {}
        monitor = window.get("monitor") or {}
        results.check(f"{tag}: capabilities ok", caps.get("ok"), caps)
        results.check(f"{tag}: placed={expect_name} source={expect_source}",
                      monitor.get("placed") == expect_name and monitor.get("source") == expect_source,
                      monitor)
        geo = None
        if win is not None:
            client, frame = x.geometry(win)
            geo = (client, frame)
            if expect_name:
                mon = by_name[expect_name]
                results.check(f"{tag}: client area inside {expect_name}", inside(client, mon),
                              f"client={client} monitor={mon}")
                results.check(f"{tag}: frame inside {expect_name}", inside(frame, mon),
                              f"frame={frame} monitor={mon}")
                results.check(f"{tag}: not maximized", not x.maximized(win))
            print(f"  {tag}: client={client} frame={frame}", flush=True)
        else:
            results.check(f"{tag}: window found", False, "no _NET_WM_PID match")
        if check_focus:
            results.check(f"{tag}: focus unchanged (_NET_ACTIVE_WINDOW)",
                          before == after and (win is None or after != win.id),
                          f"before={before} after={after} nautaz={win.id if win else None}")
        return w, window, win, geo

    # M1: the monitor list matches RandR.
    w, window, _, _ = open_and_check(f"flag-{xr[0]['name']}", ["--monitor", xr[0]["name"]],
                                     xr[0]["name"], "flag")
    listed = window.get("monitors") or []
    results.check("monitors list matches RandR",
                  sorted(json.dumps(m, sort_keys=True) for m in listed)
                  == sorted(json.dumps(m, sort_keys=True) for m in xr), f"{listed} vs {xr}")
    results.check("shutdown by cli", w.stop(binary, sock))

    for mon in xr[1:]:
        w, _, _, _ = open_and_check(f"flag-{mon['name']}", ["--monitor", mon["name"]],
                                    mon["name"], "flag")
        results.check(f"flag-{mon['name']}: shutdown by cli", w.stop(binary, sock))

    names = [m["name"] for m in xr]
    a = names[-1]
    b = names[1] if len(names) > 1 else names[0]

    # Env and saved preference; the flag beats both.
    w, _, _, _ = open_and_check("env", [], a, "env", {"NAUTAZ_MONITOR": a})
    w.stop(binary, sock)
    pathlib.Path(cfg, "desktop.json").write_text(json.dumps({"version": 1, "monitor": b}))
    w, _, _, _ = open_and_check("saved", [], b, "saved")
    w.stop(binary, sock)
    w, _, _, _ = open_and_check("flag beats env+saved", ["--monitor", a], a, "flag",
                                {"NAUTAZ_MONITOR": b})
    w.stop(binary, sock)
    primary = next((m["name"] for m in xr if m["primary"]), None)
    if primary:
        w, _, _, _ = open_and_check("primary", ["--monitor=primary"], primary, "flag")
        w.stop(binary, sock)

    # Unplugged name: window-manager placement + warning, never an error.
    w = launch("unplugged", ["--monitor", "HDMI-9-9"])
    caps = w.raw("capabilities", timeout=90)
    monitor = ((caps.get("result") or {}).get("window") or {}).get("monitor") or {}
    results.check("unplugged: opens, placed=null, fallback reason",
                  caps.get("ok") and monitor.get("placed") is None
                  and "HDMI-9-9" in (monitor.get("fallback") or ""), monitor)
    results.check("unplugged: warning on stderr",
                  "HDMI-9-9" in w.stderr() and "warning" in w.stderr(), w.stderr()[-400:])
    w.stop(binary, sock)

    # Invalid values fail before CEF starts.
    for tag, args, extra in [("bad flag", ["--monitor", "a b"], {}),
                             ("missing value", ["--monitor"], {}),
                             ("bad env", [], {"NAUTAZ_MONITOR": "x;y"})]:
        e = dict(env)
        e.update(extra)
        start = time.time()
        p = subprocess.run([binary, "--socket", sock, *args], env=e, capture_output=True,
                           text=True, timeout=30, stdin=subprocess.DEVNULL)
        results.check(f"{tag}: exit 2 fast with INVALID_ARGUMENT",
                      p.returncode == 2 and "INVALID_ARGUMENT" in p.stderr
                      and time.time() - start < 5, (p.returncode, p.stderr[-200:]))

    # ui.settings hook: save + move now to another monitor.
    pathlib.Path(cfg, "desktop.json").unlink()
    w, _, win, _ = open_and_check("hook start", ["--monitor", names[0]], names[0], "flag")
    target = names[-1] if names[-1] != names[0] else None
    if target and win is not None:
        r = w.raw("ui.settings", {"monitor": target, "moveNow": True})
        results.check("hook: saved and movedTo", r.get("ok")
                      and r["result"].get("monitor") == target
                      and r["result"].get("movedTo") == target, r)
        moved = False
        for _ in range(30):
            client, frame = x.geometry(win)
            if inside(client, by_name[target]):
                moved = True
                break
            time.sleep(0.2)
        results.check(f"hook: window moved inside {target}", moved, f"client={client}")
        saved = json.loads(pathlib.Path(cfg, "desktop.json").read_text())
        results.check("hook: desktop.json has the monitor", saved.get("monitor") == target, saved)
        caps = w.raw("capabilities")
        results.check("hook: capabilities.window.monitor.saved updated",
                      caps["result"]["window"]["monitor"]["saved"] == target)
        r = w.raw("ui.settings", {"monitor": "cursor"})
        saved = json.loads(pathlib.Path(cfg, "desktop.json").read_text())
        results.check("hook: cursor removes the key", r.get("ok") and "monitor" not in saved, saved)
        r = w.raw("ui.settings", {"monitor": "a b"})
        results.check("hook: invalid monitor rejected", not r.get("ok"), r)
    w.stop(binary, sock)

    if opts.with_default:
        w, window, _, _ = open_and_check("default (cursor)", [], None, "cursor", check_focus=False)
        w.stop(binary, sock)

    shutil.rmtree(base, ignore_errors=True)
    failed = [n for n, ok in results.items if not ok]
    print(f"\n{len(results.items) - len(failed)} PASS / {len(failed)} FAIL", flush=True)
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
