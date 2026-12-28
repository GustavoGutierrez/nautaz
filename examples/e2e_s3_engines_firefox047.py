#!/usr/bin/env python3
"""Spec 047 E2E, phase 2: the light Nautaz downloads, installs, updates and removes Firefox.

OLD and NEW are folders with the packages of two versions, built in debug (only a debug build
accepts the certificate authority, key and address of this test) with
`scripts/package_linux_engines.py --firefox-archive FILE`. FILE is Mozilla's own archive, the one
of packaging/engines/firefox.json: a local HTTPS server stands for Mozilla's here.

    env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s3_engines_firefox047.py OLD NEW \\
        --firefox-archive firefox-<V>.tar.xz [--only install,local,update,both]

Parts: install (from the signed release, attacks, page, use, default, removal), local (--from:
hashes, signatures, cuts, rollback), update (a copy with only Firefox), both (with Chromium).
With one folder (OLD alone) the parts that need two versions are left out and said as a GAP.
"""
import argparse
import base64
import json
import os
import pathlib
import resource
import shutil
import signal
import subprocess
import sys
import tarfile
import tempfile
import time

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path[:0] = [str(ROOT / "examples"), str(ROOT / "scripts")]
import firefox_pin  # noqa: E402
from e2e_s3_updates059 import code  # noqa: E402
from gate_common import Fixture, Results, terminate, wait_until  # noqa: E402
from updates_common import Publisher, Shelf, certificates, clean_env, remove, unpack  # noqa: E402
from e2e_s3_no_engine057 import NoEngineDaemon  # noqa: E402

PAGE = "<!doctype html><title>Page of the test</title><h1>Pages open</h1>" \
       "<p id=ua></p><script>document.getElementById('ua').textContent=navigator.userAgent</script>"


