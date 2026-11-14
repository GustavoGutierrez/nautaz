#!/usr/bin/env python3
"""Run every S2 gate (`examples/gate_s2_*.py`) sequentially and print a summary table.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug DISPLAY=${DISPLAY:-:1}
  python3 examples/gate_s2_all.py $PWD/target/debug/nautaz [--runs N] [--json results.json]

Each run writes per-gate counts and items to the JSON file (default: a temp file).
Exit code is 1 when any gate has a FAIL in any run.
"""
import argparse
import json
import os
import pathlib
import subprocess
import sys
import tempfile
import time

GATES = [
    "gate_s2_keyboard.py",
    "gate_s2_parallel.py",
    "gate_s2_search.py",
    "gate_s2_dom.py",
    "gate_s2_spa_ws.py",
    "gate_s2_secrets.py",
    "gate_s2_cancel_lease.py",
    "gate_s2_crash.py",
    "gate_s2_parity.py",
]


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    parser.add_argument("--runs", type=int, default=1)
    parser.add_argument("--json")
    args = parser.parse_args()
    here = pathlib.Path(__file__).resolve().parent
    out = pathlib.Path(args.json) if args.json else pathlib.Path(tempfile.mkstemp(suffix=".json")[1])
    all_runs = []
    failed = False
    for run in range(1, args.runs + 1):
        result_file = out.with_suffix(f".run{run}.json")
        result_file.unlink(missing_ok=True)
        env = dict(os.environ, NAUTAZ_GATE_RESULTS=str(result_file))
        timings = {}
        for gate in GATES:
            print(f"\n=== run {run} :: {gate} ===", flush=True)
            started = time.monotonic()
            code = subprocess.call([sys.executable, str(here / gate), args.binary], env=env, timeout=600)
            timings[gate] = round(time.monotonic() - started, 1)
            failed = failed or code != 0
        data = json.loads(result_file.read_text()) if result_file.exists() else {}
        all_runs.append({"run": run, "gates": data, "seconds": timings})
    out.write_text(json.dumps(all_runs, indent=2, ensure_ascii=False))
    print("\n| run | gate | PASS | FAIL | GAP |")
    print("|---|---|---|---|---|")
    for item in all_runs:
        for gate, value in item["gates"].items():
            c = value["counts"]
            print(f"| {item['run']} | {gate} | {c['PASS']} | {c['FAIL']} | {c['GAP']} |")
    print(f"\nresults: {out}")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
