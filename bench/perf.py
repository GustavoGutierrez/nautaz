#!/usr/bin/env python3
"""F48 (partial): latency per command, CPU and RSS per process tree, headless vs display.

Scripted and deterministic (no model). For every mode, run and space count it starts a
fresh `nautaz --service` (stdin transport, one JSON line per request), serves the public
corpus from `bench/server.py` on 127.0.0.1 and repeats the same command sequence on
each corpus page:

  navigate -> wait(load) -> snapshot -> screenshot(viewport) -> click -> scrollBy -> status

Measured per command: client round trip (`rttMs`, perf_counter around the stdin/stdout
exchange) and the engine time the host reports (`duration_ms`). Failures are kept and
counted, never dropped. A sampler thread reads /proc every 100 ms for the whole process
tree (browser + zygotes + renderers + GPU/utility): summed RSS (peak and mean), PSS when
`smaps_rollup` is readable, process count, and CPU time (utime+stime of live processes
plus cutime/cstime of the browser for reaped helpers) over the measured window.

Modes: `headless` removes DISPLAY/WAYLAND_DISPLAY (F43 native headless); `display` uses
the existing DISPLAY (default `:1`), never Xephyr/Xvfb. A mode that cannot run is
reported as not run with the reason.

Usage:
  cargo build --locked --features cef-engine
  python3 bench/perf.py --binary $PWD/target/debug/nautaz --runs 3 --spaces 1,4 \\
      --json bench/results/<date>-s3-perf.json --markdown docs/benchmarks-s3-perf.md
"""
import argparse
import datetime
import json
import os
import pathlib
import platform
import queue
import shutil
import statistics
import subprocess
import sys
import tempfile
import threading
import time

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "bench"))
from server import CorpusServer  # noqa: E402

PAGES = ["/login", "/search/", "/wizard/", "/table", "/app", "/consent", "/long", "/frame/"]
CLK = os.sysconf("SC_CLK_TCK")
PAGE_SIZE_KB = os.sysconf("SC_PAGE_SIZE") // 1024



def checkout_relative(path):
    """Checkout-relative path, so published results carry no local home directory."""
    root = pathlib.Path(__file__).resolve().parent.parent
    resolved = pathlib.Path(path).resolve()
    try:
        return "./" + str(resolved.relative_to(root))
    except ValueError:
        return resolved.name

def tree(root):
    children = {}
    for entry in pathlib.Path("/proc").iterdir():
        if not entry.name.isdecimal():
            continue
        try:
            fields = (entry / "stat").read_text().rsplit(")", 1)[1].split()
        except OSError:
            continue
        children.setdefault(int(fields[1]), []).append(int(entry.name))
    out, stack = [root], [root]
    while stack:
        for child in children.get(stack.pop(), []):
            out.append(child)
            stack.append(child)
    return out


def kind(pid):
    try:
        argv = pathlib.Path(f"/proc/{pid}/cmdline").read_bytes().split(b"\0")
    except OSError:
        return "gone"
    for arg in argv:
        if arg.startswith(b"--type="):
            return arg[7:].decode(errors="replace")
    return "browser"


class Sampler(threading.Thread):
    def __init__(self, root, interval=0.1):
        super().__init__(daemon=True)
        self.root = root
        self.interval = interval
        self.stop = threading.Event()
        self.samples = []
        self.cpu = {}

    def snapshot(self):
        rss = pss = 0
        count = 0
        by_kind = {}
        ticks = 0
        for pid in tree(self.root):
            try:
                fields = pathlib.Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
                statm = pathlib.Path(f"/proc/{pid}/statm").read_text().split()
            except OSError:
                continue
            count += 1
            used = int(fields[11]) + int(fields[12])
            if pid == self.root:
                used += int(fields[13]) + int(fields[14])
            ticks += used
            self.cpu[pid] = max(self.cpu.get(pid, 0), used)
            kb = int(statm[1]) * PAGE_SIZE_KB
            rss += kb
            k = kind(pid)
            by_kind[k] = by_kind.get(k, 0) + kb
            try:
                for line in pathlib.Path(f"/proc/{pid}/smaps_rollup").read_text().splitlines():
                    if line.startswith("Pss:"):
                        pss += int(line.split()[1])
                        break
            except OSError:
                pass
        return {"t": time.monotonic(), "rssKb": rss, "pssKb": pss, "processes": count, "byKindKb": by_kind, "ticks": ticks}

    def run(self):
        while not self.stop.is_set():
            self.samples.append(self.snapshot())
            self.stop.wait(self.interval)


