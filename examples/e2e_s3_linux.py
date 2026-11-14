#!/usr/bin/env python3
"""S3 Linux slice (spec 004): F43 native headless, F42 service, F44 crash isolation,
F47 quotas/retention and no orphan processes.

Runs WITHOUT any display: DISPLAY and WAYLAND_DISPLAY are removed from the browser
environment and no Xvfb/Xephyr is started. The sandbox stays on (no `--no-sandbox`,
never root). Fixtures are local (127.0.0.1); every daemon uses a private socket,
HOME, TMPDIR and artifacts dir.

Usage:
  cargo build --locked --features cef-engine
  env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s3_linux.py $PWD/target/debug/nautaz
"""
import json
import os
import pathlib
import signal
import subprocess
import sys
import time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from gate_common import Daemon, Fixture, Session, find_node, run_gate, wait_until  # noqa: E402
from e2e_s2_capture import pixel, png_rgba  # noqa: E402

PAGE = """<!doctype html><meta charset="utf-8"><title>Headless</title>
<style>body{margin:0;font:18px sans-serif}#box{position:absolute;left:0;top:0;width:100px;height:100px;background:rgb(0,160,64)}
canvas{position:absolute;left:120px;top:0}#name{position:absolute;left:20px;top:140px;width:200px;height:32px}
#go{position:absolute;left:20px;top:200px;width:160px;height:40px}p{position:absolute;left:20px;top:260px}</style>
<div id="box"></div><canvas id="c" width="100" height="100"></canvas>
<input id="name" aria-label="Name"><button id="go" onclick="this.textContent='Sent';fetch('/report?tag=go&value='+encodeURIComponent(document.getElementById('name').value))">Go</button>
<p id="txt">Texto con fuentes: ñ á 漢字</p>
<script>
const g=document.getElementById('c').getContext('2d');g.fillStyle='rgb(220,20,20)';g.fillRect(0,0,100,100);
let webgl='none';try{const c=document.createElement('canvas');const x=c.getContext('webgl2')||c.getContext('webgl');
if(x){const d=x.getExtension('WEBGL_debug_renderer_info');webgl=d?x.getParameter(d.UNMASKED_RENDERER_WEBGL):'available';}}catch(e){webgl='error:'+e}
fetch('/report?tag=webgl&value='+encodeURIComponent(webgl));
fetch('/report?tag=fonts&value='+document.fonts.status);
</script>"""

ALIVE = "<!doctype html><meta charset='utf-8'><title>{t}</title><p id='ok'>{t} alive</p>"


class HeadlessSession(Session):
    """Session whose browser never sees a display (the DISPLAY printed by the base
    class is ignored: `env()` removes DISPLAY and WAYLAND_DISPLAY)."""

    def __init__(self, binary, name):
        super().__init__(binary, name)
        print("headless: DISPLAY and WAYLAND_DISPLAY removed from every browser process", flush=True)

    def env(self, display=True):
        value = super().env(display=False)
        value.pop("DISPLAY", None)
        value.pop("WAYLAND_DISPLAY", None)
        value.update(getattr(self, "extra_env", {}))
        return value


def proc_tree(root):
    children, starts = {}, {}
    for entry in pathlib.Path("/proc").iterdir():
        if not entry.name.isdigit():
            continue
        try:
            fields = (entry / "stat").read_text().rsplit(")", 1)[1].split()
        except OSError:
            continue
        children.setdefault(int(fields[1]), []).append(int(entry.name))
        starts[int(entry.name)] = fields[19]
    out, stack = set(), [root]
    while stack:
        pid = stack.pop()
        for child in children.get(pid, []):
            out.add((child, starts.get(child)))
            stack.append(child)
    return out


def alive(entries):
    left = []
    for pid, start in entries:
        try:
            fields = pathlib.Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
        except OSError:
            continue
        if fields[19] == start and fields[0] != "Z":
            left.append(pid)
    return left


def cmdline(pid):
    try:
        return pathlib.Path(f"/proc/{pid}/cmdline").read_bytes().split(b"\0")
    except OSError:
        return []


