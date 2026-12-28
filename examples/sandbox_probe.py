#!/usr/bin/env python3
"""What the kernel says about the sandbox of a browser's processes (spec 055, E18). Linux only.

    sudo python3 sandbox_probe.py processes PID           # PID and its descendants, as JSON
    python3 sandbox_probe.py firefox FOLDER               # what that Firefox says of itself

`processes` needs root: the processes of a browser do not let their own user look at them.
`firefox` starts the Firefox of FOLDER (the one with `firefox-bin`) with a disposable profile and
asks it for what about:support shows. Only the standard library: it is copied to test machines.
"""
import json
import os
import pathlib
import re
import socket
import subprocess
import sys
import tempfile
import time

NAMESPACES = ("user", "pid", "net")


def processes(root):
    proc, parents = pathlib.Path("/proc"), {}
    for entry in proc.iterdir():
        if entry.name.isdigit():
            try:
                parents[int(entry.name)] = int((entry / "stat").read_text().rsplit(")", 1)[1].split()[1])
            except OSError:
                continue
    family = [root]
    for pid in family:
        family += [child for child, parent in parents.items() if parent == pid]
    own = {name: os.readlink(f"/proc/1/ns/{name}") for name in NAMESPACES}
    found = []
    for pid in family:
        entry = proc / str(pid)
        try:
            words = [word.decode(errors="replace") for word in (entry / "cmdline").read_bytes().split(b"\0") if word]
            status = dict(re.findall(r"(?m)^(\w+):\s*(.*)$", (entry / "status").read_text()))
            kind = next((word[7:] for word in words if word.startswith("--type=")), None)
            if kind is None and "-contentproc" in " ".join(words):
                # The helpers that its fork server makes have their whole line in one word.
                kind = words[-1].split()[-1]
            if re.match(r"nautaz-r\d+$", (entry / "comm").read_text()):
                # Chromium's pages keep the command line of their zygote; Nautaz names them.
                kind = "renderer"
            found.append({
                "pid": pid, "exe": os.readlink(entry / "exe"), "type": kind or "main",
                "namespaces": [name for name in NAMESPACES if os.readlink(entry / "ns" / name) != own[name]],
                "root": os.readlink(entry / "root"), "seccomp": int(status["Seccomp"]),
                "filters": int(status.get("Seccomp_filters", 0)), "noNewPrivs": status["NoNewPrivs"] == "1",
                "capabilities": int(status["CapEff"], 16), "uid": int(status["Uid"].split()[1]),
                "apparmor": (entry / "attr/current").read_text().strip("\n\0"),
            })
        except OSError:
            continue  # It ended while we looked.
    return found


class Marionette:
    """Firefox's own test protocol: JSON with its length in front."""

    def __init__(self, port):
        self.stream = socket.create_connection(("127.0.0.1", port), 20).makefile("rwb")
        self.number = 0
        self.read()

    def read(self):
        digits = b""
        while (byte := self.stream.read(1)) != b":":
            if not byte:
                raise EOFError("Firefox closed the connection")
            digits += byte
        return json.loads(self.stream.read(int(digits)))

    def call(self, name, **parameters):
        self.number += 1
        body = json.dumps([0, self.number, name, parameters]).encode()
        self.stream.write(b"%d:%s" % (len(body), body))
        self.stream.flush()
        _, _, error, result = self.read()
        if error:
            raise RuntimeError(error)
        return result


ABOUT = """
const settings = Cc["@mozilla.org/sandbox/sandbox-settings;1"].getService(Ci.mozISandboxSettings);
const known = name => { try { return Services.sysinfo.getProperty(name); } catch (e) { return null; } };
const result = {effectiveContentLevel: settings.effectiveContentSandboxLevel,
                configuredContentLevel: Services.prefs.getIntPref("security.sandbox.content.level")};
for (const name of ["hasSeccompBPF", "hasSeccompTSync", "hasUserNamespaces", "hasPrivilegedUserNamespaces",
                    "canSandboxContent", "canSandboxMedia"]) result[name] = known(name);
return result;
"""


def firefox(folder):
    with tempfile.TemporaryDirectory(prefix="nautaz-probe-") as profile:
        with socket.socket() as free:
            free.bind(("127.0.0.1", 0))
            port = free.getsockname()[1]
        (pathlib.Path(profile) / "user.js").write_text(
            f'user_pref("marionette.port", {port});\nuser_pref("app.update.enabled", false);\n'
            'user_pref("datareporting.policy.dataSubmissionEnabled", false);\n')
        process = subprocess.Popen([f"{folder}/firefox", "--headless", "--no-remote", "--profile", profile, "--marionette",
                                    "--remote-allow-system-access", "about:blank"], stdout=subprocess.DEVNULL,
                                   stderr=subprocess.DEVNULL, env={**os.environ, "HOME": profile, "MOZ_CRASHREPORTER_DISABLE": "1",
                                        "MOZ_REMOTE_ALLOW_SYSTEM_ACCESS": "1"})
        try:
            for _ in range(100):
                try:
                    browser = Marionette(port)
                    break
                except OSError:
                    time.sleep(0.2)
            else:
                raise TimeoutError("Firefox did not open its test port")
            browser.call("WebDriver:NewSession")
            browser.call("Marionette:SetContext", value="chrome")
            return browser.call("WebDriver:ExecuteScript", script=ABOUT, args=[])["value"]
        finally:
            process.terminate()
            process.wait(20)


if __name__ == "__main__":
    action, argument = sys.argv[1:]
    print(json.dumps(processes(int(argument)) if action == "processes" else firefox(argument)))
