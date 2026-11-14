#!/usr/bin/env python3
"""Minimal reproductions of the engine findings reported in docs/benchmarks-s2.md.

Each check prints REPRO (the behaviour is present) or NOT-REPRODUCED. It does not fix
anything and does not fail the process; it documents behaviour of the current binary.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug DISPLAY=${DISPLAY:-:1}
  python3 bench/repro_findings.py [--binary target/debug/nautaz]
"""
import argparse
import pathlib
import sys

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "examples"))
sys.path.insert(0, str(HERE))

from gate_common import Daemon, Mcp, Session  # noqa: E402
from server import CorpusServer  # noqa: E402


def report(name, present, detail):
    print(f"{'REPRO' if present else 'NOT-REPRODUCED'}  {name}\n    {detail}")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--binary", default=str(HERE.parent / "target" / "debug" / "nautaz"))
    parser.add_argument("--port", type=int, default=8765)
    args = parser.parse_args()
    session = Session(args.binary, "bench-repro")
    server = CorpusServer(args.port)
    daemon = Daemon(session)
    try:
        assert daemon.ready(), daemon.stderr_path.read_text()
        space = daemon.create_space(1280, 800)

        # E1: snapshot `value` is cut at 500 chars (and `name` at 200) with no per-node marker.
        daemon.goto(space, server.base + "/miniwob/miniwob/scroll-text.html?seed=1")
        daemon.call("wait", {"space": space, "condition": {"kind": "selector", "selector": "body[data-bench-ready]"}, "timeoutMs": 5000})
        snap = daemon.call("snapshot", {"space": space, "scope": "#area", "includeValues": True, "limit": 5})
        area = next(n for n in snap["nodes"] if n.get("tag") == "textarea")
        value, name = area.get("value") or "", area.get("name") or ""
        markers = sorted(k for k in area if "trunc" in k.lower())
        report("E1 silent truncation of snapshot value/name",
               len(value) == 500 and len(name) == 200 and not markers,
               f"value len={len(value)} name len={len(name)} node truncation keys={markers} "
               f"snapshot.truncated={snap.get('truncated')}")

        # E2 (gap G1): an attribute write on one element renews every ref, even unrelated ones.
        daemon.goto(space, server.base + "/miniwob/miniwob/click-checkboxes.html?seed=1")
        daemon.call("wait", {"space": space, "condition": {"kind": "selector", "selector": "body[data-bench-ready]"}, "timeoutMs": 5000})
        first = daemon.call("snapshot", {"space": space, "role": "checkbox"})
        boxes = first["nodes"]
        daemon.call("click", {"space": space, "ref": boxes[0]["ref"], "revision": first["revision"]})
        ok, second_click = daemon.try_call("click", {"space": space, "ref": boxes[1]["ref"], "revision": first["revision"]})
        ok_norev, _ = daemon.try_call("click", {"space": space, "ref": boxes[1]["ref"]})
        again = daemon.call("snapshot", {"space": space, "role": "checkbox"})
        report("E2 one data-attribute write (MiniWoB click marker) invalidates all refs",
               not ok and not ok_norev,
               f"2nd click with old ref -> {second_click}; without revision ok={ok_norev}; refs "
               f"{[n['ref'] for n in boxes][:3]}... -> {[n['ref'] for n in again['nodes']][:3]}... "
               f"revision {first['revision']} -> {again['revision']}")

        # E3: click by ref outside the viewport -> generic COMMAND_ERROR, no scroll into view.
        daemon.goto(space, server.base + "/long")
        snap = daemon.call("snapshot", {"space": space, "role": "button"})
        button = next(n for n in snap["nodes"] if n["name"] == "Confirmar lectura")
        ok, error = daemon.try_call("click", {"space": space, "ref": button["ref"], "revision": snap["revision"]})
        report("E3 click by off-viewport ref returns untyped COMMAND_ERROR",
               not ok and error.get("code") == "COMMAND_ERROR",
               f"rect.y={button['rect']['y']} -> {error}")

        # E4: `wait load` can match before the first paint; an immediate screenshot gets NO_FRAME.
        mcp = Mcp(daemon)
        hits = 0
        for attempt in range(10):
            fresh = daemon.create_space(1280, 800)
            mcp.tool("act", {"action": "navigate", "space": fresh, "url": server.base + "/table"})
            mcp.tool("observe", {"action": "wait", "space": fresh, "condition": {"kind": "load"}, "timeoutMs": 8000})
            is_error, body = mcp.tool("observe", {"action": "screenshot", "space": fresh})
            hits += bool(is_error and body.get("error", {}).get("code") == "NO_FRAME")
            daemon.call("space.close", {"space": fresh})
        mcp.close()
        report("E4 screenshot right after `wait load` on a fresh space returns NO_FRAME",
               hits > 0, f"{hits}/10 fresh spaces (MCP, no delay between calls)")
    finally:
        daemon.shutdown()
        server.close()
        session.cleanup()


if __name__ == "__main__":
    main()