class World:
    def __init__(self, options, work, results):
        self.work, self.root, self.check = work, work, results.check
        self.home, self.processes, self.offline = work / "home", [], False
        self.archive, self.pin = options.firefox_archive.resolve(), firefox_pin.load()
        firefox_pin.check(self.archive, self.pin)
        (work / "sockets").mkdir(mode=0o700)
        old = options.old.resolve()
        base, = old.glob("nautaz-base-*.tar.gz")
        self.unpacked = unpack(base, work / "light") / "bin/nautaz"
        self.ca, self.shelf = certificates(work), Shelf(work)
        self.publisher = Publisher(work, self.unpacked)
        self.releases = {}
        for packages in filter(None, (old, options.new and options.new.resolve())):
            version, folder = self.publisher.prepare(packages)
            self.shelf.files |= {path.name: path for path in folder.iterdir()}
            self.releases[version] = folder
        self.shelf.files[self.pin["file"]] = self.archive
        self.v_old, self.v_new = [*self.releases, None][:2]
        self.signed = {version: self.publisher.sign(self.shelf, version, folder)
                       for version, folder in self.releases.items()}
        self.nautaz = self.home / ".local/bin/nautaz"
        self.engines = self.home / ".local/share/nautaz/engines"

    def fresh_home(self):
        remove(self.home)
        for name in ("run", "tmp"):
            (self.home / name).mkdir(parents=True, mode=0o700)
        self.shelf.release = self.signed[self.v_old]
        status, answer, _ = self.run("update", "setup", "--yes", binary=self.unpacked)
        assert status == 0, answer

    def env(self, **extra):
        published = {} if self.offline else self.publisher.env(self.shelf, self.ca)
        return clean_env(self.home, **published, **extra)

    def run(self, *args, binary=None, **extra):
        done = subprocess.run([str(binary or self.nautaz), *map(str, args)], capture_output=True, text=True,
                              timeout=300, stdin=subprocess.DEVNULL, env=self.env(**extra))
        lines = done.stdout.strip().splitlines()
        return done.returncode, json.loads(lines[-1]) if lines else {}, done.stderr

    def refused(self, label, expected, *args, **extra):
        status, answer, err = self.run(*args, **extra)
        return self.check(f"{label}: {expected}", status == 1 and code(answer) == expected, [status, answer, err[-300:]])

    def serve(self, name, *args, **extra):
        self.binary = self.nautaz
        daemon = NoEngineDaemon(self, self.env(NAUTAZ_NO_UPDATE_CHECK="1", **extra), name, "--headless", *args)
        assert daemon.ready(20), daemon.stderr_path.read_text()
        return daemon

    def stop(self, daemon):
        daemon.shutdown()
        terminate(daemon.process)

    def builds(self, engine="firefox"):
        return [build for build in self.run("engines", "list")[1]["result"]["engines"] if build["engine"] == engine]

    def active(self, engine="firefox"):
        return next((build["buildId"] for build in self.builds(engine) if build["active"]), None)

    def firefoxes(self):
        """pid -> executable of every Firefox and executor of this session."""
        found = {}
        for proc in pathlib.Path("/proc").iterdir():
            try:
                if proc.name.isdigit() and str(self.work).encode() in (proc / "environ").read_bytes():
                    exe = os.readlink(proc / "exe")
                    if "firefox" in pathlib.Path(exe).name:
                        found[int(proc.name)] = exe
            except OSError:
                continue
        return found

    def nothing_left(self, label):
        self.check(f"{label}: no Firefox process is left", wait_until(lambda: not self.firefoxes(), 15) is not None
                   and not self.firefoxes(), self.firefoxes())

    def page(self, url, label, *args, engine="firefox", params=None, build=None):
        """Opens a page with the installed engine and says which one it was."""
        running = version(self)
        daemon = self.serve(label.replace(" ", "-"), *args)
        try:
            space = daemon.call("space.create", params or {})["space"]
            daemon.call("navigate", {"space": space, "url": url})
            daemon.call("wait", {"space": space, "condition": {"kind": "text", "text": "Pages open"}, "timeoutMs": 15000})
            text, status = daemon.call("text", {"space": space})["text"], daemon.status(space)
            files = {exe for exe in self.firefoxes().values()}
            good = status["engine"] == engine and ("Firefox/" in text) == (engine == "firefox")
            if engine == "firefox":
                good = good and files and all(exe.startswith(str(self.engines)) for exe in files) \
                    and (status["engineBuild"] == build if build else f"-nautaz{running}-" in status["engineBuild"])
            self.check(f"{label}: a real page opens with the installed {engine}", good, [status, text, files])
        finally:
            self.stop(daemon)
        self.nothing_left(label)

    def staging(self):
        folder = self.engines / ".staging"
        return list(folder.iterdir()) if folder.exists() else []

    def components(self):
        folder = self.engines / "components"
        return sorted(path.name for path in folder.iterdir()) if folder.exists() else []


def version(world):
    return world.run("update", "status")[1]["result"]["version"]


