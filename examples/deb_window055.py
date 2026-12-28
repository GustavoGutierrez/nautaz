#!/usr/bin/env python3
"""Inside the machine of e2e_s3_deb_vm055.py: opens the installed window on a virtual display and
presses a button of its update card. Prints the last report of `ui.updates` as JSON."""
import itertools
import json
import os
import subprocess
import sys
import time

process = subprocess.Popen(["xvfb-run", "-a", "-s", "-screen 0 1280x800x24", "sh", "-c", "exec nautaz --no-socket 2>/tmp/run/window.err"],
                           stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, bufsize=1,
                           env={k: v for k, v in os.environ.items() if k != "NAUTAZ_NO_UPDATE_CHECK"})
counter = itertools.count()


def updates(**params):
    name = f"u{next(counter)}"
    process.stdin.write(json.dumps({"id": name, "method": "ui.updates", "params": params}) + "\n")
    for line in process.stdout:
        if line.startswith("{") and json.loads(line).get("id") == name:
            return json.loads(line)["result"]
    sys.exit(open("/tmp/run/window.err").read()[-1500:])


def until(states, seconds):
    limit = time.monotonic() + seconds
    while (report := updates())["state"] not in states and time.monotonic() < limit:
        time.sleep(0.2)
    return report


updates(check=True)
report = until(("available",), 60)
if report["state"] == "available":
    updates(**{sys.argv[1]: True})
    time.sleep(1)
    report = until(("ready", "failed", "available"), 400)
print(json.dumps(report))
process.stdin.write('{"id":"bye","method":"shutdown"}\n')
try:
    process.wait(30)
except subprocess.TimeoutExpired:
    process.kill()
