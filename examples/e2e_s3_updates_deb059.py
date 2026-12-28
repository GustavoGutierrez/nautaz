#!/usr/bin/env python3
"""Specs 055 (E17) and 059 E2E: the .deb of 0.11.0, with Chromium inside, updates itself to the
light one, in a clean container (docker), never on the host.

The container installs the older .deb with apt. Then: a user without permission gets the exact
command; root installs with `nautaz update install`; and the window of the package, on a
virtual display, installs through a stand-in for `pkexec` that a `sudoers` rule makes root
(there is no graphical session to ask for a password: the dialog itself is NOT tested).

    python3 examples/e2e_s3_updates_deb059.py OLD NEW [--image ubuntu:24.04]

OLD and NEW as in e2e_s3_updates059.py, but the .deb of OLD is the published one of 0.11.0 with
its executable (/opt/nautaz/lib/nautaz/nautaz) built from the same commit with debug assertions:
the real one only believes the real key. A light .deb with engines, and real sudo and pkexec,
are in e2e_s3_deb_vm055.py. The container shares the host's network only to reach
the test's server; nothing is published and the container is deleted at the end.
"""
import argparse
import itertools
import json
import pathlib
import queue
import subprocess
import sys
import tempfile
import threading
import uuid

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from gate_common import Results, wait_until  # noqa: E402
from e2e_s3_updates059 import World, code  # noqa: E402
from updates_common import remove  # noqa: E402

SETUP = """
set -e
export DEBIAN_FRONTEND=noninteractive
apt-get update -qq
apt-get install -y -qq --no-install-recommends /old.deb sudo xvfb mesa-vulkan-drivers libgl1-mesa-dri ca-certificates
useradd -m tester
"""
# As the real one: root with an environment of its own, the command given and stdin.
PKEXEC = """#!/bin/sh
echo "$*" >> /tmp/pkexec.log
[ -e /tmp/refuse ] && exit 126
exec sudo -n env -i PATH=/usr/sbin:/usr/bin:/sbin:/bin HOME=/root %s "$@"
"""


class Container:
    def __init__(self, image, work, env):
        self.name = f"nautaz-test-{uuid.uuid4().hex[:8]}"
        self.env = [part for name, value in env.items() for part in ("-e", f"{name}={value}")]
        subprocess.run(["docker", "run", "-d", "--rm", "--name", self.name, "--network", "host",
                        "--security-opt", "seccomp=unconfined", "-v", f"{work}:/work:ro", image, "sleep", "1800"],
                       check=True, capture_output=True)

    def sh(self, script, user="root", timeout=300, stdin=None, env=True):
        home = "/root" if user == "root" else f"/home/{user}"
        return subprocess.run(["docker", "exec", "-i", "-u", user, "-e", f"HOME={home}", *(self.env if env else []), self.name,
                               "sh", "-c", script], capture_output=True, timeout=timeout, input=stdin)

    def nautaz(self, words, user="root", **options):
        done = self.sh(f"nautaz {words}", user, **options)
        lines = done.stdout.decode().strip().splitlines()
        return done.returncode, json.loads(lines[-1]) if lines else {}, done.stderr.decode()

    def version(self):
        return self.sh("dpkg-query -W -f '${Version}' nautaz").stdout.decode()

    def reinstall(self, package):
        done = self.sh(f"DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --allow-downgrades {package}")
        assert done.returncode == 0, done.stderr[-500:]


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("old", type=pathlib.Path)
    parser.add_argument("new", type=pathlib.Path)
    parser.add_argument("--image", default="ubuntu:24.04")
    options = parser.parse_args()
    work = pathlib.Path(tempfile.mkdtemp(prefix="nautaz-e2e-updates-deb-"))
    work.chmod(0o755)
    results, container = Results("S3-updates-059-deb"), None
    try:
        world = World(options, work, results)
        # What the container may read: never the keys that sign.
        shared = work / "shared"
        shared.mkdir()
        for path in (world.ca, pathlib.Path(f"{world.publisher.key}.pub.json")):
            (shared / path.name).write_bytes(path.read_bytes())
            (shared / path.name).chmod(0o644)
        env = {**world.publisher.env(world.shelf, "/work/ca.pem"), "NAUTAZ_TEST_RELEASE_KEY": "/work/release.pub.json"}
        container = Container(options.image, shared, env)
        subprocess.run(["docker", "cp", "-q", str(world.one(world.old, "*.deb")), f"{container.name}:/old.deb"], check=True)
        done = container.sh(SETUP, timeout=600)
        assert done.returncode == 0, done.stderr[-1500:].decode()
        body(world, container, env, results.check)
    except Exception as error:  # noqa: BLE001 - recorded as a FAIL, never hidden
        import traceback

        traceback.print_exc()
        results.check(f"script completed ({type(error).__name__})", False, str(error))
    finally:
        if container:
            subprocess.run(["docker", "rm", "-f", container.name], capture_output=True, check=False)
        remove(work)
    return 1 if results.summary()["FAIL"] else 0