def install(world, url):
    check, shelf, pin = world.check, world.shelf, world.pin
    name = pin["file"]
    status, answer, err = world.run("engines", "install", "firefox")
    question = answer["error"]["message"]
    check("M15 it waits for the person and says version, server, sizes, licence and trademark",
          code(answer) == "CONFIRMATION_REQUIRED" and shelf.downloaded() == []
          and all(part in question for part in (f"Firefox {pin['version']}", "localhost", " MB", "MPL/2.0",
                                                "trademark of the Mozilla Foundation")), answer)
    print(f"   {question}")
    world.refused("M08 an engine Nautaz has no package of", "UPDATE_FILE_MISSING", "engines", "install", "webkit", "--yes")

    # --- attacks: nothing is installed -----------------------------------------------------
    adapter = f"nautaz-engine-firefox-adapter-{world.v_old}-linux-x86_64.tar.gz"
    descriptor = f"nautaz-engine-firefox-{world.v_old}-linux-x86_64.signed.json"

    def attack(label, expected):
        remove(world.home / ".cache/nautaz/updates")  # What is already verified is not asked again.
        world.refused(label, expected, "engines", "install", "firefox", "--yes")

    for file in (name, adapter, descriptor):
        shelf.altered = file
        attack(f"M09 {file} altered on the server", "ARTIFACT_HASH_MISMATCH")
    shelf.altered = None
    other = world.publisher.make_key("stranger")
    folder, good = world.releases[world.v_old], shelf.release
    shelf.release = world.publisher.sign(shelf, world.v_old, folder, key=other)
    attack("M08 a release signed by a stranger", "UNKNOWN_KEY")

    def elsewhere(document):
        document["engines"][1]["components"][0]["url"] = f"https://example.org/pub/firefox/releases/{name}"

    shelf.release = world.publisher.sign(shelf, world.v_old, folder, change=elsewhere)
    attack("A09 a signed address on another server", "UPDATE_ORIGIN")
    shelf.release = good
    shelf.redirect = f"http://localhost:{shelf.server.server_port}"
    attack("A09 a redirect without TLS", "UPDATE_ORIGIN")
    shelf.redirect = None
    remove(world.home / ".cache/nautaz/updates")
    check("M09 after every refusal nothing is installed", world.builds() == [] and not world.staging(), world.components())

    # --- the person ------------------------------------------------------------------------
    shelf.requests.clear()
    started = time.monotonic()
    status, answer, err = world.run("engines", "install", "firefox", "--yes")
    seconds, memory = time.monotonic() - started, resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss // 1024
    if not check(f"M15 `engines install firefox --yes` installs it ({seconds:.1f} s; at most {memory} MB in one process)",
                 status == 0 and answer["result"]["outcome"] == "installed", [answer, err[-900:]]):
        return
    check("M09 progress on stderr, with its health check", all(step in err for step in ("downloading: ", "extracting", "testing")), err)
    asked = set(shelf.downloaded())
    check("M15 only Firefox and its adapter are asked for", asked <= {name, adapter, descriptor}, asked)
    check("A09 the downloads are gone", not any((world.home / ".cache/nautaz/updates").glob("*/*")))
    world.nothing_left("the health check")
    build, = world.builds()
    check("M16 its own version, headless only, and a build of this Nautaz", build["version"] == pin["version"]
          and build["modes"] == ["headless"] and build["state"] == "ready" and f"nautaz{world.v_old}" in build["buildId"], build)
    runtime = next((world.engines / "components").glob("runtime-*"))
    original = {member.name: member for member in tarfile.open(world.archive) if member.isreg()}
    installed = {str(path.relative_to(runtime)): path for path in runtime.rglob("*") if path.is_file()}
    check(f"M16 the {len(original)} files of Mozilla are there, unmodified",
          set(original) <= set(installed) and all(installed[path].stat().st_size == member.size and
          bool(installed[path].stat().st_mode & 0o100) == bool(member.mode & 0o100) for path, member in original.items()),
          sorted(set(installed) ^ set(original)))
    status, answer, _ = world.run("engines", "install", "firefox", "--yes")
    check("M09 again: already installed", status == 0 and answer["result"]["outcome"] == "alreadyInstalled", answer)

    # --- choosing it -----------------------------------------------------------------------
    world.page(url, "asked for", params={"engine": "firefox"})
    world.page(url, "service default", "--engine", "firefox")
    daemon = world.serve("nobody-chose")
    error = daemon.call("space.create", {}, ok=False)
    check("M03 without a choice Firefox is not taken for Chromium", error["code"] == "ENGINE_NOT_SELECTED", error)
    error = daemon.call("space.create", {"engine": "chromium"}, ok=False)
    check("M03 Chromium's error suggests installing Chromium", error["code"] == "ENGINE_NOT_INSTALLED"
          and error["suggestedCommand"] == "nautaz engines install chromium", error)
    world.stop(daemon)
    status, _, err = world.run("serve", "--headless", "--require-engine", "firefox", "--engine", "chromium")
    check("M03 a default that is missing stops the start", status == 1 and "nautaz engines install chromium" in err, err)
    status, answer, _ = world.run("engines", "default", "firefox")
    check("M12 `default firefox` is for headless and says it leaves the window alone", status == 0
          and answer["result"]["unchanged"] == ["desktop"], answer)
    world.refused("M12 it is never the engine of the window", "ENGINE_MODE_UNSUPPORTED", "engines", "default", "firefox", "--mode", "desktop")
    world.page(url, "saved default")
    status, answer, _ = world.run("engines", "path", "firefox")
    check("M15 `path firefox`", status == 0 and str(world.engines) in json.dumps(answer), answer)

    # --- in use ----------------------------------------------------------------------------
    daemon = world.serve("in-use")
    space = daemon.call("space.create", {"engine": "firefox"})["space"]
    daemon.call("navigate", {"space": space, "url": url})
    world.refused("M12 while a space uses it", "ENGINE_IN_USE", "engines", "remove", "firefox", "--yes")
    daemon.call("wait", {"space": space, "condition": {"kind": "text", "text": "Pages open"}, "timeoutMs": 15000})
    daemon.call("space.close", {"space": space})
    check("M12 closing the space frees it", wait_until(lambda: not world.builds()[0]["inUse"], 10) is not None)

    # --- tampered and repaired -------------------------------------------------------------
    status, answer, _ = world.run("engines", "verify", "firefox")
    check("M12 verify: every file as signed", status == 0, answer)
    library = runtime / "firefox/libxul.so"
    library.chmod(0o600)
    with open(library, "r+b") as handle:
        handle.seek(1_000_000)
        byte = handle.read(1)
        handle.seek(-1, 1)
        handle.write(bytes([byte[0] ^ 1]))
    status, answer, _ = world.run("engines", "verify", "firefox")
    check("M12 verify finds one changed bit in libxul.so", status == 1 and "libxul.so" in answer["error"]["message"], answer)
    status, answer, err = world.run("engines", "install", "firefox", "--yes")
    check("M12 installing it again repairs it", status == 0 and world.run("engines", "verify", "firefox")[0] == 0, (answer, err[-500:]))

    # --- removal ---------------------------------------------------------------------------
    status, answer, _ = world.run("engines", "remove", "firefox", "--yes")
    check("M12 remove frees its folders and the default", status == 0 and world.builds() == [] and world.components() == []
          and world.run("engines", "list")[1]["result"]["defaults"]["headless"] is None, (answer, world.components()))
    error = daemon.call("space.create", {"engine": "firefox"}, ok=False)
    check("M03 then the error suggests installing Firefox, not Chromium", error["code"] == "ENGINE_NOT_INSTALLED"
          and error["suggestedCommand"] == "nautaz engines install firefox" and "Chromium" not in error["message"], error)
    world.stop(daemon)


