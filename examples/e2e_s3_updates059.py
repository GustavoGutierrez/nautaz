#!/usr/bin/env python3
"""Spec 059 E2E: a real older Nautaz finds, installs and undoes a real newer one, headless.

OLD and NEW are folders with the packages of two versions, built in debug (only a debug build
accepts the certificate authority, key and address of this test):

    nautaz-base-<V>-linux-x86_64.tar.gz and the engine files of scripts/package_linux_engines.py
    nautaz-<V>-linux-x86_64.tar.gz and nautaz_<V>_amd64.deb

    env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s3_updates059.py OLD NEW [--only light,...]

Parts: light (light copy with its Chromium: checks, attacks, a cut at every step, rollback),
base (light copy without an engine), full (managed full package), appimage (a script that
stands for the AppImage: there is no appimagetool here; the squashfs file itself is NOT
tested). The .deb runs in a container with e2e_s3_updates_deb059.py.
"""
import argparse
import ctypes
import json
import os
import pathlib
import shutil
import signal
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from e2e_s3_no_engine057 import NoEngineDaemon  # noqa: E402
from gate_common import Fixture, Results, terminate, wait_until  # noqa: E402
from updates_common import Publisher, Shelf, certificates, clean_env, remove, unpack  # noqa: E402

PAGE = "<!doctype html><title>Page of the test</title><h1>Pages open</h1>"
CUTS = ["downloading", "verifying", "testing", "engine", "installing"]


class World:
    def __init__(self, options, work, results):
        self.work, self.check = work, results.check
        self.old, self.new = options.old.resolve(), options.new.resolve()
        self.home, self.processes, self.root = work / "home", [], work
        (work / "sockets").mkdir(mode=0o700)
        self.packages = unpack(self.one(self.old, "nautaz-base-*.tar.gz"), work / "light")
        self.ca = certificates(work)
        self.shelf = Shelf(work)
        self.publisher = Publisher(work, self.packages / "bin/nautaz")
        self.releases, self.bundles = {}, {}
        for packages, name in ((self.old, "full-old"), (self.new, "full-new")):
            # Unpacked only by the parts that need it: the name of its folder is known.
            archive = self.one(packages, "nautaz-[0-9]*-linux-x86_64.tar.gz")
            bundle = work / name / archive.name.removesuffix(".tar.gz")
            self.bundles[packages] = (archive, bundle)
            version, folder = self.publisher.prepare(packages, appimage_script(bundle))
            self.shelf.files |= {path.name: path for path in folder.iterdir()}
            self.releases[version] = folder
        self.v_old, self.v_new = self.releases
        self.signed = {version: self.publisher.sign(self.shelf, version, folder)
                       for version, folder in self.releases.items()}
        self.fresh_home()

    @staticmethod
    def one(folder, pattern):
        found, = [path for path in folder.glob(pattern)]
        return found

    def full(self, packages):
        archive, bundle = self.bundles[packages]
        if not bundle.exists():
            unpack(archive, bundle.parent)
        return bundle

    def fresh_home(self):
        remove(self.home)
        for name in ("run", "tmp"):
            (self.home / name).mkdir(parents=True, mode=0o700)

    def env(self, **extra):
        return clean_env(self.home, **self.publisher.env(self.shelf, self.ca), **extra)

    def run(self, binary, *args, wrap=(), **extra):
        """`(exit code, answer, stderr)`."""
        done = subprocess.run([*wrap, str(binary), *map(str, args)], capture_output=True, text=True, timeout=300,
                              stdin=subprocess.DEVNULL, env=self.env(**extra))
        lines = done.stdout.strip().splitlines()
        return done.returncode, json.loads(lines[-1]) if lines else {}, done.stderr

    def publish(self, version):
        self.shelf.release = self.signed[version]

    def serve(self, binary, name, *args, **extra):
        self.binary = binary
        daemon = NoEngineDaemon(self, self.env(**extra), name, *args)
        assert daemon.ready(20), daemon.stderr_path.read_text()
        return daemon

    def opens_page(self, binary, url, name):
        """`(version, title)` of a page opened with the engine this copy finds."""
        daemon = self.serve(binary, name, "--headless", NAUTAZ_NO_UPDATE_CHECK="1")
        try:
            if daemon.call("capabilities")["engine"] != "cef":
                return None
            space = daemon.create_space()
            return daemon.goto(space, url)["title"]
        finally:
            daemon.shutdown()
            terminate(daemon.process)


