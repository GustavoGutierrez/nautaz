#!/usr/bin/env python3
"""Specs 055/056 E2E: the base package and Chromium apart, as a runtime and an adapter.

Needs the folder `scripts/package_linux_engines.py` wrote. Signs the descriptor with keys made
for this run, and works in a private HOME with no DISPLAY, WAYLAND_DISPLAY or session bus.
Covers E02/E05 (hand-off, versions), E13 (folder), M08/M09 (signature, hashes, hostile and
interrupted installs), E08 (updating only the adapter, rollback), M12 (default, use, removal)
and M18.

    python3 scripts/package_linux_engines.py --out-dir DIR
    env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s3_engines055.py DIR [--next DIR2]

`--next` is the same for a later Nautaz with the same CEF, built with that script from a copy
of the sources whose only change is the version. Without it the real update is a GAP.
`--window --monitor NAME` also opens the Nautaz window for a moment on the existing DISPLAY.
"""
import argparse
import gzip
import hashlib
import io
import json
import os
import pathlib
import shutil
import signal
import subprocess
import sys
import tarfile
import time
import types

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from e2e_s3_no_engine057 import NoEngineDaemon  # noqa: E402
from gate_common import Fixture, Results, Session, terminate, wait_until  # noqa: E402

PAGE = "<!doctype html><title>Split engine</title><h1>Pages open</h1><button>Go</button>"


class Packages:
    """The real engine under any signed descriptor, and variants of its components."""

    def __init__(self, folder, work, nautaz):
        self.work, self.nautaz = work, nautaz
        self.descriptor = read_descriptor(folder)
        self.archives = {part["role"]: folder / part["archive"]["file"] for part in self.descriptor["components"]}
        self.key = self.make_key("good")

    def make_key(self, name):
        prefix = self.work / name
        code, reply, err = self.nautaz("update", "keygen", "--out", str(prefix))
        assert code == 0, err
        return prefix

    def make(self, name, archives=None, components=None, **changes):
        """A folder with a signed descriptor and those archives next to it, as a user has it."""
        folder = self.work / name
        folder.mkdir()
        descriptor = {**self.descriptor, **changes}
        parts = {part["role"]: part for part in self.descriptor["components"]} | (components or {})
        descriptor["components"] = list(parts.values())
        for role, archive in (self.archives if archives is None else archives).items():
            (folder / parts[role]["archive"]["file"]).symlink_to(archive)
        plain, signed = folder / "engine.json", folder / "engine.signed.json"
        plain.write_text(json.dumps(descriptor))
        code, reply, err = self.nautaz("engines", "sign", str(plain), "--key", f"{self.key}.key.json", "--out", str(signed))
        assert code == 0, (reply, err)
        return signed

    def small(self, name, role, files, extra=()):
        """A tiny component whose archive also has `extra` entries: `(archive, component)`."""
        archive = self.work / f"{name}.tar.gz"
        with tarfile.open(archive, "w:gz") as tar:
            for info, data in [*extra, *((tarfile.TarInfo(path), data) for path, data in files.items())]:
                info.size = len(data)
                tar.addfile(info, io.BytesIO(data))
        return archive, component(role, archive, [
            {"path": path, "size": len(data), "sha256": hashlib.sha256(data).hexdigest(), "executable": path.startswith("bin/")}
            for path, data in files.items()], ["LICENSE"])

    def other_runtime(self):
        """The real runtime plus one file: same version, trusted signature, other content."""
        original = next(part for part in self.descriptor["components"] if part["role"] == "runtime")
        archive, note = self.work / "other-runtime.tar.gz", b"another build of the same CEF"
        with gzip.open(archive, "wb", compresslevel=1) as out, tarfile.open(fileobj=out, mode="w|") as tar, \
                tarfile.open(self.archives["runtime"], "r|gz") as source:
            for info in source:
                tar.addfile(info, source.extractfile(info))
            info = tarfile.TarInfo("share/NOTE")
            info.size = len(note)
            tar.addfile(info, io.BytesIO(note))
        added = {"path": "share/NOTE", "size": len(note), "sha256": hashlib.sha256(note).hexdigest()}
        return archive, component("runtime", archive, [*original["files"], added], original["licenses"])


def read_descriptor(folder):
    found = list(folder.glob("nautaz-engine-chromium-*.engine.json"))
    if len(found) != 1:
        raise SystemExit(f"expected one engine descriptor in {folder}")
    return json.loads(found[0].read_text())


