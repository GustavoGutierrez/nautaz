"""A disposable Ubuntu virtual machine for tests that a container cannot do (spec 055, E18).

A container shares the kernel of the host, and with it the AppArmor rules about user namespaces.
Here QEMU runs inside a Docker container that is given /dev/kvm: nothing is installed or changed
on the host. The disk is Ubuntu's own cloud image, checked against its SHA256SUMS; the port of
SSH is only on 127.0.0.1, and the SSH key is made for each machine.

    from ubuntu_vm import Machine
    with Machine(folder, "24.04") as vm:
        vm.sh("uname -r", user="root")
"""
import os
import pathlib
import re
import shlex
import subprocess
import time
import uuid

RELEASES = {"22.04": "jammy", "24.04": "noble"}
TOOLS = "nautaz-vm-test"
DOCKERFILE = """FROM ubuntu:24.04
RUN apt-get update -qq && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq \\
    --no-install-recommends qemu-system-x86 qemu-utils genisoimage && rm -rf /var/lib/apt/lists/*
"""
USER = "tester"
# Of a machine that only this computer can reach and that lives for minutes.
PASSWORD = "nautaz-test"


def run(*command, **options):
    done = subprocess.run([str(part) for part in command], capture_output=True, text=True, check=False, **options)
    assert done.returncode == 0, (command, done.stdout[-1000:], done.stderr[-2000:])
    return done.stdout.strip()


def image(cache, release):
    """The cloud image, downloaded once and checked every time."""
    name = RELEASES[release]
    folder, file = cache / name, f"{name}-server-cloudimg-amd64.img"
    base = f"https://cloud-images.ubuntu.com/{name}/current"
    if not (folder / file).exists():
        folder.mkdir(parents=True, exist_ok=True)
        run("curl", "-fsSL", "-o", folder / "SHA256SUMS", f"{base}/SHA256SUMS")
        run("curl", "-fsSL", "-o", folder / f"{file}.part", f"{base}/{file}")
        (folder / f"{file}.part").rename(folder / file)
    run("sha256sum", "-c", "--ignore-missing", "SHA256SUMS", cwd=folder)
    return folder / file


class Machine:
    def __init__(self, folder, release, cache=None, memory=6144, cpus=6):
        self.folder, self.release = pathlib.Path(folder).resolve() / f"vm-{release}", release
        self.name = f"nautaz-vm-{uuid.uuid4().hex[:8]}"
        self.memory, self.cpus = memory, cpus
        self.cache = pathlib.Path(cache or self.folder.parent / "images").resolve()

    def docker(self, *arguments, options=()):
        kvm = os.stat("/dev/kvm").st_gid
        return run("docker", "run", "--rm", "--user", f"{os.getuid()}:{os.getgid()}", "--group-add", kvm, *options,
                   "-v", f"{self.folder}:/vm", "-v", f"{self.disk.parent}:/image:ro", TOOLS, *arguments)

    def __enter__(self):
        self.disk = image(self.cache, self.release)
        self.folder.mkdir(parents=True)
        run("docker", "build", "-q", "-t", TOOLS, "-", input=DOCKERFILE)
        run("ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-C", "nautaz-vm", "-f", self.folder / "key")
        key = (self.folder / "key.pub").read_text().strip()
        (self.folder / "meta-data").write_text(f"instance-id: {self.name}\nlocal-hostname: nautaz-vm\n")
        (self.folder / "user-data").write_text(f"""#cloud-config
disable_root: false
ssh_pwauth: false
package_update: false
users:
  - name: {USER}
    groups: [sudo]
    shell: /bin/bash
    lock_passwd: false
    ssh_authorized_keys: ["{key}"]
  - name: root
    ssh_authorized_keys: ["{key}"]
chpasswd: {{expire: false, users: [{{name: {USER}, password: {PASSWORD}, type: text}}]}}
""")
        self.docker("genisoimage", "-quiet", "-o", "/vm/seed.iso", "-V", "cidata", "-J", "-r", "/vm/user-data", "/vm/meta-data")
        self.docker("qemu-img", "create", "-q", "-f", "qcow2", "-F", "qcow2", "-b", f"/image/{self.disk.name}", "/vm/disk.qcow2", "20G")
        self.docker("qemu-system-x86_64", "-enable-kvm", "-cpu", "host", "-smp", self.cpus, "-m", self.memory, "-display", "none",
                    "-serial", "file:/vm/console.log", "-drive", "file=/vm/disk.qcow2,if=virtio,cache=unsafe",
                    "-drive", "file=/vm/seed.iso,if=virtio,format=raw,readonly=on", "-device", "virtio-net,netdev=n",
                    "-netdev", "user,id=n,hostfwd=tcp::2222-:22",
                    options=["-d", "--name", self.name, "--device", "/dev/kvm", "-p", "127.0.0.1::2222"])
        try:
            self.port = re.search(r":(\d+)$", run("docker", "port", self.name, "2222/tcp"))[1]
            self.wait()
        except BaseException:
            self.__exit__()
            raise
        return self

    def __exit__(self, *_):
        subprocess.run(["docker", "rm", "-f", self.name], capture_output=True, check=False)
        for name in ("disk.qcow2", "seed.iso", "key", "key.pub"):
            (self.folder / name).unlink(missing_ok=True)

    def wait(self):
        for _ in range(90):
            if self.ssh(["true"], "root", timeout=10).returncode == 0:
                break
            time.sleep(2)
        else:
            raise TimeoutError(f"the machine did not start: {self.folder / 'console.log'}")
        self.sh("cloud-init status --wait >/dev/null || true", user="root", timeout=300)

    def command(self, user=USER, *options):
        """`ssh` with nothing of the configuration, keys or known hosts of who runs the test."""
        return ["ssh", "-F", "/dev/null", "-i", str(self.folder / "key"), "-p", self.port, "-o", "IdentitiesOnly=yes",
                "-o", "IdentityAgent=none", "-o", "StrictHostKeyChecking=no", "-o", f"UserKnownHostsFile={self.folder}/hosts",
                "-o", "LogLevel=ERROR", "-o", "ConnectTimeout=8", *options, f"{user}@127.0.0.1"]

    def ssh(self, words, user=USER, timeout=300, options=(), **more):
        try:
            return subprocess.run([*self.command(user, *options), *words], capture_output=True, text=True, timeout=timeout, **more)
        except subprocess.TimeoutExpired as late:
            return subprocess.CompletedProcess(late.cmd, 124, str(late.stdout or ""), f"no answer in {timeout} s")

    def try_sh(self, script, user=USER, **options):
        return self.ssh([f"bash -c {shlex.quote(script)}"], user, **options)

    def sh(self, script, user=USER, **options):
        done = self.try_sh(script, user, **options)
        assert done.returncode == 0, (script, done.stdout[-1500:], done.stderr[-2500:])
        return done.stdout.strip()

    def put(self, *paths, to, user=USER):
        """Copies files and folders into the machine, links resolved."""
        for path in map(pathlib.Path, paths):
            tar = subprocess.Popen(["tar", "-C", path.parent, "-chf", "-", path.name], stdout=subprocess.PIPE)
            done = subprocess.run([*self.command(user), f"mkdir -p {to} && tar -xf - -C {to}"], stdin=tar.stdout, check=False)
            assert done.returncode == 0 and tar.wait() == 0, path
