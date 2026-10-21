#!/usr/bin/env python3
"""Persistent session driver for tools that cannot keep a pipe open between calls.

Closing the engine's stdin (EOF) shuts the app down, so a one-shot `echo ... | nautaz`
loses every space. This driver owns the process and bridges two plain files:

  <dir>/in.cmd   append one JSON command per line (use send.sh)
  <dir>/o.out    engine responses, one JSON per line
  <dir>/o.err    engine stderr

Usage (run it in the background, e.g. with `&` or the agent's background mode):
  LD_LIBRARY_PATH=target/debug NAUTAZ_ARTIFACTS=$PWD/artifacts \
    python3 examples/session_driver.py target/debug/nautaz /path/to/session-dir [--service]

Stops when the engine exits (send {"id":"x","method":"shutdown"}).
"""
import pathlib, subprocess, sys, time

if len(sys.argv) < 3:
    sys.exit(__doc__)
binary, session = sys.argv[1], pathlib.Path(sys.argv[2])
session.mkdir(parents=True, exist_ok=True)
cmd = session / "in.cmd"
cmd.write_text("")
(session / "o.out").write_text("")
p = subprocess.Popen(
    [binary] + sys.argv[3:],
    stdin=subprocess.PIPE,
    stdout=open(session / "o.out", "w"),
    stderr=open(session / "o.err", "w"),
    text=True,
    bufsize=1,
)
pos = 0
while p.poll() is None:
    with open(cmd) as f:
        f.seek(pos)
        chunk = f.read()
        pos = f.tell()
    for line in chunk.splitlines():
        if line.strip():
            p.stdin.write(line + "\n")
            p.stdin.flush()
    time.sleep(0.1)
sys.exit(p.returncode)