def appimage_script(bundle):
    """What the AppImage runtime does, without its squashfs: the variables and AppRun."""
    return (f'#!/bin/sh\nexport APPIMAGE="$(readlink -f "$0")" APPDIR="{bundle}"\n'
            f'[ "$1" = healthcheck ] && exec "{bundle}/bin/nautaz-healthcheck"\n'
            f'exec "{bundle}/bin/nautaz" "$@"\n').encode()


def code(answer):
    return answer.get("error", {}).get("code")


def announced(daemon):
    """`capabilities.update` once it names a version."""
    def update():
        known = daemon.call("capabilities")["update"]
        return known if known["available"] else None
    return wait_until(update, 20)


def version_of(world, binary):
    return world.run(binary, "update", "status")[1]["result"]["version"]


def tree(folder):
    return {str(path.relative_to(folder)): path.lstat().st_mtime_ns for path in folder.rglob("*")}


def light(world, url):
    check, shelf, home = world.check, world.shelf, world.home
    unpacked = world.packages / "bin/nautaz"

    # --- installing the package of a person ------------------------------------------------
    status, answer, _ = world.run(unpacked, "update", "install")
    check("A07 nothing published yet: said, and nothing happens", status == 1 and code(answer) == "UPDATE_NOT_PUBLISHED", answer)
    world.publish(world.v_new)
    status, answer, _ = world.run(unpacked, "update", "install", "--yes")
    check("A07 an unpacked package says the exact command", code(answer) == "UPDATE_BY_HAND"
          and f"{unpacked} update setup" in answer["error"]["message"], answer)
    status, answer, _ = world.run(unpacked, "update", "setup")
    check("A04 setup without a terminal or --yes is refused", code(answer) == "CONFIRMATION_REQUIRED", answer)
    status, answer, _ = world.run(unpacked, "update", "setup", "--yes")
    nautaz = home / ".local/bin/nautaz"
    check("A08 setup installs the light package for the user", status == 0 and nautaz.is_symlink()
          and (home / ".local/share/applications/nautaz.desktop").is_file()
          and answer["result"]["next"] == "nautaz engines install chromium", answer)

    # --- Chromium, from the same signed release --------------------------------------------
    status, answer, _ = world.run(nautaz, "engines", "install", "chromium", "--yes")
    check("A08 the Chromium of another version is not offered", code(answer) == "ENGINE_VERSION_MISMATCH", answer)
    # As if the new version had never been seen; that an older one is refused is checked below.
    (home / ".config/nautaz/updates.json").unlink()
    world.publish(world.v_old)
    status, answer, _ = world.run(nautaz, "update", "check")
    check("A01 the version in use is up to date (exit 0)", status == 0 and answer["result"]["available"] is False, answer)
    status, answer, err = world.run(nautaz, "engines", "install", "chromium")
    check("A04 Chromium waits for the person", code(answer) == "CONFIRMATION_REQUIRED" and shelf.downloaded() == [], answer)
    status, answer, err = world.run(nautaz, "engines", "install", "chromium", "--yes")
    check("A08 `engines install chromium` downloads and installs it", status == 0 and "downloading: " in err, (answer, err[-600:]))
    check("A08 a page opens with it", world.opens_page(nautaz, url, "first") == "Page of the test")
    check("A09 the downloads are gone", not any((home / ".cache/nautaz/updates").glob("*/*")))
    # The later attempts start from here.
    snapshot = world.work / "snapshot"
    subprocess.run(["cp", "-al", home, snapshot], check=True)

    def restore():
        remove(home)
        subprocess.run(["cp", "-al", snapshot, home], check=True)

    # --- the check -------------------------------------------------------------------------
    world.publish(world.v_new)
    shelf.requests.clear()
    status, answer, _ = world.run(nautaz, "update", "check")
    found = answer["result"]
    runtime, adapter = (next(p for p in world.new.iterdir() if p.name.startswith(f"nautaz-engine-chromium-{role}-"))
                        for role in ("runtime", "adapter"))
    base = world.one(world.new, "nautaz-base-*")
    small = adapter.stat().st_size + base.stat().st_size
    check("A01 a new version: exit 100, versions, notes and key", status == 100 and found["latest"] == world.v_new
          and found["notes"]["es"].startswith("https://") and len(found["keyId"]) == 16, answer)
    check("A08 the runtime already here is reused and the size is said before", found["engine"]["reused"] == ["runtime"]
          and found["engine"]["download"] == ["adapter"] and small < found["downloadBytes"] < small + 200_000, found)
    check("A01 looking downloads nothing else", shelf.downloaded() == [])
    headers = {name.lower(): value for name, value in shelf.requests[0][1].items()}
    check("A02 the request says nothing about the user", headers["user-agent"] == "nautaz"
          and set(headers) <= {"host", "user-agent", "accept", "accept-encoding", "connection"}, headers)

    # --- the service -----------------------------------------------------------------------
    shelf.requests.clear()
    shelf.hang = True
    started = time.monotonic()
    daemon = world.serve(nautaz, "announce", "--headless")
    space = daemon.create_space()
    daemon.goto(space, url)
    check("A02 a server that does not answer delays nothing", time.monotonic() - started < 15 and
          daemon.call("capabilities")["update"] == {"available": False})
    shelf.hang = False
    seen = announced(daemon)
    check("A05 `serve` says it in capabilities and on stderr", seen and seen["latest"] == world.v_new and seen["approval"] == "person"
          and f"Nautaz {world.v_new} is available" in daemon.stderr_path.read_text(), seen)
    check("A05 stdout stays free", "available" not in daemon.stdout_path.read_text())
    for method in ("update", "update.install", "update.check", "updates", "ui.updates", "engines.install", "install"):
        reply = daemon.raw(method, {"install": True, "yes": True})
        if reply["ok"]:
            check(f"A04 the socket has no {method}", False, reply)
    listed = daemon.call("capabilities")["commands"]
    check("A04 no socket command approves an update", not [name for name in listed if "update" in name or "install" in name], listed)
    mcp = subprocess.run([str(nautaz), "mcp", "--socket", str(daemon.socket_path)], capture_output=True, text=True, timeout=30,
                         env=world.env(), input="\n".join(map(json.dumps, [
                             {"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
                                 "protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": {"name": "t", "version": "1"}}},
                             {"jsonrpc": "2.0", "id": 2, "method": "tools/list"},
                             {"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {
                                 "name": "workspace", "arguments": {"action": "update.install"}}},
                         ])) + "\n")
    replies = {reply["id"]: reply for reply in map(json.loads, mcp.stdout.splitlines()) if "id" in reply}
    refused = replies[3].get("error") or replies[3]["result"].get("isError")
    names = [tool["name"] for tool in replies[2]["result"]["tools"]]
    check("A04 no MCP tool approves an update", refused and sorted(names) == ["act", "inspect", "observe", "run", "workspace"], replies[3])
    check("A04 and nothing was downloaded", shelf.downloaded() == [])

    # --- quiet -----------------------------------------------------------------------------
    def silent(name, why, **extra):
        shelf.requests.clear()
        quiet = world.serve(nautaz, f"quiet-{why}", "--headless", NAUTAZ_LOG="nautaz=debug", **extra)
        decided = wait_until(lambda: "no automatic update check" in quiet.stderr_path.read_text(), 10)
        quiet.shutdown()
        terminate(quiet.process)
        check(f"A02 no automatic check with {name}", decided and why in quiet.stderr_path.read_text()
              and shelf.requests == [], quiet.stderr_path.read_text())

    silent("NAUTAZ_NO_UPDATE_CHECK=1", "environment", NAUTAZ_NO_UPDATE_CHECK="1")
    silent("CI", "ci", CI="true")
    status, answer, _ = world.run(nautaz, "update", "auto-check", "off")
    check("A02 auto-check off is kept", answer["result"] == {"autoCheck": False, "active": False, "offBecause": "setting"}, answer)
    silent("the setting off", "setting")
    check("A02 the manual check still works", world.run(nautaz, "update", "check")[0] == 100)
    world.run(nautaz, "update", "auto-check", "on")

    # --- attacks: nothing changes ----------------------------------------------------------
    app = home / ".local/share/nautaz"
    before = tree(app)
    good = shelf.release
    other = world.publisher.make_key("stranger")
    document = json.loads(good)
    forged = json.loads(world.publisher.sign(shelf, world.v_new, world.releases[world.v_new], key=other))
    altered = base.name
    descriptor, = world.releases[world.v_new].glob("nautaz-engine-chromium-*.signed.json")

    def attack(name, expected, *args):
        status, answer, _ = world.run(nautaz, "update", *(args or ("install", "--yes")))
        check(f"A09 {name}: {expected}", status == 1 and code(answer) == expected and tree(app) == before, answer)

    shelf.release = json.dumps(forged).encode()
    attack("a release signed by a stranger", "UNKNOWN_KEY")
    shelf.release = json.dumps({**forged, "keyId": document["keyId"]}).encode()
    attack("a forged signature with our key id", "BAD_SIGNATURE")
    shelf.release = json.dumps({**document, "payload": forged["payload"][:-8] + "AAAAAAA="}).encode()
    attack("a payload changed after signing", "BAD_SIGNATURE")
    world.publish(world.v_old)
    attack("an older release than one already seen", "RELEASE_OLDER_THAN_SEEN")
    shelf.release = good
    for name in (altered, descriptor.name):
        shelf.altered = name
        attack(f"{name} altered on the server", "ARTIFACT_HASH_MISMATCH")
    shelf.altered = None
    stranger = Shelf(world.work)
    stranger.files = shelf.files
    shelf.redirect = stranger.base
    attack("a redirect to another origin", "UPDATE_ORIGIN")
    check("A09 and the other origin was never asked", stranger.requests == [])
    shelf.redirect = f"http://localhost:{shelf.server.server_port}"
    attack("a redirect without TLS", "UPDATE_ORIGIN")
    shelf.redirect = None

    # --- no permission ---------------------------------------------------------------------
    (app / "app").chmod(0o500)
    status, answer, _ = world.run(nautaz, "update", "install", "--yes")
    (app / "app").chmod(0o755)
    check("A07 without permission: who can and how", code(answer) == "UPDATE_NO_PERMISSION" and tree(app) == before, answer)

    # --- the person ------------------------------------------------------------------------
    status, answer, _ = world.run(nautaz, "update", "install")
    check("A04 installing without a terminal or --yes is refused", code(answer) == "CONFIRMATION_REQUIRED"
          and world.v_new in answer["error"]["message"] and "Chromium (adapter)" in answer["error"]["message"], answer)

    # --- a cut at every step ---------------------------------------------------------------
    daemon.call("shutdown")
    terminate(daemon.process)
    for cut in CUTS:
        restore()
        status, answer, err = world.run(nautaz, "update", "install", "--yes", NAUTAZ_TEST_UPDATE_CUT=cut)
        version, title = version_of(world, nautaz), world.opens_page(nautaz, url, f"cut-{cut}")
        check(f"A08 killed while {cut}: the old Nautaz and its Chromium work", status == -signal.SIGKILL
              and version == world.v_old and title == "Page of the test", (status, version, title, err[-300:]))
        if cut in ("testing", "engine"):
            continue  # Repeating after a cut is proved with the first, the middle and the last one.
        shelf.requests.clear()
        status, answer, err = world.run(nautaz, "update", "install", "--yes")
        check(f"A08 and the next attempt after it ({cut}) finishes", status == 0 and version_of(world, nautaz) == world.v_new, (answer, err[-600:]))
        if cut == "verifying":
            check("A09 what was already downloaded is not asked again", shelf.downloaded() == [], shelf.downloaded())

    # --- installing under a service with a page open ---------------------------------------
    restore()
    daemon = world.serve(nautaz, "running", "--headless", NAUTAZ_NO_UPDATE_CHECK="1")
    space = daemon.create_space()
    daemon.goto(space, url)
    executable = os.readlink(f"/proc/{daemon.process.pid}/exe")
    status, answer, err = world.run(nautaz, "update", "install", "--yes")
    result = answer.get("result", {})
    check("A04 `update install --yes` installs both", status == 0 and result["version"] == world.v_new
          and result["previous"] == world.v_old and result["engine"], (answer, err[-900:]))
    check("A10 the steps are said", all(step in err for step in ("downloading: 100 %", "verifying", "testing", "installing")), err)
    daemon.goto(space, url + "?after")
    check("A06 what was running goes on, with its version and its page",
          os.readlink(f"/proc/{daemon.process.pid}/exe") == executable and pathlib.Path(executable).is_file()
          and daemon.status(space)["title"] == "Page of the test", executable)
    daemon.shutdown()
    terminate(daemon.process)
    check("A06 after restarting it is the new one", version_of(world, nautaz) == world.v_new)
    check("A08 and opens pages with its own Chromium", world.opens_page(nautaz, url, "after") == "Page of the test")
    listed = world.run(nautaz, "engines", "list")[1]["result"]
    check("A08 the runtime is stored once", len(list((app / "engines/components").glob("runtime-*"))) == 1, listed)
    status, answer, _ = world.run(nautaz, "update", "check")
    check("A01 nothing newer: exit 0", status == 0 and answer["result"]["available"] is False, answer)

    # --- going back ------------------------------------------------------------------------
    status, answer, _ = world.run(nautaz, "update", "rollback")
    check("A10 rollback returns to the previous version", status == 0 and version_of(world, nautaz) == world.v_old, answer)
    check("A10 with its Chromium", world.opens_page(nautaz, url, "back") == "Page of the test")
    status, answer, _ = world.run(nautaz, "update", "check")
    check("A10 the version left is marked as skipped", status == 100 and answer["result"]["skipped"] is True, answer)
    daemon = world.serve(nautaz, "skipped", "--headless")
    announced(daemon)
    check("A05 a skipped version is not announced on stderr", "is available" not in daemon.stderr_path.read_text())
    daemon.shutdown()
    terminate(daemon.process)
    status, answer, err = world.run(nautaz, "update", "install", "--yes")
    check("A10 and it can still be installed on request", status == 0 and version_of(world, nautaz) == world.v_new, (answer, err[-600:]))
    remove(snapshot)