def local(world, url):
    """Nothing of the test server here, so a release build passes it too."""
    check, world.offline = world.check, True
    source = world.releases[world.v_old]
    signed, = source.glob("nautaz-engine-firefox-*.signed.json")
    adapter, = source.glob("nautaz-engine-firefox-adapter-*.tar.gz")
    payload = json.loads(base64.b64decode(json.loads(signed.read_text())["payload"]))
    key = f"{world.publisher.key}.pub.json"

    def package(name, archive=None, runtime=True, **changes):
        folder = world.work / f"local-{name}"
        folder.mkdir()
        (folder / adapter.name).symlink_to(adapter.resolve())
        if runtime:
            (folder / world.pin["file"]).symlink_to(archive or world.archive)
        (folder / "engine.json").write_text(json.dumps({**payload, **changes}))
        world.publisher.nautaz("engines", "sign", folder / "engine.json", "--key", f"{world.publisher.key}.key.json",
                               "--out", folder / "engine.signed.json")
        return folder / "engine.signed.json"

    def args(file, key=key):
        return ["engines", "install", "--from", file, "--pubkey", key, "--yes"]

    first = package("first")
    stranger = f"{world.publisher.make_key('someone')}.pub.json"
    world.refused("M08 --from with another key", "ENGINE_SIGNATURE_INVALID", *args(first, stranger))
    world.refused("M08 --from without a key: only the release key counts", "ENGINE_SIGNATURE_INVALID", "engines", "install", "--from", first, "--yes")
    status, _, err = world.run(*args(world.archive))
    check("M08 Mozilla's archive instead of the descriptor is a usage error", status == 2 and ".signed.json" in err, err)
    status, answer, _ = world.run(*args(first)[:-1])
    check("M15 --from also asks, with the licence and the trademark", code(answer) == "CONFIRMATION_REQUIRED"
          and "MPL/2.0" in answer["error"]["message"] and "trademark" in answer["error"]["message"], answer)
    changed, short = world.work / "changed.tar.xz", world.work / "short.tar.xz"
    shutil.copyfile(world.archive, changed)
    with open(changed, "r+b") as handle:
        handle.seek(40_000_000)
        byte = handle.read(1)
        handle.seek(-1, 1)
        handle.write(bytes([byte[0] ^ 1]))
    with open(world.archive, "rb") as whole:
        short.write_bytes(whole.read(10_000_000))
    for name, file in (("one changed bit", changed), ("cut short", short)):
        world.refused(f"M09 Mozilla's archive with {name}", "ENGINE_HASH_MISMATCH", *args(package(name.split()[1], file)))
    world.refused("E08 without Mozilla's archive next to it", "ENGINE_RUNTIME_MISSING", *args(package("alone", runtime=False)))
    world.refused("E05 the package of another Nautaz", "ENGINE_VERSION_MISMATCH", *args(package("other", nautazVersion="0.9.0")))
    wrong = package("greeting", engineBuild="20200101000000")
    world.refused("M09 a browser that is not the signed build fails its health check", "ENGINE_HEALTHCHECK_FAILED", *args(wrong))
    check("M09 nothing is installed or left over", world.builds() == [] and not world.staging() and world.components() == [], world.components())

    def cut(when):
        process = subprocess.Popen([str(world.nautaz), *map(str, args(first))], stdout=subprocess.DEVNULL,
                                   stderr=subprocess.PIPE, text=True, env=world.env())
        for line in process.stderr:
            if when in line:
                break
        time.sleep(0.6)
        busy = world.staging()
        process.kill()
        process.wait()
        process.stderr.close()
        check(f"M09 killed while {when}: nothing is active", busy and world.builds() == [], world.builds())
        world.nothing_left(f"killed while {when}")

    cut("extracting")
    cut("testing")
    status, answer, err = world.run(*args(first))
    check("M09 the next attempt installs it and sweeps what was left", status == 0 and not world.staging()
          and len(world.components()) == 2, (answer, err[-600:], world.components()))
    build = world.active()
    status, answer, err = world.run(*args(package("second", buildId="second")))
    check("E08 another build next to it reuses every file", status == 0 and world.active() == "second"
          and all(part["reused"] for part in answer["result"]["components"]), answer)
    world.page(url, "the second build", "--engine", "firefox", build="second")
    status, answer, _ = world.run("engines", "rollback", "firefox", "--yes")
    check("E08 rollback firefox", status == 0 and world.active() == build, answer)
    world.page(url, "after rollback", "--engine", "firefox", build=build)