def component(role, archive, files, licenses):
    lines = (f"{item['path']}\0{item['size']}\0{item['sha256']}\0{'x' if item.get('executable') else '-'}\n"
             for item in sorted(files, key=lambda item: item["path"].encode()))
    with open(archive, "rb") as handle:
        digest = hashlib.sha256()
        while block := handle.read(1 << 20):
            digest.update(block)
    return {"role": role, "contentSha256": hashlib.sha256("".join(lines).encode()).hexdigest(),
            "archive": {"file": archive.name, "size": archive.stat().st_size, "sha256": digest.hexdigest()},
            "files": files, "licenses": licenses}


def component_id(part):
    return f"{part['role']}-{part['contentSha256'][:32]}"


def stamps(folder):
    """What changes if any file is written, replaced or relinked."""
    found = {}
    for path in [folder, *folder.rglob("*")]:
        info = path.lstat()
        found[str(path)] = (info.st_ino, info.st_mtime_ns, info.st_ctime_ns)
    return found


def link(name, target):
    info = tarfile.TarInfo(name)
    info.type, info.linkname = tarfile.SYMTYPE, target
    return info, b""


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("packages", type=pathlib.Path)
    parser.add_argument("--next", type=pathlib.Path, help="packages of a later Nautaz with the same CEF")
    parser.add_argument("--window", action="store_true")
    parser.add_argument("--monitor")
    parser.add_argument("--keep", action="store_true")
    args = parser.parse_args()
    packages = args.packages.resolve()
    unpacked = pathlib.Path(f"/tmp/nautaz-base-{os.getpid()}")
    unpacked.mkdir(mode=0o700)
    results, session = Results("engines055"), None
    try:
        bundle = unpack_base(packages, unpacked / "base")
        args.next_base = args.next and unpack_base(args.next.resolve(), unpacked / "next")
        session = Session(bundle / "bin/nautaz", "engines055")
        body(session, results, packages, bundle, args)
    except Exception as error:  # noqa: BLE001 - recorded as a FAIL, never hidden
        import traceback

        traceback.print_exc()
        results.check(f"script completed without exception ({type(error).__name__})", False, str(error))
    finally:
        if session:
            for process in session.processes:
                terminate(process)
            # Installed engines are read-only folders.
            subprocess.run(["chmod", "-R", "u+w", session.root], check=False)
            session.cleanup(keep=args.keep)
        shutil.rmtree(unpacked, ignore_errors=True)
    sys.exit(1 if results.summary()["FAIL"] else 0)


def unpack_base(packages, target):
    base = list(packages.glob("nautaz-base-*-linux-x86_64.tar.gz"))
    if len(base) != 1:
        raise SystemExit(f"expected one base package in {packages}")
    target.mkdir()
    subprocess.run(["tar", "-xzf", base[0], "-C", target], check=True)
    return next(target.iterdir())