def base(world, url):
    world.publish(world.v_new)
    world.run(world.packages / "bin/nautaz", "update", "setup", "--yes")
    nautaz = world.home / ".local/bin/nautaz"
    world.shelf.requests.clear()
    status, answer, err = world.run(nautaz, "update", "install", "--yes")
    world.check("A08 a light copy without an engine only downloads the base", status == 0
                and answer["result"]["engine"] is None and version_of(world, nautaz) == world.v_new
                and world.shelf.downloaded() == [world.one(world.new, "nautaz-base-*").name], (answer, err[-600:]))
    world.check("A10 rollback", world.run(nautaz, "update", "rollback")[0] == 0 and version_of(world, nautaz) == world.v_old)


def full(world, url):
    world.publish(world.v_new)
    status, answer, _ = world.run(world.full(world.old) / "bin/nautaz", "update", "setup", "--yes")
    nautaz = world.home / ".local/bin/nautaz"
    world.shelf.requests.clear()
    world.check("A07 setup of the full package", status == 0 and version_of(world, nautaz) == world.v_old, answer)
    # Here and not with the light copy: in the namespace of the small disk the folders of root have
    # no known owner, and the engine store refuses them.
    before = tree(world.home / ".local/share/nautaz")
    wrap = [sys.executable, "-B", __file__, "--small-disk", world.home / ".cache/nautaz/updates"]
    status, answer, err = world.run(nautaz, "update", "install", "--yes", wrap=wrap)
    world.check("A09 without space: said before the first byte", code(answer) == "UPDATE_DISK_FULL"
                and tree(world.home / ".local/share/nautaz") == before and world.shelf.downloaded() == [], (answer, err))
    status, answer, err = world.run(nautaz, "update", "install", "--yes", NAUTAZ_TEST_UPDATE_CUT="installing")
    world.check("A08 a cut before the switch leaves the old version", version_of(world, nautaz) == world.v_old)
    world.shelf.requests.clear()
    status, answer, err = world.run(nautaz, "update", "install", "--yes")
    world.check("A07 the managed full package updates to the full one", status == 0 and version_of(world, nautaz) == world.v_new
                and world.shelf.downloaded() == [], (answer, err[-600:]))
    world.check("A07 and opens a page", world.opens_page(nautaz, url, "full") == "Page of the test")
    world.check("A10 rollback", world.run(nautaz, "update", "rollback")[0] == 0 and version_of(world, nautaz) == world.v_old)