class Host:
    def __init__(self, binary, env):
        self.process = subprocess.Popen([str(binary), "--service"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                        stderr=subprocess.DEVNULL, text=True, bufsize=1, env=env)
        self.replies = queue.Queue()
        self.counter = 0
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self):
        for line in self.process.stdout:
            try:
                self.replies.put(json.loads(line))
            except ValueError:
                pass

    def call(self, method, params=None, timeout=60):
        self.counter += 1
        request = {"id": str(self.counter), "method": method}
        if params is not None:
            request["params"] = params
        start = time.perf_counter()
        self.process.stdin.write(json.dumps(request) + "\n")
        self.process.stdin.flush()
        reply = self.replies.get(timeout=timeout)
        rtt = (time.perf_counter() - start) * 1000
        assert reply["id"] == request["id"], reply
        return reply, rtt

    def close(self):
        try:
            self.call("shutdown", timeout=20)
        except Exception:  # noqa: BLE001 - best effort, the wait below decides
            pass
        try:
            return self.process.wait(timeout=30)
        except subprocess.TimeoutExpired:
            self.process.kill()
            return self.process.wait()


def environment(mode, session, display):
    env = os.environ.copy()
    env["LD_LIBRARY_PATH"] = str(BINARY.parent) + (":" + env["LD_LIBRARY_PATH"] if env.get("LD_LIBRARY_PATH") else "")
    env["HOME"] = str(session / "home")
    env["TMPDIR"] = str(session / "tmp")
    env["NAUTAZ_ARTIFACTS"] = str(session / "artifacts")
    env.pop("NAUTAZ_PROFILE", None)
    env.pop("NAUTAZ_HEADLESS", None)
    if mode == "headless":
        env.pop("DISPLAY", None)
        env.pop("WAYLAND_DISPLAY", None)
    else:
        env["DISPLAY"] = display
    return env


def run_once(mode, spaces, base, display):
    session = pathlib.Path(tempfile.mkdtemp(prefix=f"nautaz-perf-{mode}-"))
    for sub in ("home", "tmp", "artifacts"):
        (session / sub).mkdir()
    host = Host(BINARY, environment(mode, session, display))
    records = []

    def record(method, page, reply, rtt):
        records.append({
            "method": method, "page": page, "ok": reply.get("ok") is True, "rttMs": round(rtt, 3),
            "engineMs": reply.get("duration_ms"), "error": None if reply.get("ok") else (reply.get("error") or {}).get("code"),
        })
        return reply

    caps, _ = host.call("capabilities")
    actual = caps.get("result", {}).get("display", {}).get("mode")
    sampler = Sampler(host.process.pid)
    sampler.samples.append(sampler.snapshot())
    sampler.start()
    started = time.monotonic()
    ids = []
    for _ in range(spaces):
        reply, rtt = host.call("space.create", {"viewport": {"width": 1280, "height": 800}})
        record("space.create", "-", reply, rtt)
        if reply.get("ok"):
            ids.append(reply["result"]["space"])
    for page in PAGES:
        for space in ids:
            url = base + page
            record("navigate", page, *host.call("navigate", {"space": space, "url": url}))
            record("wait", page, *host.call("wait", {"space": space, "condition": {"kind": "load"}, "timeoutMs": 15000}))
            snap = record("snapshot", page, *host.call("snapshot", {"space": space}))
            record("screenshot", page, *host.call("screenshot", {"space": space}))
            # Click the first interactive node by ref (F22) so the click has a real target.
            nodes = (snap.get("result") or {}).get("nodes", [])
            target = next((n for n in nodes if n.get("ref") and n.get("role") in ("textbox", "button", "link", "checkbox", "combobox")), None)
            if target:
                record("click", page, *host.call("click", {"space": space, "ref": target["ref"], "revision": snap["result"]["revision"]}))
            record("scrollBy", page, *host.call("scrollBy", {"space": space, "dy": 400}))
            record("status", page, *host.call("status", {"space": space}))
    window = time.monotonic() - started
    sampler.stop.set()
    sampler.join()
    final = sampler.snapshot() if host.process.poll() is None else sampler.samples[-1]
    rc = host.close()
    shutil.rmtree(session, ignore_errors=True)
    first = sampler.samples[0]
    cpu_s = max(0, final["ticks"] - first["ticks"]) / CLK
    peak = max(sampler.samples, key=lambda s: s["rssKb"])
    rss = [s["rssKb"] for s in sampler.samples]
    pss = [s["pssKb"] for s in sampler.samples if s["pssKb"]]
    return {
        "mode": mode, "reportedMode": actual, "spaces": spaces, "exitCode": rc, "windowS": round(window, 3),
        "cpuSeconds": round(cpu_s, 3), "cpuPercentOneCore": round(100 * cpu_s / window, 1) if window else None,
        "rssPeakMb": round(peak["rssKb"] / 1024, 1), "rssMeanMb": round(statistics.mean(rss) / 1024, 1),
        "pssPeakMb": round(max(pss) / 1024, 1) if pss else None,
        "processesPeak": max(s["processes"] for s in sampler.samples),
        "rssByKindAtPeakMb": {k: round(v / 1024, 1) for k, v in sorted(peak["byKindKb"].items())},
        "samples": len(sampler.samples), "commands": records,
        "failures": [r for r in records if not r["ok"]],
    }