def update(world, url):
    check, shelf = world.check, world.shelf
    status, answer, err = world.run("engines", "install", "firefox", "--yes")
    assert status == 0, (answer, err[-600:])
    world.run("engines", "default", "firefox")
    shelf.release = world.signed[world.v_new]
    status, answer, _ = world.run("update", "check")
    found = answer["result"]
    check("A08 only Firefox: its adapter is announced and Mozilla's files are reused", status == 100 and found["engine"] is None
          and [(e["name"], e["download"], e["reused"]) for e in found["engines"]] == [("firefox", ["adapter"], ["runtime"])], found)
    status, answer, _ = world.run("update", "install")
    check("A04 and the question says so", "Firefox (adapter)" in answer["error"]["message"], answer)
    snapshot = world.work / "snapshot"
    subprocess.run(["cp", "-al", world.home, snapshot], check=True)
    for cut in ("engine", "installing"):
        status, _, _ = world.run("update", "install", "--yes", NAUTAZ_TEST_UPDATE_CUT=cut)
        check(f"A08 killed while {cut}: the old Nautaz stays", status == -signal.SIGKILL and version(world) == world.v_old)
        world.page(url, f"after the cut in {cut}")
    # A cut leaves the new pair installed next to the old one: start again without it.
    remove(world.home)
    snapshot.rename(world.home)
    shelf.requests.clear()
    status, answer, err = world.run("update", "install", "--yes")
    names = [name for name in shelf.downloaded()]
    check("A08 the update downloads the base and Firefox's adapter, nothing of Mozilla nor Chromium", status == 0
          and answer["result"]["engines"] == {"firefox": world.pin["version"]} and len(names) == 3
          and world.pin["file"] not in names and not [name for name in names if "chromium" in name], (answer, names, err[-600:]))
    check("A08 the runtime is stored once", len([c for c in world.components() if c.startswith("runtime-")]) == 1, world.components())
    world.page(url, "the new version")
    status, answer, _ = world.run("update", "rollback")
    check("A10 rollback", status == 0 and version(world) == world.v_old, answer)
    world.page(url, "the version before")