def body(session, results, folder, bundle, args):
    check = results.check
    binary, home = str(session.binary), session.root / "home"
    (session.root / "run").mkdir(mode=0o700)
    # No DBUS, no display, nothing of the user's: only what is listed.
    env = {"PATH": os.environ["PATH"], "NAUTAZ_NO_UPDATE_CHECK": "1",
           "LANG": "C.UTF-8", "HOME": str(home), "TMPDIR": str(session.root / "tmp"),
           "XDG_RUNTIME_DIR": str(session.root / "run"), "LD_LIBRARY_PATH": "/user/libs:/more"}
    engines = home / ".local/share/nautaz/engines"

    def nautaz(*argv, timeout=120, program=binary, **extra):
        done = subprocess.run([program, *argv], capture_output=True, text=True, timeout=timeout,
                              stdin=subprocess.DEVNULL, env={**env, **extra})
        lines = done.stdout.strip().splitlines()
        reply = json.loads(lines[0]) if len(lines) == 1 and lines[0].startswith("{") else done.stdout
        return done.returncode, reply, done.stderr

    def refused(label, code, *argv, **extra):
        status, reply, err = nautaz(*argv, **extra)
        ok = status == 1 and isinstance(reply, dict) and reply["ok"] is False and reply["error"]["code"] == code
        return check(label, ok, [status, reply, err[-300:]])

    def listed():
        return nautaz("engines", "list")[1]["result"]

    def stored(role):
        folder = engines / "components"
        return sorted(path.name for path in folder.iterdir() if path.name.startswith(role)) if folder.exists() else []

    def stale(pids):
        """Temporary folders of the health checks of those processes (outside the engines folder)."""
        return [str(path) for pid in pids for path in pathlib.Path("/tmp").glob(f"nautaz-eh-{pid}-*")]

    def active():
        return next((build["buildId"] for build in listed()["engines"] if build["active"]), None)

    def leftovers():
        staging = engines / ".staging"
        return list(staging.iterdir()) if staging.exists() else []

    # --- base without an engine ------------------------------------------------------------
    elf = subprocess.run(["readelf", "-dW", binary], capture_output=True, text=True).stdout
    names = [str(path.relative_to(bundle)) for path in bundle.rglob("*") if path.is_file()]
    check("E02 the base has no CEF file and no NEEDED/RPATH for it",
          "cef" not in elf.lower() and "RPATH" not in elf and "RUNPATH" not in elf
          and not [name for name in names if "cef" in name.lower() or name.endswith((".pak", ".so"))], names)
    done = subprocess.run([bundle / "bin/nautaz-healthcheck"], env=env, capture_output=True, text=True)
    check("E02 the base's own health check passes", done.returncode == 0, done.stderr)
    empty = listed()
    check("E02 engines list: nothing installed, nothing selected, no folder created",
          empty["engines"] == [] and empty["selected"] == {"headless": None, "desktop": None}
          and empty["dir"] == str(engines) and not engines.exists(), empty)
    daemon = NoEngineDaemon(session, env, "bare")
    check("M18 serve starts with no engine", daemon.ready(10), daemon.stderr_path.read_text())
    error = daemon.call("space.create", {}, ok=False)
    check("M18 the error names the real command",
          error["code"] == "ENGINE_NOT_INSTALLED" and "`nautaz engines install --from <file>`" in error["message"], error)
    daemon.shutdown()
    status, _, err = nautaz("serve", "--headless", "--require-engine", "chromium")
    check("M18 --require-engine without engines fails", status == 1 and "ENGINE_NOT_INSTALLED" in err, err)

    # --- refused packages: nothing changes -------------------------------------------------
    work = session.root / "packages"
    work.mkdir()
    made = Packages(folder, work, nautaz)
    parts = {part["role"]: part for part in made.descriptor["components"]}
    first = made.make("first")
    pub, other = f"{made.key}.pub.json", f"{made.make_key('other')}.pub.json"

    def install_args(signed, key=pub):
        return ["engines", "install", "--from", str(signed), "--pubkey", key, "--yes"]

    refused("M08 a key that did not sign it", "ENGINE_SIGNATURE_INVALID", *install_args(first, other))
    refused("M08 an unsigned descriptor", "ENGINE_SIGNATURE_INVALID", *install_args(first.with_name("engine.json")))
    refused("M08 without a key only the release key inside Nautaz counts", "ENGINE_SIGNATURE_INVALID", *install_args(first)[:4], "--yes")
    status, reply, err = nautaz(*install_args(made.archives["runtime"]))
    check("M08 an archive instead of the signed descriptor is a usage error", status == 2 and ".signed.json" in err, err)
    refused("M10 without a terminal it asks for --yes", "CONFIRMATION_REQUIRED", *install_args(first)[:-1])
    for role, archive in made.archives.items():
        tampered, truncated = work / f"{role}-tampered.tar.gz", work / f"{role}-truncated.tar.gz"
        shutil.copyfile(archive, tampered)
        with open(tampered, "r+b") as handle:
            handle.seek(tampered.stat().st_size // 2)
            byte = handle.read(1)
            handle.seek(-1, 1)
            handle.write(bytes([byte[0] ^ 1]))
        with open(archive, "rb") as source, open(truncated, "wb") as target:
            target.write(source.read(10_000_000))
        for how, file in (("one changed bit", tampered), ("cut short", truncated)):
            signed = made.make(f"{role}-{how.split()[0]}", {**made.archives, role: file})
            refused(f"M09 the {role} archive with {how}", "ENGINE_HASH_MISMATCH", *install_args(signed))
            file.unlink()
    outside = session.root / "escaped"
    library = {"lib/libcef.so": b"x", "LICENSE": b"text"}
    for name, extra in {
        "parent": (tarfile.TarInfo("../../../../../../escaped"), b"x"),
        "absolute": (tarfile.TarInfo(str(outside)), b"x"),
        "symlink": link("lib", str(session.root)),
        "sandbox-link": link("lib/chrome-sandbox", "/bin/true"),
        "unlisted": (tarfile.TarInfo("lib/extra.so"), b"x"),
    }.items():
        archive, part = made.small(f"runtime-{name}", "runtime", library, [extra])
        signed = made.make(name, {**made.archives, "runtime": archive}, {"runtime": part}, buildId=name)
        refused(f"M09 hostile but signed archive: {name}", "ENGINE_PACKAGE_INVALID", *install_args(signed))
    check("M09 nothing was written outside", not outside.exists())
    status, reply, _ = nautaz(*install_args(made.make("old", nautazVersion="0.9.0")))
    message = reply["error"]["message"]
    check("E05 another version: refused naming both",
          reply["error"]["code"] == "ENGINE_VERSION_MISMATCH" and "0.9.0" in message
          and made.descriptor["nautazVersion"] in message, reply)
    status, reply, _ = nautaz(*install_args(made.make("alone", {"adapter": made.archives["adapter"]})))
    check("E08 the adapter alone: refused naming the runtime it needs",
          status == 1 and reply["error"]["code"] == "ENGINE_RUNTIME_MISSING"
          and all(text in reply["error"]["message"] for text in
                  (component_id(parts["runtime"]), parts["runtime"]["archive"]["file"], made.descriptor["version"])), reply)
    check("M09 after every refusal nothing is installed or left over",
          listed()["engines"] == [] and not leftovers() and not stored("runtime") and not stored("adapter"))

    # --- install ---------------------------------------------------------------------------
    started = time.monotonic()
    status, reply, err = nautaz(*install_args(first))
    seconds = time.monotonic() - started
    if not check(f"M09 the real engine installs ({seconds:.1f} s with its health check)",
                 status == 0 and reply["result"]["outcome"] == "installed", [status, reply, err[-600:]]):
        return
    build = pathlib.Path(reply["result"]["dir"])
    runtime, adapter = (engines / "components" / component_id(parts[role]) for role in ("runtime", "adapter"))
    everything = [build, runtime, adapter]
    check("M09 progress goes to stderr", "extracting" in err and "testing" in err, err)
    writable = [str(path) for top in everything for path in [top, *top.rglob("*")] if path.lstat().st_mode & 0o222]
    check("M09 what was installed is read-only", not writable, writable[:5])
    links = [str(path) for path in engines.rglob("*") if path.is_symlink()]
    check("E08 no links are needed between the two folders", not links, links)
    check("E13 path answers the folder", nautaz("engines", "path", "chromium")[1]["result"]["dir"] == str(build))
    status, reply, _ = nautaz("engines", "verify", "--pubkey", pub)
    check("M09 verify: every hash and the signature", status == 0 and reply["result"]["verified"][0]["signature"] is True, reply)
    again = nautaz(*install_args(first))[1]["result"]
    check("M09 installing it again changes nothing", again["outcome"] == "alreadyInstalled", again)

    # --- the base becomes the engine -------------------------------------------------------
    pages = Fixture({"/": PAGE})
    profile = home / "my-profile"
    daemon = NoEngineDaemon(session, env, "split", "--headless", "--require-engine", "chromium", "--profile", str(profile))
    if not check("E02 serve starts with the installed engine", daemon.ready(25), daemon.stderr_path.read_text()):
        return
    proc = pathlib.Path(f"/proc/{daemon.process.pid}")
    check("E02 the same process runs the engine", os.readlink(proc / "exe") == str(adapter / "bin/nautaz"),
          os.readlink(proc / "exe"))
    parent = (proc / "stat").read_text().rsplit(")", 1)[1].split()[1]
    check("E02 no process stays in between", parent == str(os.getpid()), parent)
    own = [str(session.binary), "serve", "--socket", str(daemon.socket_path)]
    argv = (proc / "cmdline").read_bytes().decode().split("\0")
    check("E02 arguments arrive unchanged", argv[1:4] == own[1:4] and argv[4:7] == ["--headless", "--require-engine", "chromium"], argv)
    variables = dict(item.split("=", 1) for item in (proc / "environ").read_bytes().decode().split("\0") if "=" in item)
    check("E02 the user's LD_LIBRARY_PATH follows the engine's",
          variables["LD_LIBRARY_PATH"] == f"{runtime}/lib:/user/libs:/more", variables["LD_LIBRARY_PATH"])
    children = subprocess.run(["ps", "-o", "pid=", "--ppid", str(daemon.process.pid)], capture_output=True, text=True).stdout.split()
    marked = [pid for pid in children if b"NAUTAZ_ENGINE_HANDOFF" in pathlib.Path(f"/proc/{pid}/environ").read_bytes()]
    check("E02 its children do not inherit the hand-off mark", children and not marked, [children, marked])
    def held(pid):
        found = set()
        for fd in pathlib.Path(f"/proc/{pid}/fd").iterdir():
            try:
                found.add(os.readlink(fd))
            except FileNotFoundError:  # Closed meanwhile.
                pass
        return found

    leases = {str(build / "engine.json"), str(runtime), str(adapter)}
    check("M12 it holds its build and both components, and its children none of them",
          leases <= held(daemon.process.pid) and not [pid for pid in children if leases & held(pid)], held(daemon.process.pid))
    capabilities = daemon.call("capabilities")
    check("E02 capabilities: cef, sandbox on", capabilities["engine"] == "cef" and capabilities["display"]["sandbox"] is True,
          capabilities.get("display"))
    space = daemon.create_space()
    daemon.goto(space, pages.base + "/")
    text = daemon.call("text", {"space": space})
    check("E02 a real page opens and its text is read", "Pages open" in json.dumps(text), text)
    renderers = [sandbox(pid, daemon.process.pid) for pid in descendants(daemon.process.pid)
                 if pathlib.Path(f"/proc/{pid}/comm").read_text().startswith("nautaz-r")]
    check("E11 the renderers are sandboxed: seccomp, no capabilities, namespaces of their own",
          renderers and all(item == SANDBOXED for item in renderers), renderers)
    # The adapter as the base runs it: the base itself refuses folders whose owner is not mapped there.
    done = subprocess.run(NO_USER_NAMESPACES + [str(adapter / "bin/nautaz"), "serve", "--headless", "--socket",
                                                str(session.root / "sockets/ns.sock")],
                          env={**env, "LD_LIBRARY_PATH": f"{runtime}/lib"}, capture_output=True, text=True, timeout=60)
    check("E11 where the sandbox cannot work it aborts instead of running without it",
          done.returncode not in (0, 124) and "Rather than run without sandboxing" in done.stderr, [done.returncode, done.stderr[-300:]])
    shot = pathlib.Path(daemon.call("screenshot", {"space": space})["path"])
    check("E02 a screenshot is written in the user's folder, not the engine's",
          shot.read_bytes().startswith(b"\x89PNG") and shot.is_relative_to(home / ".local/share/nautaz/artifacts"), str(shot))
    status, reply, _ = nautaz("cli", "status", json.dumps({"space": space}), "--socket", str(daemon.socket_path))
    check("E02 the base's CLI drives it", status == 0 and reply["result"]["phase"] == "loaded", reply)
    status, reply, err = nautaz("doctor", "--json", "--socket", str(daemon.socket_path))
    check("E02 doctor passes and agents get the base's path",
          status == 0 and reply["stages"]["isolated"]["status"] == "pass"
          and reply["stages"]["executable"]["path"] == binary, [reply, err])

    # --- in use, second build, interruptions -----------------------------------------------
    refused("M12 remove while it is running", "ENGINE_IN_USE", "engines", "remove", "chromium", "--yes")
    check("M12 list says it is in use", listed()["engines"][0]["inUse"] is True)
    archive, other_part = made.other_runtime()
    second_id = made.descriptor["buildId"] + "-b"
    lonely = made.make("other-alone", {"adapter": made.archives["adapter"]}, {"runtime": other_part}, buildId=second_id)
    status, reply, _ = nautaz(*install_args(lonely))
    check("E08 a runtime of the same version and key but other content is not accepted for it",
          status == 1 and reply["error"]["code"] == "ENGINE_RUNTIME_MISSING"
          and runtime.name in reply["error"]["message"] and component_id(other_part) in reply["error"]["message"], reply)
    second = made.make("second", {**made.archives, "runtime": archive}, {"runtime": other_part}, buildId=second_id)

    killed = []

    def interrupt(signed, when, label, program=binary, stays=build.name):
        """SIGKILL during an update: the pair in use must stay active and usable."""
        process = subprocess.Popen([program, *install_args(signed)], stdout=subprocess.DEVNULL,
                                   stderr=subprocess.PIPE, text=True, env=env)
        for line in process.stderr:
            if when in line:
                break
        found = wait_until(lambda: leftovers() and (when != "testing" or engine_children(process.pid)), 20)
        time.sleep(0.4)
        testing = engine_children(process.pid)
        process.kill()
        process.wait()
        process.stderr.close()
        killed.append(process.pid)
        gone = wait_until(lambda: not [pid for pid in testing if pathlib.Path(f"/proc/{pid}").exists()], 15)
        check(f"M09 killed while {label}: the working pair stays active", found and active() == stays, [found, listed()])
        return check(f"M09 killed while {label}: no engine keeps running", gone is not None, testing)

    interrupt(second, "extracting", "extracting")
    interrupt(second, "testing", "testing the engine")
    left = stale(killed)
    check("M09 the running engine never noticed", "Pages open" in json.dumps(daemon.call("text", {"space": space})))
    archive, part = made.small("broken-adapter", "adapter", {"bin/nautaz": b"#!/bin/sh\nexit 3\n", "LICENSE": b"text"})
    broken = made.make("broken", {"adapter": archive}, {"adapter": part}, buildId="broken")
    refused("M09 an update that does not work fails its health check", "ENGINE_HEALTHCHECK_FAILED", *install_args(broken))
    check("M09 the temporary folder of the killed check is deleted by the next one", left and not stale(killed),
          [left, stale(killed)])
    check("M09 after a failed update the working pair stays and nothing else does",
          active() == build.name and stored("runtime") == [runtime.name] and stored("adapter") == [adapter.name] and not leftovers())
    status, reply, err = nautaz(*install_args(second))
    check("M09 the interrupted install then works and cleans up",
          status == 0 and reply["result"]["previous"] == build.name and not leftovers()
          and [part["reused"] for part in reply["result"]["components"]] == [False, True], [reply, err[-300:]])
    check("E08 the update is active, the previous pair is kept", active() == second_id and len(listed()["engines"]) == 2)
    status, reply, err = nautaz("engines", "rollback", "chromium", "--yes")
    check("E08 rollback goes back to the previous pair after testing it",
          status == 0 and reply["result"]["outcome"] == "rolledBack" and active() == build.name and "testing" in err, [reply, err])
    status, reply, _ = nautaz("engines", "remove", "chromium", "--build", second_id, "--yes")
    check("E08 removing a pair deletes its own runtime and keeps the shared adapter, in use",
          status == 0 and stored("runtime") == [runtime.name] and stored("adapter") == [adapter.name]
          and reply["result"]["freedBytes"] == sum(item["size"] for item in other_part["files"]), reply)
    check("M09 running the engine wrote nothing in its folders", nautaz("engines", "verify")[0] == 0)

    if args.next:
        update_nautaz(types.SimpleNamespace(**locals()))
    else:
        results.gap("E08 updating Nautaz with only the new adapter", "needs --next")

    # --- SIGTERM ---------------------------------------------------------------------------
    daemon.process.send_signal(signal.SIGTERM)
    code = daemon.process.wait(timeout=20)
    check("E02 SIGTERM ends it cleanly: exit 0 and no socket", code == 0 and not daemon.socket_path.exists(), code)
    check("M12 the kernel released the build", not any(item["inUse"] for item in listed()["engines"]))

    # --- stdin mode, exit codes ------------------------------------------------------------
    requests = "".join(json.dumps({"id": str(i), "method": method}) + "\n" for i, method in enumerate(["capabilities", "shutdown"]))
    done = subprocess.run([binary, "--service", "--headless"], input=requests, capture_output=True, text=True, timeout=60, env=env)
    lines = [json.loads(line) for line in done.stdout.splitlines()]
    check("E02 --service speaks JSON over stdin/stdout, exit 0",
          done.returncode == 0 and lines[0]["result"]["engine"] == "cef", [done.returncode, done.stdout[:300], done.stderr[-300:]])
    busy = NoEngineDaemon(session, env, "busy", "--headless", "--profile", str(profile))
    busy.ready(25)
    status, _, err = nautaz("serve", "--headless", "--socket", str(session.root / "sockets/x.sock"), "--profile", str(profile))
    check("E02 a startup error keeps its exit code and message", status == 1 and "PROFILE_BUSY" in err, [status, err[-300:]])
    busy.shutdown()

    # --- default and version mismatch --------------------------------------------------------
    status, reply, _ = nautaz("engines", "default", "chromium", "--mode", "headless")
    check("M12 default per mode", status == 0 and reply["result"]["defaults"] == {"headless": "chromium", "desktop": None}, reply)
    refused("M03 an engine that is not installed cannot be the default", "ENGINE_NOT_INSTALLED", "engines", "default", "firefox")
    preferences = home / ".config/nautaz/engines.json"
    saved = preferences.read_text()
    preferences.write_text(saved.replace("chromium", "firefox"))
    wrong = NoEngineDaemon(session, env, "wrong", "--headless")
    wrong.ready(25)
    error = wrong.call("space.create", {}, ok=False)
    check("M03 a preference for a missing engine is an error, not a switch",
          error["code"] == "ENGINE_NOT_INSTALLED" and error["engine"] == "firefox", error)
    check("M03 asking for the installed one still works",
          wrong.call("space.create", {"engine": "chromium"})["engineSource"] == "request")
    wrong.shutdown()
    preferences.write_text(saved)
    older = session.root / "older"
    older.mkdir()
    older.chmod(0o777)
    refused("E13 an engines folder anyone can write is refused", "ENGINES_DIR_INSECURE", "engines", "list",
            NAUTAZ_ENGINES_DIR=str(older))

    if args.window:
        window(session, env, nautaz, check, args.monitor, adapter, binary)

    # --- back to no engine -------------------------------------------------------------------
    status, reply, _ = nautaz("engines", "remove", "chromium", "--yes")
    check("M12 the last engine can be removed; its default is cleared",
          status == 0 and reply["result"]["active"] is None and reply["result"]["clearedDefaults"] == ["headless"], reply)
    check("M12 its files are gone; the profile and the screenshot stay",
          not any(path.exists() for path in everything) and any(profile.iterdir()) and shot.exists())
    daemon = NoEngineDaemon(session, env, "after")
    check("M18 serve works again with no engine",
          daemon.ready(10) and daemon.call("space.create", {}, ok=False)["code"] == "ENGINE_NOT_INSTALLED")
    daemon.shutdown()
    pages.close()


SANDBOXED = {"Seccomp": "2", "NoNewPrivs": "1", "CapEff": "0" * 16, "user": "own", "pid": "own", "net": "own"}
NO_USER_NAMESPACES = ["unshare", "--user", "--map-current-user", "--keep-caps", "sh", "-c",
                      "ulimit -c 0; echo 0 > /proc/sys/user/max_user_namespaces && "
                      "exec setpriv --inh-caps=-all --ambient-caps=-all timeout 30 \"$@\"", "sh"]


def sandbox(pid, outside):
    lines = pathlib.Path(f"/proc/{pid}/status").read_text().splitlines()
    status = dict(line.split(":\t", 1) for line in lines if ":\t" in line)
    space = lambda who, name: os.readlink(f"/proc/{who}/ns/{name}")  # noqa: E731
    return {name: status[name].strip() for name in ("Seccomp", "NoNewPrivs", "CapEff")} | {
        name: "own" if space(pid, name) != space(outside, name) else "host" for name in ("user", "pid", "net")}


def descendants(pid):
    for child in engine_children(pid):
        yield child
        yield from descendants(child)


def update_nautaz(t):
    """Base N becomes N+1 while N keeps running: only the new adapter arrives (E08)."""
    check, nautaz, new = t.check, t.nautaz, str(t.args.next_base / "bin/nautaz")
    descriptor = read_descriptor(t.args.next.resolve())
    versions = (t.made.descriptor["nautazVersion"], descriptor["nautazVersion"])
    parts = {part["role"]: part for part in descriptor["components"]}
    check(f"E08 the packages of Nautaz {versions[0]} and {versions[1]} carry the very same runtime file",
          versions[0] != versions[1] and parts["runtime"] == t.parts["runtime"] and parts["adapter"] != t.parts["adapter"], versions)
    status, _, err = nautaz("serve", "--headless", program=new)
    check("E08 the new base with the old adapter stops, and says only the adapter is needed",
          status == 1 and "ENGINE_VERSION_MISMATCH" in err and all(version in err for version in versions)
          and "nautaz engines install chromium (it downloads only the small adapter" in err, err)
    archive = t.args.next.resolve() / parts["adapter"]["archive"]["file"]
    signed = t.made.make("next", {"adapter": archive}, parts, **{k: v for k, v in descriptor.items() if k != "components"})
    check("E08 the runtime's archive is not there", len(list(signed.parent.glob("*.tar.gz"))) == 1)
    before = stamps(t.runtime)
    t.interrupt(signed, "testing", "testing the new adapter", new)
    status, reply, err = nautaz(*t.install_args(signed), program=new)
    result = reply["result"] if status == 0 else {}
    check("E08 the new adapter installs alone, with the old engine running, reusing the runtime",
          status == 0 and [(part["role"], part["reused"]) for part in result["components"]] == [("runtime", True), ("adapter", False)]
          and result["previous"] == t.build.name, [reply, err[-300:]])
    check("E08 no file of the runtime was written, replaced or linked again", stamps(t.runtime) == before)
    check("E08 the runtime is stored once for both", t.stored("runtime") == [t.runtime.name] and len(t.stored("adapter")) == 2)

    # Each base runs its own pair, whichever is active.
    owner = types.SimpleNamespace(root=t.session.root, processes=t.session.processes, binary=new)
    for who, session, version, part in (("new", owner, versions[1], parts["adapter"]), ("old", t.session, versions[0], t.parts["adapter"])):
        daemon = NoEngineDaemon(session, t.env, f"{who}-base", "--headless", "--require-engine", "chromium")
        ready = daemon.ready(25)
        space = daemon.create_space()
        daemon.goto(space, t.pages.base + "/")
        opened = "Pages open" in json.dumps(daemon.call("text", {"space": space}))
        libraries = pathlib.Path(f"/proc/{daemon.process.pid}/maps").read_text()
        check(f"E08 the {who} base opens pages with its adapter on the shared runtime",
              ready and opened and str(t.runtime / "lib/libcef.so") in libraries, daemon.stderr_path.read_text()[-300:])
        executable = os.readlink(f"/proc/{daemon.process.pid}/exe")
        check(f"E08 it runs the adapter signed for {version}",
              executable == str(t.engines / "components" / component_id(part) / "bin/nautaz"), executable)
        daemon.shutdown()
    status, reply, _ = nautaz("engines", "rollback", "chromium", "--yes", program=new)
    check("E08 the new base does not go back to the old adapter",
          status == 1 and reply["error"]["code"] == "ENGINE_VERSION_MISMATCH", reply)
    status, reply, _ = nautaz("engines", "rollback", "chromium", "--yes")
    check("E08 the old base does", status == 0 and t.active() == t.build.name, reply)
    status, reply, _ = nautaz("engines", "remove", "chromium", "--build", result.get("buildId", "?"), "--yes")
    check("E08 removing the new pair deletes its adapter only",
          status == 0 and reply["result"]["freedBytes"] == sum(item["size"] for item in parts["adapter"]["files"])
          and stamps(t.runtime) == before and t.stored("adapter") == [t.adapter.name], reply)


def engine_children(pid):
    out = subprocess.run(["ps", "-o", "pid=", "--ppid", str(pid)], capture_output=True, text=True).stdout
    return out.split()


def window(session, env, nautaz, check, monitor, adapter, binary):
    """With no subcommand the base opens the engine's window (briefly, without taking focus)."""
    command = [binary, "--socket", str(session.root / "sockets/window.sock")]
    if monitor:
        command += ["--monitor", monitor]
    display = {name: os.environ[name] for name in ("DISPLAY", "XAUTHORITY") if name in os.environ}
    process = subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                               text=True, env={**env, **display})
    session.processes.append(process)
    wait_until(lambda: (session.root / "sockets/window.sock").exists() or process.poll() is not None, 25)
    status, reply, err = nautaz("cli", "capabilities", "--socket", str(session.root / "sockets/window.sock"))
    check("E02 without a subcommand the window opens with the engine",
          status == 0 and reply["result"]["window"]["present"] is True
          and os.readlink(f"/proc/{process.pid}/exe").startswith(str(adapter)), [reply, err])
    nautaz("cli", "shutdown", "--socket", str(session.root / "sockets/window.sock"))
    check("E02 the window closes with exit 0", process.wait(timeout=20) == 0)


if __name__ == "__main__":
    main()