def renderers(root):
    """Renderers are forked by the sandboxed zygote and keep its argv, so they are found
    by position: browser -> zygote -> zygote(sandboxed init) -> renderer."""
    children = {}
    for pid, _ in proc_tree(root):
        try:
            ppid = int(pathlib.Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()[1])
        except OSError:
            continue
        children.setdefault(ppid, []).append(pid)
    found = []
    for zygote in children.get(root, []):
        argv = cmdline(zygote)
        if b"--type=zygote" not in argv or b"--no-zygote-sandbox" in argv:
            continue
        for init in children.get(zygote, []):
            found.extend(children.get(init, []))
    return found


def x11_sockets(root):
    """Unix sockets of the process tree whose peer path is an X11 socket."""
    names = {}
    try:
        for line in pathlib.Path("/proc/net/unix").read_text().splitlines()[1:]:
            parts = line.split()
            if len(parts) >= 8:
                names[parts[6]] = parts[7]
    except OSError:
        return None
    found = []
    for pid in [root] + [pid for pid, _ in proc_tree(root)]:
        try:
            fds = list(pathlib.Path(f"/proc/{pid}/fd").iterdir())
        except OSError:
            continue
        for fd in fds:
            try:
                target = os.readlink(fd)
            except OSError:
                continue
            if target.startswith("socket:["):
                path = names.get(target[8:-1], "")
                if "X11-unix" in path or "wayland" in path:
                    found.append((pid, path))
    return found


def sandbox_status(pid):
    try:
        text = pathlib.Path(f"/proc/{pid}/status").read_text()
    except OSError:
        return None
    fields = dict(line.split(":", 1) for line in text.splitlines() if ":" in line)
    return {
        "seccomp": fields.get("Seccomp", "").strip(),
        "nspid": fields.get("NSpid", "").split(),
        "nonewprivs": fields.get("NoNewPrivs", "").strip(),
    }


def profiles(session):
    return sorted(p.name for p in (session.root / "tmp").glob("nautaz-profile-*"))


def section_headless(session, r, fx):
    d = Daemon(session, "headless")
    r.check("F43 serve starts with no DISPLAY/WAYLAND_DISPLAY and no Xvfb", d.ready(), d.stderr_path.read_text()[-800:])
    caps = d.call("capabilities")
    display = caps.get("display", {})
    r.check("F43 capabilities reports display.mode=headless (auto)",
            display.get("mode") == "headless" and display.get("source") == "auto", display)
    r.check("F43 capabilities headlessNativeValidated=true and xvfb=false",
            caps.get("headlessNativeValidated") is True and display.get("xvfb") is False, caps.get("headlessNativeValidated"))
    environ = pathlib.Path(f"/proc/{d.process.pid}/environ").read_bytes().split(b"\0")
    r.check("F43 browser process environment has no DISPLAY/WAYLAND_DISPLAY",
            not any(e.startswith((b"DISPLAY=", b"WAYLAND_DISPLAY=")) for e in environ))
    r.check("F43 not running as root", os.getuid() != 0, os.getuid())

    space = d.create_space(400, 320)
    d.goto(space, fx.base + "/page")
    time.sleep(0.5)
    x11 = x11_sockets(d.process.pid)
    r.check("F43 no X11/Wayland socket open in the whole process tree", x11 == [], x11)
    tree = proc_tree(d.process.pid)
    argvs = [cmdline(pid) for pid, _ in tree]
    r.check("F43 no helper runs with --no-sandbox or --single-process",
            not any(b"--no-sandbox" in a or b"--single-process" in a for a in argvs))
    # Zygote-forked helpers keep the zygote argv; launched utilities show the propagated switches.
    r.check("F43 launched helpers carry the propagated headless GL switch (--use-angle=swiftshader)",
            any(b"--use-angle=swiftshader" in a for a in argvs), [a[:2] for a in argvs])
    stderr = d.stderr_path.read_text(errors="replace")
    r.check("F43 no X display errors and no GPU init failure in the log",
            "Missing X server" not in stderr and "default X display" not in stderr
            and "Exiting GPU process" not in stderr, stderr[-600:])
    rend = renderers(d.process.pid)
    states = {pid: sandbox_status(pid) for pid in rend}
    r.check("F43 renderer(s) sandboxed: seccomp-bpf filter (Seccomp 2) and own PID namespace",
            bool(rend) and all(s and s["seccomp"] == "2" and len(s["nspid"]) >= 2 for s in states.values()), states)

    shot = d.call("screenshot", {"space": space})
    width, height, rows = png_rgba(shot["path"])
    r.check("F43 screenshot PNG has the viewport size", (width, height) == (400, 320), (width, height))
    css = pixel(rows, 50, 50)
    canvas = pixel(rows, 170, 50)
    r.check("F43 CSS box rendered (green pixel)", css[1] > 120 and css[0] < 60 and css[2] < 110, css)
    r.check("F43 2D canvas rendered (red pixel)", canvas[0] > 180 and canvas[1] < 60, canvas)
    r.check("F43 web fonts API ready", wait_until(lambda: fx.events("fonts"), 5) == ["loaded"], fx.events("fonts"))
    webgl = wait_until(lambda: fx.events("webgl"), 5)
    print(f"info: WebGL in headless = {webgl}")

    snap = d.call("snapshot", {"space": space})
    button = find_node(snap, role="button", name="Go")
    textbox = find_node(snap, role="textbox", name="Name")
    r.check("F43 snapshot sees the textbox and button", bool(button and textbox), snap.get("nodes", [])[:6])
    d.call("click", {"space": space, "ref": textbox["ref"], "revision": snap["revision"]})
    d.call("type", {"space": space, "text": "sin pantalla"})
    d.call("click", {"space": space, "ref": button["ref"], "revision": snap["revision"]})
    r.check("F43 input: click+type reach the page (server sees the value)",
            wait_until(lambda: fx.events("go"), 5) == ["sin pantalla"], fx.events("go"))
    waited = d.call("wait", {"space": space, "condition": {"kind": "text", "text": "Sent"}, "timeoutMs": 3000})
    r.check("F43 wait text after click", waited.get("matched") is True, waited)
    code, cli = d.cli("status", {"space": space})
    r.check("F42 nautaz cli works against the headless daemon", code == 0 and cli.get("ok") is True, cli)
    return d, space


