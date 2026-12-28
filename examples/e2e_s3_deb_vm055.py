#!/usr/bin/env python3
"""Spec 055 E2E (E16-E18): the .deb without a browser, in a real Ubuntu virtual machine.

Ubuntu 24.04 only lets programs with an AppArmor profile create the sandbox of a browser. A
container has the kernel of the host and does not show it, so this runs before each release that
touches the .deb, its AppArmor profile, the engines or the updates:

    python3 examples/e2e_s3_deb_vm055.py OLD NEW --firefox-archive FILE [--release 24.04]...
        [--full nautaz_0.11.0_amd64.deb]... [--folder DIR]

OLD and NEW as in e2e_s3_updates059.py, with Firefox's packages; --full are published .deb files
with Chromium inside. Needs docker and /dev/kvm; see ubuntu_vm.py. Nothing changes in the host.

Checks: the light tar.gz without root; the full .deb replaced by the light one with apt, and back;
both engines downloaded and opening a page, with the sandbox of each process as the kernel
tells it; `nautaz update install` with real sudo and, from the window, real pkexec (a polkit rule
stands for the password: the dialog itself is NOT tested); cuts; apt by hand; removal and purge.
"""
import argparse
import json
import pathlib
import re
import shlex
import subprocess
import sys
import tempfile
import time
import traceback

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from gate_common import Results  # noqa: E402
from ubuntu_vm import PASSWORD, Machine  # noqa: E402
from e2e_s3_updates059 import World, code  # noqa: E402
from updates_common import remove  # noqa: E402

HERE = pathlib.Path(__file__).resolve().parent
APT = "DEBIAN_FRONTEND=noninteractive apt-get -o DPkg::Lock::Timeout=120 -y -qq"
PROFILE = "/etc/apparmor.d/opt.nautaz.lib.nautaz.nautaz"
RESTRICTED = "/proc/sys/kernel/apparmor_restrict_unprivileged_userns"
# Starts a program as the service of `tester` and leaves it running.
SERVE = r"""
set -e
mkdir -pm700 /tmp/run ~/www; cd
echo '<title>T</title><h1>Pages open</h1>' > www/index.html
curl -fsS http://127.0.0.1:8111/ >/dev/null 2>&1 || (cd www; nohup python3 -m http.server 8111 --bind 127.0.0.1 >/dev/null 2>&1 &)
until curl -fsS http://127.0.0.1:8111/ >/dev/null 2>&1; do sleep 0.1; done
nohup BINARY serve --headless --socket /tmp/run/n.sock ARGS >/tmp/run/out 2>/tmp/run/err </dev/null &
echo $! > /tmp/run/pid
BINARY cli capabilities --socket /tmp/run/n.sock
"""


class Box:
    """The machine as this test uses it."""

    def __init__(self, vm):
        self.vm, self.root = vm, lambda script, **more: vm.sh(script, "root", **more)

    def nautaz(self, words, binary="nautaz", user="tester", options=(), stdin=None, timeout=600):
        done = self.vm.ssh([f"bash -c {shlex.quote(f'{binary} {words}')}"], user, options=options, input=stdin, timeout=timeout)
        # With a terminal both outputs come together.
        lines = [line for line in done.stdout.replace("\r", "").splitlines() if line.startswith("{")]
        return done.returncode, json.loads(lines[-1]) if lines else {}, done.stdout + done.stderr

    def sudo(self, words, password=PASSWORD):
        """At a terminal, typing the password when sudo asks for it."""
        script = f"""
import os, pty, sys
pid, fd = pty.fork()
if pid == 0: os.execvp("bash", ["bash", "-c", {words!r}])
seen, asked = b"", 0
while True:
    try: block = os.read(fd, 65536)
    except OSError: break
    if not block: break
    seen += block
    if seen.count(b"password for tester") > asked:
        asked += 1; os.write(fd, {password!r}.encode() + b"\\n")
sys.stdout.write(seen.decode(errors="replace")); sys.exit(os.waitstatus_to_exitcode(os.waitpid(pid, 0)[1]) & 255)
"""
        self.vm.sh("sudo -k; cat > /tmp/run/at_terminal.py", input=script)
        done = self.vm.try_sh("python3 /tmp/run/at_terminal.py", timeout=600)
        lines = [line for line in done.stdout.replace("\r", "").splitlines() if line.startswith("{")]
        return done.returncode, json.loads(lines[-1]) if lines else {}, done.stdout + done.stderr

    def serve(self, binary="nautaz", args=""):
        self.binary = binary
        return json.loads(self.vm.sh(SERVE.replace("BINARY", binary).replace("ARGS", args)).splitlines()[-1])["result"]

    def cli(self, method, **params):
        words = f"cli {method} {shlex.quote(json.dumps(params))} --socket /tmp/run/n.sock"
        return self.nautaz(words, self.binary)[1]

    def stop(self):
        self.nautaz("cli shutdown --socket /tmp/run/n.sock", self.binary)
        self.vm.sh("tail --pid=$(cat /tmp/run/pid) -f /dev/null", timeout=60)

    def page(self, engine):
        """True if a page opens with `engine`, or what went wrong."""
        space = self.cli("space.create", engine=engine)
        if "error" in space:
            return space
        space = space["result"]["space"]
        steps = [self.cli("navigate", space=space, url="http://127.0.0.1:8111/"),
                 self.cli("wait", space=space, condition={"kind": "text", "text": "Pages open"}, timeoutMs=20000),
                 self.cli("text", space=space)]
        return "Pages open" in steps[-1].get("result", {}).get("text", "") or steps

    def processes(self):
        return json.loads(self.root("python3 ~tester/sandbox_probe.py processes $(cat /tmp/run/pid)"))

    def version(self):
        return self.vm.sh("dpkg-query -W -f '${Version}' nautaz")

    def apt(self, package, options=""):
        self.root(f"{APT} install --allow-downgrades {options} {package}", timeout=900)