def appimage(world, url):
    world.publish(world.v_new)
    folder = world.home / "Apps"
    folder.mkdir()
    image = folder / "My Nautaz.AppImage"
    image.write_bytes(appimage_script(world.full(world.old)))
    world.full(world.new)
    image.chmod(0o755)
    found = world.run(image, "update", "check")[1]["result"]
    world.check("A07 an AppImage is recognised", found["copy"] == {"kind": "appimage", "variant": "full"}, found)
    before = image.read_bytes()
    status, _, _ = world.run(image, "update", "install", "--yes", NAUTAZ_TEST_UPDATE_CUT="installing")
    world.check("A08 a cut leaves the file as it was", image.read_bytes() == before and version_of(world, image) == world.v_old)
    status, answer, err = world.run(image, "update", "install", "--yes")
    world.check("A07 the file is tested and replaced under its name", status == 0 and version_of(world, image) == world.v_new, (answer, err[-600:]))
    world.check("A10 rollback", world.run(image, "update", "rollback")[0] == 0 and version_of(world, image) == world.v_old)
    folder.chmod(0o500)
    answer = world.run(image, "update", "install", "--yes")[1]
    folder.chmod(0o755)
    world.check("A07 in a folder of another user", code(answer) == "UPDATE_NO_PERMISSION", answer)