def section_crash(session, r, fx, d):
    a = d.create_space(400, 300)
    b = d.create_space(400, 300)
    d.goto(a, fx.base + "/a")
    d.goto(b, fx.base + "/b")
    time.sleep(0.5)
    isolated = None
    observations = []
    names = {a: "a", b: "b"}
    already = set()
    # Kill renderers one at a time; every open space (also the headless one) is observed.
    for pid in renderers(d.process.pid):
        try:
            os.kill(pid, signal.SIGKILL)
        except ProcessLookupError:
            continue
        time.sleep(1.0)
        listed = d.call("space.list")
        phases = {names.get(s.get("space") or s.get("id"), "other"): s["phase"] for s in listed}
        newly = {s.get("space") or s.get("id") for s in listed if s["phase"] == "crashed"} - already
        already |= newly
        observations.append((pid, phases, len(newly)))
        if len(newly) > 1:
            break
        hit = [names[space] for space in newly if space in names]
        if hit:
            isolated = hit[0]
            break
    print(f"info: renderer kills -> {observations}")
    r.check("F44 each renderer kill crashes at most one space",
            all(count <= 1 for _, _, count in observations), observations)
    r.check("F44 killing the renderer of a or b crashes exactly that space", isolated is not None, observations)
    if isolated is None:
        return
    victim, other = (a, b) if isolated == "a" else (b, a)
    other_title = "B" if isolated == "a" else "A"
    probe = d.try_call("snapshot", {"space": victim})
    r.check("F44 crashed space reports RENDERER_CRASHED", not probe[0] and probe[1].get("code") == "RENDERER_CRASHED", probe)
    st = d.status(other)
    r.check("F44 the other space stays loaded", st["phase"] == "loaded" and st["title"] == other_title, st)
    ok_snap = d.try_call("snapshot", {"space": other})
    r.check("F44 the other space still answers probes", ok_snap[0] and ok_snap[1]["count"] > 0, ok_snap)
    nav = d.try_call("navigate", {"space": victim, "url": fx.base + "/again"})
    recovered = wait_until(lambda: (lambda s: s if s["phase"] == "loaded" and "/again" in s["url"] else None)(d.status(victim)), 15)
    r.check("F44 crashed space recovers with navigate", nav[0] and recovered and recovered["title"] == "Again", recovered)
    d.call("space.close", {"space": victim})
    fresh = d.create_space(400, 300)
    d.goto(fresh, fx.base + "/a")
    r.check("F44 a crashed space can be closed and recreated", d.status(fresh)["phase"] == "loaded")
    r.check("F44 daemon survived", d.process.poll() is None)