def pct(values, q):
    values = sorted(values)
    if not values:
        return None
    index = min(len(values) - 1, max(0, round(q * (len(values) - 1))))
    return values[index]


def aggregate(runs):
    out = {}
    for run in runs:
        if run.get("notRun"):
            continue
        key = f"{run['mode']}/{run['spaces']}"
        bucket = out.setdefault(key, {"runs": 0, "commands": {}, "cpuSeconds": [], "cpuPercent": [], "rssPeakMb": [],
                                      "rssMeanMb": [], "pssPeakMb": [], "processesPeak": [], "failures": 0, "total": 0})
        bucket["runs"] += 1
        for field, source in (("cpuSeconds", "cpuSeconds"), ("cpuPercent", "cpuPercentOneCore"), ("rssPeakMb", "rssPeakMb"),
                              ("rssMeanMb", "rssMeanMb"), ("pssPeakMb", "pssPeakMb"), ("processesPeak", "processesPeak")):
            if run.get(source) is not None:
                bucket[field].append(run[source])
        for record in run["commands"]:
            bucket["total"] += 1
            stats = bucket["commands"].setdefault(record["method"], {"rtt": [], "engine": [], "fail": 0, "n": 0, "errors": {}})
            stats["n"] += 1
            if record["ok"]:
                stats["rtt"].append(record["rttMs"])
                if record["engineMs"] is not None:
                    stats["engine"].append(record["engineMs"])
            else:
                stats["fail"] += 1
                stats["errors"][f"{record['error']}@{record['page']}"] = stats["errors"].get(f"{record['error']}@{record['page']}", 0) + 1
                bucket["failures"] += 1
    for bucket in out.values():
        for stats in bucket["commands"].values():
            for name in ("rtt", "engine"):
                values = stats.pop(name)
                stats[name] = {"median": round(statistics.median(values), 2) if values else None,
                               "p95": round(pct(values, 0.95), 2) if values else None,
                               "min": round(min(values), 2) if values else None,
                               "max": round(max(values), 2) if values else None}
        for field in ("cpuSeconds", "cpuPercent", "rssPeakMb", "rssMeanMb", "pssPeakMb", "processesPeak"):
            values = bucket[field]
            bucket[field] = {"median": statistics.median(values), "min": min(values), "max": max(values)} if values else None
    return out


def fmt(stat, key="median"):
    if not stat or stat.get(key) is None:
        return "—"
    return f"{stat['median']} ({stat['min']}–{stat['max']})" if "min" in stat else str(stat[key])