def body(world, box, env, check):
    world.publish(world.v_new)
    status, answer, _ = box.nautaz("update check", "tester")
    check("A07 the package is recognised", status == 100 and answer["result"]["copy"] == {"kind": "deb", "variant": "full"}
          and answer["result"]["install"]["command"] == "sudo nautaz update install", answer)
    status, answer, _ = box.nautaz("update install --yes", "tester")
    check("A07 without permission it gives the exact command", code(answer) == "UPDATE_NEEDS_ROOT"
          and "sudo nautaz update install" in answer["error"]["message"] and world.shelf.downloaded() == [], answer)

    world.shelf.altered = world.one(world.new, "*.deb").name
    status, answer, _ = box.nautaz("update install --yes")
    check("A09 an altered package does not reach apt", code(answer) == "ARTIFACT_HASH_MISMATCH" and box.version() == world.v_old, answer)
    world.shelf.altered = None
    status, answer, err = box.nautaz("update install --yes")
    check("A07 root installs it", status == 0 and answer["result"]["version"] == world.v_new and box.version() == world.v_new, (answer, err[-600:]))
    left = box.sh("find /var/lib/nautaz-updates -name '*.deb'; stat -c '%a %U' /var/lib/nautaz-updates").stdout.decode().split("\n")
    check("A09 root's folder is its own and keeps no package", left[0] == "700 root", left)
    check("A07 the new package works as a user", box.sh("nautaz-healthcheck", "tester").returncode == 0)
    check("E17 nothing of Chromium is left", box.sh("ls -d /opt/nautaz/lib /opt/nautaz/bin/*cef*").stdout == b"")
    done = box.sh("mkdir -pm700 /tmp/run; cd /tmp/run; nautaz serve --headless --socket /tmp/run/n.sock 2>/dev/null >&2 & "
                  "nautaz cli space.create '{}' --socket /tmp/run/n.sock; nautaz cli shutdown --socket /tmp/run/n.sock", "tester")
    check("E17 opening a page says how to install Chromium", b"ENGINE_NOT_INSTALLED" in done.stdout
          and b"nautaz engines install chromium" in done.stdout, done.stdout)
    status, answer, _ = box.nautaz("update rollback")
    check("A10 rollback says how to return", code(answer) == "ROLLBACK_UNAVAILABLE" and "--allow-downgrades" in answer["error"]["message"], answer)

    # --- the privileged step, with hostile input ---------------------------------------------
    box.reinstall("/old.deb")
    package = world.one(world.new, "*.deb").read_bytes()
    good = world.signed[world.v_new]

    def privileged(name, envelope, data, expected):
        status, answer, _ = box.nautaz("update install-deb", stdin=f"{len(envelope)}\n".encode() + envelope + data)
        check(f"A09 the privileged step refuses {name}", code(answer) == expected and box.version() == world.v_old, answer)

    privileged("another package", good, package[:-1] + b"x", "ARTIFACT_HASH_MISMATCH")
    privileged("a cut package", good, package[:1000], "ARTIFACT_SIZE_MISMATCH")
    privileged("a changed release", good[:200] + b"A" + good[201:], package, "BAD_SIGNATURE")
    privileged("the version already installed", world.signed[world.v_old], package, "UPDATE_DOWNGRADE")
    status, answer, _ = box.nautaz("update install-deb", "tester", stdin=b"")
    check("A09 and does nothing without root", code(answer) == "UPDATE_NEEDS_ROOT", answer)

    # --- the window ------------------------------------------------------------------------------
    test = " ".join(f"{name}={value}" for name, value in env.items())
    box.sh("cat > /usr/bin/pkexec && chmod 755 /usr/bin/pkexec", stdin=(PKEXEC % test).encode())
    box.sh("echo 'tester ALL=(root) NOPASSWD: ALL' > /etc/sudoers.d/tester; touch /tmp/refuse")
    process = subprocess.Popen(["docker", "exec", "-i", "-u", "tester", "-e", "HOME=/home/tester", *box.env, box.name, "sh", "-c",
                                "mkdir -pm700 /tmp/run; XDG_RUNTIME_DIR=/tmp/run "
                                # xvfb-run joins stderr to stdout, where only the answers may be.
                                "exec xvfb-run -a -s '-screen 0 1280x800x24' sh -c 'exec nautaz 2>/tmp/w.err'"],
                               stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, bufsize=1)

    replies, counter = queue.Queue(), itertools.count()
    threading.Thread(target=lambda: [replies.put(line) for line in process.stdout], daemon=True).start()

    def updates(**params):
        name = f"u{next(counter)}"
        process.stdin.write(json.dumps({"id": name, "method": "ui.updates", "params": params}) + "\n")
        process.stdin.flush()
        while True:
            try:
                line = replies.get(timeout=30)
            except queue.Empty:
                raise TimeoutError(f"no answer to {name} {params}: {box.sh('tail -5 /tmp/w.err').stdout.decode()}") from None
            if line.startswith("{") and json.loads(line).get("id") == name:
                return json.loads(line)["result"]

    def until(*states):
        return wait_until(lambda: (lambda r: r if r["state"] in states else None)(updates()), 120, 0.1)

    report = until("available")
    check("A07 the window offers to install the package", report and report["buttons"][0] in ("Instalar", "Install") and report["blocked"] is None, report)
    updates(install=True)
    report = until("failed", "available", "ready")
    check("A04 permission refused: nothing changes", report["state"] != "ready" and box.version() == world.v_old, report)
    box.sh("rm /tmp/refuse")
    world.shelf.requests.clear()
    updates(install=True)
    report = until("ready", "failed")
    check("A07 with permission it is installed", report["state"] == "ready" and box.version() == world.v_new, report)
    check("A09 without downloading it twice", world.shelf.downloaded() == [], world.shelf.downloaded())
    asked = box.sh("cat /tmp/pkexec.log").stdout.decode().splitlines()
    check("A09 root is given a fixed command and no path", set(asked) == {"/usr/bin/nautaz update install-deb"}, asked)
    process.stdin.write('{"id":"bye","method":"shutdown"}\n')
    process.stdin.flush()
    check("A06 the window closes on request", wait_until(lambda: process.poll() is not None, 30))
    process.kill()


if __name__ == "__main__":
    sys.exit(main())