def section_quota(session, r, fx):
    session.extra_env = {
        "NAUTAZ_ARTIFACTS": str(session.root / "artifacts-quota"),
        "NAUTAZ_QUOTA_ARTIFACTS_BYTES": "1",
        "NAUTAZ_QUOTA_EVIDENCE_BYTES": "1",
        "NAUTAZ_QUOTA_RECORDINGS_BYTES": "1000",
    }
    d = Daemon(session, "quota")
    session.extra_env = {}
    try:
        assert d.ready(), d.stderr_path.read_text()
        caps = d.call("capabilities")
        r.check("F47 capabilities report quotas and usage",
                caps.get("artifacts", {}).get("quotas", {}).get("artifactsBytes") == 1, caps.get("artifacts"))
        space = d.create_space(300, 200)
        d.goto(space, fx.base + "/a")
        first = d.try_call("screenshot", {"space": space})
        r.check("F47 first screenshot fits the empty artifacts dir", first[0], first)
        second = d.try_call("screenshot", {"space": space})
        r.check("F47 second screenshot -> QUOTA_EXCEEDED (artifacts scope)",
                not second[0] and second[1].get("code") == "QUOTA_EXCEEDED"
                and second[1].get("scope") == "artifacts" and second[1].get("limitBytes") == 1, second)
        record = d.try_call("record", {"space": space, "action": "start", "maxBytes": 5000})
        r.check("F47 record start reserves maxBytes against the recordings quota",
                not record[0] and record[1].get("code") == "QUOTA_EXCEEDED", record)
        art = session.root / "artifacts-quota"
        env = session.env()
        usage = json.loads(subprocess.run([str(session.binary), "artifacts", "usage", "--dir", str(art)],
                                          capture_output=True, text=True, env=env, timeout=20).stdout)
        r.check("F47 `nautaz artifacts usage` counts the screenshot", usage["usage"]["screenshots"] > 0, usage)
        guarded = json.loads(subprocess.run([str(session.binary), "artifacts", "prune", "--dir", str(art), "--max-age-secs", "0"],
                                            capture_output=True, text=True, env=env, timeout=20).stdout)
        r.check("F47 prune keeps fresh (in-use) units", guarded["deleted"] == [], guarded)
        old = time.time() - 3600
        for path in art.glob("*.png"):
            os.utime(path, (old, old))
        dry = json.loads(subprocess.run([str(session.binary), "artifacts", "prune", "--dir", str(art), "--max-age-secs", "600", "--dry-run"],
                                        capture_output=True, text=True, env=env, timeout=20).stdout)
        r.check("F47 prune --dry-run lists without deleting", len(dry["deleted"]) == 1 and list(art.glob("*.png")), dry)
        pruned = json.loads(subprocess.run([str(session.binary), "artifacts", "prune", "--dir", str(art), "--max-age-secs", "600"],
                                           capture_output=True, text=True, env=env, timeout=20).stdout)
        r.check("F47 prune by age deletes the old screenshot", pruned["ok"] and pruned["after"]["total"] == 0, pruned)
        again = d.try_call("screenshot", {"space": space})
        r.check("F47 screenshots work again after pruning", again[0], again)
        # Free the artifacts total again so only the evidence quota decides below.
        for path in art.glob("*.png"):
            os.utime(path, (old, old))
        subprocess.run([str(session.binary), "artifacts", "prune", "--dir", str(art), "--max-age-secs", "600"],
                       capture_output=True, text=True, env=env, timeout=20)
        d.call("evidence", {"space": space, "action": "start"})
        d.call("navigate", {"space": space, "url": fx.base + "/b"})
        exported = d.try_call("evidence", {"space": space, "action": "export"})
        r.check("F47 evidence export (empty evidence dir) is allowed", exported[0], exported)
        refused = d.try_call("evidence", {"space": space, "action": "export"})
        r.check("F47 evidence export over quota -> QUOTA_EXCEEDED",
                not refused[0] and refused[1].get("code") == "QUOTA_EXCEEDED", refused)
    finally:
        d.shutdown()