def isolated(found, kind):
    """The processes that run content of pages, and whether each has all of its sandbox."""
    pages = [p for p in found if p["type"] in kind]
    good = [p for p in pages if "user" in p["namespaces"] and "net" in p["namespaces"] and p["root"] != "/"
            and p["seccomp"] == 2 and p["noNewPrivs"] and p["capabilities"] == 0 and p["uid"] != 0]
    return bool(pages) and len(good) == len(pages)


def told(found):
    return [(p["exe"].rsplit("/", 1)[1], p["type"], p["namespaces"], p["root"], p["seccomp"], p["apparmor"]) for p in found]


def light_copy(world, box, check, restricted):
    """E18: the tar.gz in a user's folder, where nobody can add an AppArmor profile."""
    box.vm.put(world.one(world.old, "nautaz-base-*.tar.gz"), to="~/light")
    box.vm.sh("cd ~/light && tar -xzf *.tar.gz && mv nautaz-base-*/ base")
    binary = "~/light/base/bin/nautaz"
    # The libraries that it asks the person for are the ones that the .deb recommends.
    check("E18 light tar.gz: its health check passes", box.vm.try_sh("~/light/base/bin/nautaz-healthcheck").returncode == 0)
    light = world.one(world.old, "*.deb").name
    box.root(f'{APT} satisfy --no-install-recommends "$(dpkg-deb -f /root/{light} Recommends)"', timeout=900)
    status, answer, text = box.nautaz("engines install chromium --yes", binary)
    if restricted:
        check("E18 light tar.gz: Chromium is refused before the download, with what to do",
              code(answer) == "ENGINE_SANDBOX_UNAVAILABLE" and "Debian package" in answer["error"]["message"]
              and "--no-sandbox" not in text and world.shelf.downloaded() == [], text[-900:])
    else:
        check("E18 light tar.gz: Chromium is installed", status == 0, text[-900:])
    status, answer, text = box.nautaz("engines install firefox --yes", binary)
    check("E18 light tar.gz: Firefox is installed" + (", saying that it is less isolated" if restricted else ""),
          status == 0 and ("less isolation" in text) == restricted, text[-900:])
    box.serve(binary)
    page = box.page("firefox")
    check("E18 light tar.gz: a page opens with Firefox", page is True, page)
    found = box.processes()
    check("E18 light tar.gz: Firefox filters its system calls" + (" but has no namespaces" if restricted else " and has namespaces"),
          {p["seccomp"] for p in found if p["type"] == "tab"} == {2} and isolated(found, ("tab",)) != restricted, told(found))
    if not restricted:
        check("E18 light tar.gz: a page opens with Chromium", (page := box.page("chromium")) is True, page)
        check("E18 light tar.gz: Chromium has its whole sandbox", isolated(box.processes(), ("renderer",)), told(box.processes()))
    box.stop()
    # Root, because the files of an engine are read-only.
    box.root("cd ~tester && rm -rf light .config/nautaz .local/share/nautaz .cache/nautaz")
    world.shelf.requests.clear()