def small_disk(folder, command):
    """Runs `command` with a tiny disk mounted at `folder`, seen by nobody else."""
    libc = ctypes.CDLL(None, use_errno=True)
    uid, gid = os.getuid(), os.getgid()
    assert libc.unshare(0x10000000 | 0x00020000) == 0, os.strerror(ctypes.get_errno())  # NEWUSER | NEWNS
    pathlib.Path("/proc/self/setgroups").write_text("deny")
    pathlib.Path("/proc/self/uid_map").write_text(f"{uid} {uid} 1")
    pathlib.Path("/proc/self/gid_map").write_text(f"{gid} {gid} 1")
    pathlib.Path(folder).mkdir(parents=True, exist_ok=True)
    options = f"size=8m,mode=700,uid={uid}".encode()
    assert libc.mount(b"none", os.fsencode(folder), b"tmpfs", 0, options) == 0, os.strerror(ctypes.get_errno())
    os.execv(command[0], command)


PARTS = {"light": light, "base": base, "full": full, "appimage": appimage}


def main():
    if sys.argv[1:2] == ["--small-disk"]:
        small_disk(sys.argv[2], sys.argv[3:])
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("old", type=pathlib.Path)
    parser.add_argument("new", type=pathlib.Path)
    parser.add_argument("--only", default=",".join(PARTS))
    options = parser.parse_args()
    work = pathlib.Path(tempfile.mkdtemp(prefix="nautaz-e2e-updates-"))
    results, world = Results("S3-updates-059"), None
    try:
        world = World(options, work, results)
        page = Fixture({"/": PAGE}).base + "/"
        for name in options.only.split(","):
            world.fresh_home()
            started = time.monotonic()
            PARTS[name](world, page)
            print(f"-- {name}: {time.monotonic() - started:.0f} s", flush=True)
    except Exception as error:  # noqa: BLE001 - recorded as a FAIL, never hidden
        import traceback

        traceback.print_exc()
        results.check(f"script completed ({type(error).__name__})", False, str(error))
    finally:
        for process in world.processes if world else []:
            terminate(process)
        remove(work)
    return 1 if results.summary()["FAIL"] else 0


if __name__ == "__main__":
    sys.exit(main())