def section_orphans(session, r, fx, d):
    # 1. shutdown (headless daemon from section 1)
    seen = proc_tree(d.process.pid)
    socket_path = d.socket_path
    d.call("shutdown")
    rc = d.process.wait(timeout=20)
    left = wait_until(lambda: not alive(seen), 10)
    r.check("F47 shutdown: daemon exits 0 and no helper survives", rc == 0 and left, alive(seen))
    r.check("F47 shutdown: socket removed", not socket_path.exists())

    # 2. SIGTERM
    before = set(profiles(session))
    t = Daemon(session, "sigterm")
    assert t.ready(), t.stderr_path.read_text()
    space = t.create_space(300, 200)
    t.goto(space, fx.base + "/a")
    seen = proc_tree(t.process.pid)
    created = set(profiles(session)) - before
    t.process.send_signal(signal.SIGTERM)
    rc = t.process.wait(timeout=20)
    r.check("F47 SIGTERM: orderly exit 0", rc == 0, rc)
    r.check("F47 SIGTERM: no helper survives", wait_until(lambda: not alive(seen), 10), alive(seen))
    r.check("F47 SIGTERM: temporary profile removed", created and not (created & set(profiles(session))), created)
    r.check("F47 SIGTERM: socket removed", not t.socket_path.exists())

    # 3. parent dies (stdin --service owned by an intermediate process)
    before = set(profiles(session))
    script = ("import subprocess,sys,time\n"
              "p=subprocess.Popen(sys.argv[1:],stdin=subprocess.PIPE,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)\n"
              "p.stdin.write(b'{\"id\":\"1\",\"method\":\"space.create\",\"params\":{\"viewport\":{\"width\":300,\"height\":200}}}\\n');p.stdin.flush()\n"
              "print(p.pid,flush=True);time.sleep(600)\n")
    parent = subprocess.Popen([sys.executable, "-c", script, str(session.binary), "--service"],
                              stdout=subprocess.PIPE, text=True, env=session.env())
    child = int(parent.stdout.readline())
    wait_until(lambda: len(proc_tree(child)) >= 3, 15)
    seen = proc_tree(child) | {(child, None)}
    created = set(profiles(session)) - before
    parent.kill()
    parent.wait()
    gone = wait_until(lambda: not os.path.exists(f"/proc/{child}") and not alive(seen - {(child, None)}), 20)
    r.check("F47 parent killed: --service sees stdin EOF and exits with all helpers", gone, alive(seen))
    r.check("F47 parent killed: temporary profile removed", created and not (created & set(profiles(session))), created)

    # 4. browser SIGKILL: helpers must still go away (profile cleanup is impossible here)
    k = Daemon(session, "sigkill")
    assert k.ready(), k.stderr_path.read_text()
    space = k.create_space(300, 200)
    k.goto(space, fx.base + "/a")
    seen = proc_tree(k.process.pid)
    k.process.kill()
    k.process.wait()
    r.check("F47 browser SIGKILL: no helper survives", wait_until(lambda: not alive(seen), 15), alive(seen))
    r.gap("F47 browser SIGKILL leaves its temporary profile dir (no handler can run); the next start uses a new one",
          profiles(session))


def body(session, r):
    fx = Fixture({
        "/page": PAGE,
        "/a": ALIVE.format(t="A"),
        "/b": ALIVE.format(t="B"),
        "/again": ALIVE.format(t="Again"),
    })
    d = None
    try:
        d, _ = section_headless(session, r, fx)
        section_crash(session, r, fx, d)
        section_quota(session, r, fx)
        section_orphans(session, r, fx, d)
        d = None
    finally:
        if d is not None:
            d.shutdown()
        fx.close()


if __name__ == "__main__":
    import gate_common

    gate_common.Session = HeadlessSession
    run_gate("s3-linux", body)