def markdown(meta, agg, runs):
    lines = ["| Modo/espacios | Corridas | Comandos | Fallos | CPU s | CPU % (1 núcleo) | RSS pico MB | RSS medio MB | PSS pico MB | Procesos pico |",
             "|---|---|---|---|---|---|---|---|---|---|"]
    for key, b in sorted(agg.items()):
        lines.append(f"| {key} | {b['runs']} | {b['total']} | {b['failures']} | {fmt(b['cpuSeconds'])} | {fmt(b['cpuPercent'])} | "
                     f"{fmt(b['rssPeakMb'])} | {fmt(b['rssMeanMb'])} | {fmt(b['pssPeakMb'])} | {fmt(b['processesPeak'])} |")
    lines += ["", "Latencia por comando en ms: mediana / p95 de ida y vuelta (cliente) y del motor (`duration_ms`).", "",
              "| Modo/espacios | Comando | n | Fallos (código@página) | RTT mediana | RTT p95 | Motor mediana | Motor p95 |", "|---|---|---|---|---|---|---|---|"]
    for key, b in sorted(agg.items()):
        for method, s in b["commands"].items():
            errors = ", ".join(f"{k}×{v}" for k, v in sorted(s["errors"].items()))
            lines.append(f"| {key} | `{method}` | {s['n']} | {s['fail']}{' (' + errors + ')' if errors else ''} | {s['rtt']['median']} | {s['rtt']['p95']} | "
                         f"{s['engine']['median']} | {s['engine']['p95']} |")
    not_run = [r for r in runs if r.get("notRun")]
    if not_run:
        lines += ["", "No ejecutado: " + "; ".join(f"{r['mode']}: {r['notRun']}" for r in not_run)]
    return "\n".join(lines) + "\n"


def git_commit():
    try:
        sha = subprocess.run(["git", "-C", str(ROOT), "rev-parse", "--short", "HEAD"], capture_output=True, text=True).stdout.strip()
        dirty = bool(subprocess.run(["git", "-C", str(ROOT), "status", "--porcelain"], capture_output=True, text=True).stdout.strip())
        return sha, dirty
    except OSError:
        return None, None


def main():
    global BINARY
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--binary", default=str(ROOT / "target" / "debug" / "nautaz"))
    parser.add_argument("--runs", type=int, default=3)
    parser.add_argument("--spaces", default="1", help="comma-separated space counts, e.g. 1,4")
    parser.add_argument("--modes", default="headless,display")
    parser.add_argument("--display", default=os.environ.get("DISPLAY") or ":1")
    parser.add_argument("--port", type=int, default=8765)
    parser.add_argument("--json")
    parser.add_argument("--markdown")
    args = parser.parse_args()
    BINARY = pathlib.Path(args.binary).resolve()
    if not BINARY.is_file():
        raise SystemExit(f"binary not found: {BINARY}")
    server = CorpusServer(args.port)
    base = f"http://127.0.0.1:{args.port}"
    runs = []
    try:
        for mode in args.modes.split(","):
            if mode == "display" and not pathlib.Path(f"/tmp/.X11-unix/X{args.display.lstrip(':').split('.')[0]}").exists():
                runs.append({"mode": mode, "notRun": f"X display {args.display} not available"})
                continue
            for spaces in [int(s) for s in args.spaces.split(",")]:
                for index in range(args.runs):
                    print(f"run mode={mode} spaces={spaces} #{index + 1}", flush=True)
                    try:
                        result = run_once(mode, spaces, base, args.display)
                    except Exception as error:  # noqa: BLE001 - a crashed run is a recorded failure
                        result = {"mode": mode, "spaces": spaces, "notRun": f"run crashed: {type(error).__name__}: {error}"}
                    result["run"] = index + 1
                    runs.append(result)
                    if not result.get("notRun"):
                        print(f"  cpu {result['cpuSeconds']} s, rss peak {result['rssPeakMb']} MB, "
                              f"failures {len(result['failures'])}/{len(result['commands'])}", flush=True)
    finally:
        server.close()
    sha, dirty = git_commit()
    meta = {
        "date": datetime.date.today().isoformat(), "commit": sha, "dirty": dirty, "binary": checkout_relative(BINARY),
        "os": f"{platform.system()} {platform.release()} {platform.machine()}", "cpus": os.cpu_count(),
        "python": platform.python_version(), "pages": PAGES, "viewport": "1280x800", "runs": args.runs,
        "sequence": ["navigate", "wait(load)", "snapshot", "screenshot", "click", "scrollBy", "status"],
        "sampleIntervalMs": 100, "clkTck": CLK,
    }
    agg = aggregate(runs)
    if args.json:
        pathlib.Path(args.json).write_text(json.dumps({"meta": meta, "aggregate": agg, "runs": runs}, indent=1, ensure_ascii=False))
    table = markdown(meta, agg, runs)
    if args.markdown:
        pathlib.Path(args.markdown).write_text(table)
    print(table)


if __name__ == "__main__":
    main()