def from_full(world, box, check, package, restricted):
    """E17: a published .deb with Chromium inside, replaced by the light one, and back."""
    name = package.name.split("_")[1]
    light = world.one(world.new, "*.deb").name
    box.apt(f"/root/full/{package.name}", "--no-install-recommends")
    box.vm.sh("mkdir -p ~/.config/nautaz ~/.local/share; echo '{\"theme\":\"dark\"}' > ~/.config/nautaz/desktop.json")
    check(f"E17 {name}: the published package works here", box.vm.try_sh("nautaz-healthcheck", timeout=120).returncode == 0)
    box.serve(args="--profile ~/.local/share/nautaz-profile")
    space = box.cli("space.create")["result"]["space"]
    box.cli("navigate", space=space, url="http://127.0.0.1:8111/")
    box.stop()
    kept = "cd; sha256sum .config/nautaz/desktop.json; find .local/share/nautaz-profile -type f | sort | xargs -d '\\n' sha256sum"
    before = box.vm.sh(kept)
    box.apt(f"/root/{light}")
    check(f"E17 {name} -> light: settings and profile as they were", box.vm.sh(kept) == before and before.count("\n") > 5)
    left = box.vm.sh("find /opt/nautaz -name '*.pak' -o -name '*cef*' -o -name chrome-sandbox -o -path /opt/nautaz/lib")
    check(f"E17 {name} -> light: nothing of Chromium is left in /opt/nautaz", left == "" and "bin/nautaz" in box.vm.sh("dpkg -V nautaz; readlink -f /usr/bin/nautaz"), left)
    check(f"E17 {name} -> light: it remembers where it comes from", box.vm.sh("cat /var/lib/nautaz/replaced-full-package") == name)
    check(f"E17 {name} -> light: health check", box.vm.try_sh("nautaz-healthcheck").returncode == 0)
    if restricted:
        check(f"E17 {name} -> light: one profile, of the light package", "/opt/nautaz/bin/nautaz" in box.root(f"cat {PROFILE}")
              and box.root("aa-status --json | grep -o '\"nautaz\": *\"[a-z]*\"'").count("nautaz") == 1)
    capabilities = box.serve(args="--profile ~/.local/share/nautaz-profile")
    answer = box.cli("space.create")
    check(f"E17 {name} -> light: serve and cli say the exact command", capabilities["browserAvailable"] is False
          and code(answer) == "ENGINE_NOT_INSTALLED" and "nautaz engines install chromium" in json.dumps(answer), answer)
    box.stop()
    requests = "\n".join(json.dumps(r) for r in (
        {"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": {"name": "t", "version": "1"}}},
        {"jsonrpc": "2.0", "method": "notifications/initialized"},
        {"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "workspace", "arguments": {"action": "create"}}}))
    box.serve()
    done = box.vm.ssh(["nautaz mcp --socket /tmp/run/n.sock"], input=requests + "\n", timeout=60)
    check(f"E17 {name} -> light: mcp too", "ENGINE_NOT_INSTALLED" in done.stdout and "nautaz engines install chromium" in done.stdout, done.stdout[-600:])
    box.stop()
    box.apt(f"/root/full/{package.name}", "--no-install-recommends")
    check(f"E17 light -> {name}: going back works, with its Chromium", box.vm.try_sh("nautaz-healthcheck", timeout=120).returncode == 0
          and box.vm.sh(kept) == before)
    box.apt(f"/root/{light}")
    box.vm.sh("rm -rf ~/.local/share/nautaz-profile")


def engines(world, box, check, restricted):
    """E18: both engines, downloaded by the person, with their whole sandbox."""
    old = world.v_old
    status, answer, text = box.nautaz("engines install chromium --yes", user="root")
    check("E16 root installs no engine", code(answer) == "ENGINE_AS_ITS_USER" and box.root("ls -A /root/.local/share/nautaz 2>/dev/null; true") == "", text)
    for name in ("chromium", "firefox"):
        status, answer, text = box.nautaz(f"engines install {name} --yes")
        check(f"E16 {name} is installed without root", status == 0 and "less isolation" not in text, text[-900:])
    check("E16 the engines are of the user, and /opt/nautaz has none", box.vm.sh("stat -c %U ~/.local/share/nautaz/engines; ls /opt/nautaz") .split()[0] == "tester"
          and box.vm.sh("test ! -e /opt/nautaz/lib && echo no") == "no")
    sandbox(box, check, old, restricted)


def sandbox(box, check, version, restricted):
    box.serve()
    for engine, kinds in (("chromium", ("renderer",)), ("firefox", ("tab",))):
        check(f"E18 {version}: a page opens with {engine}", (page := box.page(engine)) is True, page)
        found = box.processes()
        check(f"E18 {version}: {engine} has user and network namespaces, a root of its own and seccomp", isolated(found, kinds),
              [p for p in found if p["type"] in kinds])
        wanted = "nautaz (unconfined)" if restricted else "unconfined"
        check(f"E18 {version}: every process has the label '{wanted}'", {p["apparmor"] for p in found} == {wanted}, told(found))
    words = box.root("for p in /proc/[0-9]*; do tr '\\0' ' ' < $p/cmdline 2>/dev/null; echo; done")
    check(f"E18 {version}: no process was started without its sandbox", not re.search(r"--(no-sandbox|disable-\S*sandbox)", words)
          and "MOZ_DISABLE" not in box.root("cat /proc/[0-9]*/environ 2>/dev/null | tr '\\0' '\\n'"))
    box.stop()
    firefox = box.vm.sh("ls -d ~/.local/share/nautaz/engines/components/runtime-*/firefox | head -1")
    known = json.loads(box.vm.sh(f"python3 ~/sandbox_probe.py firefox {firefox}", timeout=120)) if not restricted else None
    if known:
        check(f"E18 {version}: Firefox says the same", known["effectiveContentLevel"] == known["configuredContentLevel"] and known["hasUserNamespaces"], known)


def updates(world, box, check, restricted):
    """E17/059: engines first, without permission; the package last."""
    old, new = world.v_old, world.v_new
    world.publish(new)
    shelf = world.shelf
    package = world.one(world.new, "*.deb").name

    def works(version):
        """The installed version opens pages with its engines."""
        if box.version() != version:
            return box.version()
        box.serve()
        said = [box.page(engine) for engine in ("chromium", "firefox")]
        box.stop()
        return all(page is True for page in said) or said

    shelf.requests.clear()
    status, answer, text = box.nautaz("update install --yes")
    check("E17 without a terminal: the exact command, before any download", code(answer) == "UPDATE_NEEDS_ROOT"
          and "nautaz update install" in answer["error"]["message"] and shelf.downloaded() == [], text)
    shelf.altered = package
    shelf.requests.clear()
    status, answer, text = box.sudo("nautaz update install --yes")
    check("E17 an altered package never reaches sudo", code(answer) == "ARTIFACT_HASH_MISMATCH" and "password for" not in text and box.version() == old, text[-900:])
    shelf.altered = None
    for cut in ("testing", "engine", "installing"):
        status, _, text = box.sudo(f"NAUTAZ_TEST_UPDATE_CUT={cut} nautaz update install --yes")
        check(f"E17 cut at {cut}: the version in use still opens pages", status != 0 and (result := works(old)) is True, (text[-500:], status))
    runtimes = [name for name in shelf.downloaded() if "runtime" in name or name.startswith("firefox-")]
    check("E17 the runtimes did not change and are not downloaded again", runtimes == [], shelf.downloaded())
    status, answer, text = box.sudo("nautaz update install --yes", password="wrong")
    check("E17 a wrong password: nothing changes", code(answer) == "CANCELLED" and works(old) is True, text[-900:])
    box.root("touch -d '2001-01-01' ~tester/.local/share/nautaz/engines/components/runtime-* 2>/dev/null; true")
    status, answer, text = box.sudo("nautaz update install --yes")
    check("E17 with the password of sudo: the package and its engines", status == 0 and answer["result"]["engines"].keys() == {"chromium", "firefox"}
          and works(new) is True, text[-900:])
    check("E17 root wrote nothing in the home of the user", box.root("find ~tester -user root | head") == "")
    check("E17 the download folders are empty", box.root("find ~tester/.cache/nautaz /var/lib/nautaz-updates -name '*.deb'") == "")
    sandbox(box, check, new, restricted)

    # By hand, with apt: the engines stay behind until their one command.
    box.apt(f"/root/{world.one(world.old, '*.deb').name}")
    check("E17 back to the previous package, its engines are still there", works(old) is True)
    box.vm.sh("nautaz engines install chromium --yes >/dev/null 2>&1; true")
    box.root("rm -rf ~tester/.local/share/nautaz/engines")
    world.publish(old)
    box.vm.sh("rm -f ~/.config/nautaz/updates.json")
    for name in ("chromium", "firefox"):
        box.vm.sh(f"nautaz engines install {name} --yes", timeout=600)
    world.publish(new)
    box.apt(f"/root/{package}")
    status, _, text = box.nautaz("serve --headless --socket /tmp/run/other.sock", timeout=30)
    check("E17 apt by hand: the service says both versions and the command", status not in (0, 124) and "ENGINE_VERSION_MISMATCH" in text
          and old in text and new in text and "nautaz engines install chromium" in text, (status, text))
    known = {engine["engine"]: engine for engine in box.nautaz("engines list")[1]["result"]["engines"]}
    check("E17 apt by hand: `engines list` says it of each engine", all(
        known[name]["state"] == "versionMismatch" and f"nautaz engines install {name}" in known[name]["reason"] for name in ("chromium", "firefox")), known)
    shelf.requests.clear()
    status, answer, text = box.nautaz("engines install chromium --yes")
    first = shelf.downloaded()
    status2, _, text2 = box.nautaz("engines install firefox --yes")
    check("E17 those commands download only the adapters", status == status2 == 0 and works(new) is True
          and not any("runtime" in name or name.startswith("firefox-") for name in shelf.downloaded()), (first, shelf.downloaded(), (text + text2)[-600:]))

    # `sudo nautaz update install`: only the package, and it says what each user does next.
    box.apt(f"/root/{world.one(world.old, '*.deb').name}")
    status, answer, text = box.sudo("sudo nautaz update install --yes")
    check("E17 `sudo nautaz update install` replaces the package and says what is next", status == 0
          and "nautaz engines install chromium" in answer["result"]["next"] and box.version() == new, text[-900:])
    check("E17 and touches no home", box.root("find ~tester -user root | head; ls -A /root/.local/share/nautaz 2>/dev/null; true") == "")


def window(world, box, check):
    """The window of the package on a virtual display, with the real pkexec."""
    old, new = world.v_old, world.v_new
    box.root(f"{APT} install --no-install-recommends xvfb xauth policykit-1 || {APT} install --no-install-recommends xvfb xauth pkexec polkitd", timeout=600)
    box.root("test -x /usr/bin/pkexec || apt-get install -y -qq pkexec")
    box.apt(f"/root/{world.one(world.old, '*.deb').name}")
    box.vm.put(HERE / "deb_window055.py", to="~")

    def ask(action):
        done = box.vm.try_sh(f"python3 ~/deb_window055.py {action}", timeout=600)
        return json.loads(done.stdout.splitlines()[-1]) if done.returncode == 0 else {"failed": done.stdout[-800:] + done.stderr[-1500:]}

    report = ask("install")
    check("E17 the window asks with pkexec; nobody answers: nothing changes", report.get("state") not in ("ready", None) and box.version() == old, report)
    rule = ('polkit.addRule(function(a, s) { if (a.id == "org.freedesktop.policykit.exec" && a.lookup("program") == "/usr/bin/nautaz"'
            ' && s.user == "tester") return polkit.Result.YES; });')
    pkla = "[t]\nIdentity=unix-user:tester\nAction=org.freedesktop.policykit.exec\nResultAny=yes\nResultInactive=yes\nResultActive=yes\n"
    box.root(f"echo {shlex.quote(rule)} > /etc/polkit-1/rules.d/00-t.rules 2>/dev/null; mkdir -p /etc/polkit-1/localauthority/50-local.d;"
             f" echo {shlex.quote(pkla)} > /etc/polkit-1/localauthority/50-local.d/t.pkla; systemctl restart polkit")
    report = ask("install")
    check("E17 the window installs with pkexec", report.get("state") == "ready" and box.version() == new, report)
    box.root("rm -f /etc/polkit-1/rules.d/00-t.rules /etc/polkit-1/localauthority/50-local.d/t.pkla")


def removal(world, box, check, restricted):
    """dpkg never touches the homes; its own files go."""
    kept = "cd; find .local/share/nautaz .config/nautaz -type f | sort | xargs -d '\\n' sha256sum | sha256sum"
    before = box.vm.sh(kept)
    box.root(f"{APT} remove nautaz")
    gone = box.root(f"ls -d /opt/nautaz /usr/bin/nautaz /var/lib/nautaz {PROFILE} 2>/dev/null; true")
    check("E17 remove: the package, its links and its profile are gone", gone == "", gone)
    if restricted:
        check("E17 remove: the profile is unloaded", '"nautaz"' not in box.root("aa-status --json"))
    box.root(f"{APT} purge nautaz; test ! -e /var/lib/nautaz-updates")
    check("E17 purge: settings, profiles and engines of the user are untouched", box.vm.sh(kept) == before)
    box.apt(f"/root/{world.one(world.new, '*.deb').name}")
    box.serve()
    check("E17 installed again, the engines are still there", (page := box.page("chromium")) is True, page)
    box.stop()


def machine(options, release, folder, results):
    work = pathlib.Path(tempfile.mkdtemp(prefix="nautaz-e2e-deb-vm-"))
    check = lambda name, ok, detail=None: results.check(f"[{release}] {name}", ok, detail if not ok else None)  # noqa: E731
    try:
        world = World(options, work, results)
        world.shelf.files[options.firefox_archive.name] = options.firefox_archive.resolve()
        with Machine(folder, release) as vm:
            box = Box(vm)
            port = world.shelf.server.server_port
            tunnel = vm.command("root", "-N", "-R", f"{port}:127.0.0.1:{port}", "-o", "ExitOnForwardFailure=yes")
            forward = subprocess.Popen(tunnel)
            try:
                vm.put(world.ca, pathlib.Path(f"{world.publisher.key}.pub.json"), to="/etc/nautaz-test", user="root")
                env = world.publisher.env(world.shelf, f"/etc/nautaz-test/{world.ca.name}")
                env["NAUTAZ_TEST_RELEASE_KEY"] = f"/etc/nautaz-test/{world.publisher.key.name}.pub.json"
                env["NAUTAZ_NO_UPDATE_CHECK"] = "1"
                box.root("chmod -R a+rX /etc/nautaz-test; cat >> /etc/environment", input="".join(f"{k}={v}\n" for k, v in env.items()))
                box.root("systemctl disable --now unattended-upgrades apt-daily.timer apt-daily-upgrade.timer 2>/dev/null; apt-get update -qq", timeout=300)
                vm.put(HERE / "sandbox_probe.py", to="~")
                vm.put(world.one(world.old, "*.deb"), world.one(world.new, "*.deb"), to="/root", user="root")
                if options.full:
                    vm.put(*options.full, to="/root/full", user="root")
                vm.sh("mkdir -pm700 /tmp/run")
                restricted = box.root(f"cat {RESTRICTED} 2>/dev/null || echo 0") == "1"
                check(f"the kernel {'restricts' if restricted else 'does not restrict'} user namespaces, as Ubuntu {release} does",
                      restricted == (release >= "23.10"), box.root("uname -r"))
                world.publish(world.v_old)
                light_copy(world, box, check, restricted)
                for package in options.full:
                    from_full(world, box, check, package, restricted)
                box.apt(f"/root/{world.one(world.old, '*.deb').name}")
                engines(world, box, check, restricted)
                updates(world, box, check, restricted)
                window(world, box, check)
                removal(world, box, check, restricted)
                still = box.root(f"cat {RESTRICTED} 2>/dev/null || echo 0") == "1"
                check("E18 the restriction of the system is as it was", still == restricted)
            except BaseException:
                if options.keep:
                    print(f"machine kept for {options.keep} s: {' '.join(vm.command())}", file=sys.stderr, flush=True)
                    traceback.print_exc()
                    time.sleep(options.keep)
                raise
            finally:
                forward.terminate()
    except Exception as error:  # noqa: BLE001 - recorded as a FAIL, never hidden
        traceback.print_exc()
        check(f"script completed ({type(error).__name__})", False, str(error)[-1500:])
    finally:
        remove(work)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("old", type=pathlib.Path)
    parser.add_argument("new", type=pathlib.Path)
    parser.add_argument("--firefox-archive", type=pathlib.Path, required=True)
    parser.add_argument("--release", action="append", choices=("22.04", "24.04"))
    parser.add_argument("--full", type=pathlib.Path, action="append", default=[], help="a published .deb with Chromium")
    parser.add_argument("--folder", type=pathlib.Path, help="for the machines; images are kept in FOLDER/images")
    parser.add_argument("--keep", type=int, default=0, metavar="SECONDS", help="leave the machine on after an error")
    options = parser.parse_args()
    folder = (options.folder or pathlib.Path(tempfile.mkdtemp(prefix="nautaz-vm-"))).resolve()
    results = Results("S3-deb-vm-055")
    for release in options.release or ("24.04", "22.04"):
        machine(options, release, folder, results)
    return 1 if results.summary()["FAIL"] else 0


if __name__ == "__main__":
    sys.exit(main())