def both(world, url):
    check, shelf = world.check, world.shelf
    shelf.requests.clear()
    status, answer, err = world.run("engines", "install", "chromium", "firefox", "--yes")
    results = answer.get("result", {}).get("engines", [])
    check("M15 two engines in one order, each with its result", status == 0 and [r["engine"] for r in results] == ["chromium", "firefox"]
          and all(r["ok"] for r in results), (answer, err[-600:]))
    status, answer, _ = world.run("engines", "install", "webkit", "firefox", "--yes")
    results = answer["result"]["engines"]
    check("M15 one that fails does not stop the other", status == 1 and [r["ok"] for r in results] == [False, True], answer)
    daemon = world.serve("both")
    spaces = {name: daemon.call("space.create", {"engine": name} if name == "firefox" else {})["space"] for name in ("firefox", "chromium")}
    check("M02 Chromium is still the one nobody asks for", daemon.status(spaces["chromium"])["engine"] == "chromium")
    world.stop(daemon)
    shelf.release = world.signed[world.v_new]
    shelf.requests.clear()
    started = time.monotonic()
    status, answer, err = world.run("update", "install", "--yes")
    names = shelf.downloaded()
    check(f"A08 the update takes both, only their adapters ({time.monotonic() - started:.0f} s)", status == 0
          and set(answer["result"]["engines"]) == {"chromium", "firefox"} and answer["result"]["engine"]
          and not [name for name in names if "runtime" in name or name.endswith(".xz")], (answer, names, err[-600:]))
    world.page(url, "Firefox of the new version", params={"engine": "firefox"})
    world.page(url, "Chromium of the new version", engine="chromium")
    status, answer, _ = world.run("engines", "remove", "firefox", "--yes")
    check("M12 removing Firefox leaves Chromium", status == 0 and world.active("chromium") and not world.builds(), answer)
    world.page(url, "Chromium alone", engine="chromium")
    full = next(iter(sorted(path for path in world.releases[world.v_old].glob("nautaz-[0-9]*-linux-x86_64.tar.gz"))))
    bundle = unpack(full, world.work / "full")
    status, answer, _ = world.run("engines", "install", "firefox", "--yes", binary=bundle / "bin/nautaz")
    check("M15 the full package says it cannot and which one can", code(answer) == "ENGINE_PLATFORM_UNSUPPORTED"
          and "nautaz-base" in answer["error"]["message"], answer)


PARTS = {"install": install, "local": local, "update": update, "both": both}


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("old", type=pathlib.Path)
    parser.add_argument("new", type=pathlib.Path, nargs="?")
    parser.add_argument("--firefox-archive", type=pathlib.Path, required=True)
    parser.add_argument("--only", default=",".join(PARTS))
    options = parser.parse_args()
    work = pathlib.Path(tempfile.mkdtemp(prefix="nautaz-e2e-firefox-"))
    results, world = Results("S3-engines-firefox-047"), None
    try:
        world = World(options, work, results)
        page = Fixture({"/": PAGE}).base + "/"
        for name in options.only.split(","):
            if name in ("update", "both") and not options.new:
                results.gap(f"{name}: needs the packages of a later version")
                continue
            world.offline = False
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
