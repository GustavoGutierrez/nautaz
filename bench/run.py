#!/usr/bin/env python3
"""S2 token and control benchmark: scripted policies over a public local corpus.

Measures what would enter a model's context (tool catalog or skill, task prompt, every request,
every response and every image) for four deterministic policies (A baseline, B snapshot+refs,
C plan, D act) over both transports (CLI and MCP). It measures SCRIPTED POLICIES, not model
behaviour: no LLM is called (see `live_model_policy` for the documented, unrun hook).

Usage:
  cargo build --locked --features cef-engine
  export LD_LIBRARY_PATH=$PWD/target/debug DISPLAY=${DISPLAY:-:1}
  python3 bench/run.py --runs 3 --tokenizer tiktoken --json bench-out.json --markdown bench-out.md
  # official Claude token counts (only when ANTHROPIC_API_KEY is set):
  python3 bench/run.py --runs 3 --tokenizer tiktoken --tokenizer anthropic-count-tokens --json out.json
"""
import argparse
import datetime
import json
import pathlib
import platform
import re
import statistics
import subprocess
import sys
import time
import traceback

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parent
sys.path.insert(0, str(ROOT / "examples"))
sys.path.insert(0, str(HERE))

from gate_common import Daemon, Session, wait_until  # noqa: E402
from server import CorpusServer  # noqa: E402
from tasks import STRATEGIES, TASKS, Ctx, StrategyError, VISION  # noqa: E402
from miniwob_tasks import MINIWOB_TASKS, READY as MINIWOB_READY, reward_of  # noqa: E402
from tokenizers import make_tokenizer  # noqa: E402
from transports import CliTransport, McpTransport, NotApplicable  # noqa: E402

SKILL = ROOT / ".agents" / "skills" / "nautaz-browser" / "SKILL.md"
MINIWOB_COMMIT = "33c3b4ddef8c6eb67c57a29663d844b1eda7e614"
NA_MCP_ACT = "MCP no expone F54 act (la tool `act` reenvía comandos directos)"


def live_model_policy(model_client, prompt, fixed_context, transport):
    """Hook for live-model runs (documented, NOT run by this harness).

    A live run would loop: send `fixed_context` + `prompt` + the transcript so far to a model,
    parse one tool call (CLI command or MCP tool call), execute it with `transport.call()`, append
    the exact request/response/image items, and stop when the model answers. Token counts would
    then come from the provider's `usage` fields instead of a tokenizer. Not implemented on
    purpose: this benchmark must stay reproducible without credentials or paid APIs.
    """
    raise NotImplementedError("live-model runs are out of scope; see docs/benchmarks-s2.md")


# ---------------------------------------------------------------- metrics


def measure(record, tokenizer):
    """Token/byte metrics for one run under one tokenizer."""
    fixed = sum(tokenizer.count_text(text) for text in record["fixedTexts"].values())
    prompt = tokenizer.count_text(record["prompt"])
    out_tokens = in_resp = img_tokens = images = 0
    context = fixed + prompt
    cumulative = context  # invocation 0 reads fixed + prompt
    for step in record["stepObjects"]:
        req = tokenizer.count_text(step.request)
        resp = tokenizer.count_text(step.response)
        img = sum(tokenizer.count_image(i["png"], i["width"], i["height"]) for i in step.images)
        out_tokens += req
        in_resp += resp
        img_tokens += img
        images += len(step.images)
        context += req + resp + img
        cumulative += context  # the next invocation re-reads the whole transcript (no cache)
    return {
        "fixedTokens": fixed,
        "promptTokens": prompt,
        "outputTokens": out_tokens,
        "responseTokens": in_resp,
        "imageTokens": img_tokens,
        "images": images,
        "inputTokensUnique": fixed + prompt + in_resp + img_tokens,
        "inputTokensCumulativeNoCache": cumulative,
    }


def summary(values):
    values = [v for v in values if v is not None]
    if not values:
        return None
    return {"median": statistics.median(values), "min": min(values), "max": max(values)}


# ---------------------------------------------------------------- versions


def _relative(path):
    """Checkout-relative path, so published results carry no local home directory."""
    resolved = pathlib.Path(path).resolve()
    try:
        return "./" + str(resolved.relative_to(ROOT))
    except ValueError:
        return resolved.name


def versions(binary, tokenizers):
    def git(*args):
        try:
            return subprocess.run(["git", *args], cwd=ROOT, capture_output=True, text=True).stdout.strip()
        except OSError:
            return "unknown"

    lock = (ROOT / "Cargo.lock").read_text()
    cef = re.search(r'name = "cef"\nversion = "([^"]+)"', lock)
    archive = pathlib.Path(binary).parent / "archive.json"  # written by the CEF build next to libcef.so
    cef_dir = [json.loads(archive.read_text()).get("name", "unknown")] if archive.is_file() else []
    return {
        "commit": git("rev-parse", "--short", "HEAD"),
        "dirty": bool(git("status", "--porcelain")),
        "cefCrate": cef.group(1) if cef else "unknown",
        "cefBinary": cef_dir[0] if cef_dir else "unknown",
        "binary": _relative(binary),
        "python": platform.python_version(),
        "platform": platform.platform(),
        "tokenizers": [t.describe() for t in tokenizers],
        "date": datetime.datetime.now().astimezone().isoformat(timespec="seconds"),
    }


# ---------------------------------------------------------------- runner


def miniwob_reset(daemon, server, space, task, run_index, countdown):
    """Out-of-band episode reset (not counted): open the seeded task and read the utterance."""
    url = f"{server.base}/miniwob/miniwob/{task['miniwob']}.html?seed={run_index}" + ("&countdown=1" if countdown else "")
    daemon.goto(space, url)
    daemon.call("wait", {"space": space, "condition": MINIWOB_READY, "timeoutMs": 10000})
    utterance = wait_until(lambda: (server.events("miniwob-utterance") or [None])[-1], timeout=5.0)
    if not utterance:
        raise RuntimeError(f"MiniWoB utterance not reported for {task['miniwob']}")
    return utterance


def _failing(message):
    def policy(_ctx):
        raise StrategyError(message)
    return policy


def run_one(daemon, server, transport, task, strategy, policy, run_index, fixed_texts, countdown=False):
    space = daemon.create_space(1280, 800)
    server.reset()
    ctx = Ctx(transport, space, server.base)
    if task.get("miniwob"):
        try:
            ctx.utterance = miniwob_reset(daemon, server, space, task, run_index, countdown)
        except (AssertionError, RuntimeError) as error:  # reset failure = recorded failure
            ctx.utterance = ""
            policy = _failing(f"episode reset failed: {error}")
        ctx.oracle = lambda **query: daemon.call("snapshot", {"space": space, **query})
        prompt = task["prompt"].format(task=task["miniwob"], utterance=ctx.utterance) + f" Espacio: {space}."
    else:
        prompt = task["prompt"].format(base=server.base) + f" Espacio: {space}."
    record = {
        "task": task["id"], "strategy": strategy, "transport": transport.name, "run": run_index,
        "prompt": prompt, "fixedTexts": fixed_texts, "answer": None, "exception": None,
    }
    started = time.monotonic()
    try:
        record["answer"] = policy(ctx)
    except (StrategyError, NotApplicable, AssertionError, KeyError, IndexError, TypeError) as error:
        record["exception"] = f"{type(error).__name__}: {error}"
    except Exception as error:  # noqa: BLE001 - a crash is a recorded failure, never hidden
        record["exception"] = f"{type(error).__name__}: {error}"
        traceback.print_exc()
    record["wallMs"] = round((time.monotonic() - started) * 1000, 1)

    def verify(method):
        return daemon.call(method, {"space": space})

    def check():
        return task["check"](record["answer"], server, verify)

    success = check()
    if success is False and record["exception"] is None:
        # page-side `/report` beacons are async: give them up to 2 s to arrive
        success = check() if wait_until(lambda: check() is not False, timeout=2.0) else False
    if record["exception"] is not None:
        success = False
    record["success"] = success
    if task.get("miniwob"):
        record["miniwobSeed"] = run_index
        record["miniwobUtterance"] = ctx.utterance
        record["miniwobReward"] = reward_of(server)
    record["stepObjects"] = ctx.steps
    record["steps"] = [s.as_dict() for s in ctx.steps]
    record["calls"] = len(ctx.steps)
    record["errors"] = sum(1 for s in ctx.steps if s.error)
    record["errorCodes"] = [s.error for s in ctx.steps if s.error]
    secret = task.get("secret")
    record["secretLeaks"] = sum(1 for s in ctx.steps if secret and secret in s.response) if secret else 0
    record["requestBytes"] = sum(len(s.request.encode()) for s in ctx.steps)
    record["responseBytes"] = sum(len(s.response.encode()) for s in ctx.steps)
    record["imageBytes"] = sum(i["bytes"] for s in ctx.steps for i in s.images)
    record["fixedBytes"] = sum(len(t.encode()) for t in fixed_texts.values())
    record["promptBytes"] = len(prompt.encode())
    try:
        daemon.call("space.close", {"space": space})
    except AssertionError:
        pass
    return record


def aggregate(records, tokenizer_names):
    groups = {}
    for r in records:
        groups.setdefault((r["task"], r["strategy"], r["transport"]), []).append(r)
    out = []
    for (task, strategy, transport), runs in groups.items():
        if runs[0].get("na"):
            out.append({"task": task, "strategy": strategy, "transport": transport, "na": runs[0]["na"]})
            continue
        row = {
            "task": task, "strategy": strategy, "transport": transport, "runs": len(runs),
            "success": sum(1 for r in runs if r["success"] is True),
            "notScored": sum(1 for r in runs if r["success"] is None),
            "failures": sum(1 for r in runs if r["success"] is False),
            "exceptions": [r["exception"] for r in runs if r["exception"]],
            "errorCodes": sorted({c for r in runs for c in r["errorCodes"]}),
            "secretLeaks": sum(r["secretLeaks"] for r in runs),
        }
        for key in ("calls", "errors", "wallMs", "requestBytes", "responseBytes", "imageBytes", "fixedBytes"):
            row[key] = summary([r[key] for r in runs])
        for name in tokenizer_names:
            row[name] = {
                key: summary([r["tokens"][name][key] for r in runs])
                for key in runs[0]["tokens"][name]
            }
        out.append(row)
    return out


def totals(records, tokenizer_names, exclude=()):
    """Per (strategy, transport): per-run sums over the applicable tasks, then median/min/max."""
    by = {}
    for r in records:
        if r.get("na") or r["task"] in exclude:
            continue
        by.setdefault((r["strategy"], r["transport"]), {}).setdefault(r["run"], []).append(r)
    out = []
    for (strategy, transport), runs in sorted(by.items()):
        sums = []
        for rs in runs.values():
            entry = {
                "tasks": len(rs),
                "calls": sum(r["calls"] for r in rs),
                "errors": sum(r["errors"] for r in rs),
                "success": sum(1 for r in rs if r["success"] is True),
                "notScored": sum(1 for r in rs if r["success"] is None),
                "failures": sum(1 for r in rs if r["success"] is False),
                "wallMs": sum(r["wallMs"] for r in rs),
            }
            for name in tokenizer_names:
                for key in ("outputTokens", "inputTokensUnique", "inputTokensCumulativeNoCache", "imageTokens", "images"):
                    entry[f"{name}:{key}"] = sum(r["tokens"][name][key] for r in rs)
            sums.append(entry)
        row = {"strategy": strategy, "transport": transport, "runs": len(sums)}
        for key in sums[0]:
            row[key] = summary([s[key] for s in sums])
        out.append(row)
    return out


# ---------------------------------------------------------------- markdown


def fmt(stat, digits=0):
    if stat is None:
        return "-"
    med, lo, hi = stat["median"], stat["min"], stat["max"]
    f = (lambda v: f"{v:.{digits}f}") if digits else (lambda v: f"{int(round(v))}")
    return f(med) if lo == hi else f"{f(med)} ({f(lo)}–{f(hi)})"


def markdown(meta, fixed, rows, total_sections, tok, task_list):
    lines = []
    lines.append(f"Tokenizer: `{tok}`. Celdas: mediana (mín–máx) de {meta['runs']} corridas.\n")
    lines.append("### Contexto fijo\n")
    lines.append("| Elemento | Bytes | Tokens |")
    lines.append("|---|---:|---:|")
    for name, item in fixed.items():
        lines.append(f"| {name} | {item['bytes']} | {item['tokens'][tok]} |")
    lines.append("")
    lines.append("### Totales por estrategia y transporte\n")
    for title, table in total_sections:
        lines.append(f"**{title}**\n")
        lines.append("| Estrategia | Transporte | Tareas | Llamadas | Errores | Éxitos | No puntuadas | Fallos | "
                     "Tokens salida | Tokens entrada únicos | Entrada acumulada sin caché | Imágenes | Tokens imagen (est.) | Tiempo ms |")
        lines.append("|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|")
        for r in table:
            lines.append(
                f"| {r['strategy']} | {r['transport']} | {fmt(r['tasks'])} | {fmt(r['calls'])} | {fmt(r['errors'])} | "
                f"{fmt(r['success'])} | {fmt(r['notScored'])} | {fmt(r['failures'])} | {fmt(r[tok + ':outputTokens'])} | "
                f"{fmt(r[tok + ':inputTokensUnique'])} | {fmt(r[tok + ':inputTokensCumulativeNoCache'])} | "
                f"{fmt(r[tok + ':images'])} | {fmt(r[tok + ':imageTokens'])} | {fmt(r['wallMs'])} |")
        lines.append("")
    lines.append("### Resultados por tarea\n")
    for task in task_list:
        lines.append(f"#### {task['id']} — {task['title']}\n")
        lines.append("| Estr. | Transp. | Éxito | Llamadas | Errores | Tokens salida | Tokens respuesta | Imágenes | "
                     "Tokens imagen (est.) | Entrada única | Entrada acumulada | Bytes pet./resp. | Tiempo ms | Notas |")
        lines.append("|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|---|")
        for r in rows:
            if r["task"] != task["id"]:
                continue
            if r.get("na"):
                lines.append(f"| {r['strategy']} | {r['transport']} | n/a | | | | | | | | | | | {r['na']} |")
                continue
            t = r[tok]
            ok = f"{r['success']}/{r['runs']}"
            if r["notScored"]:
                ok += f" ({r['notScored']} n/p)"
            notes = []
            if r["errorCodes"]:
                notes.append("errores: " + ", ".join(f"`{c}`" for c in r["errorCodes"]))
            if r["exceptions"]:
                notes.append("fallo: " + r["exceptions"][0][:140].replace("|", "/"))
            if r["secretLeaks"]:
                notes.append(f"secreto en respuesta ×{r['secretLeaks']}")
            lines.append(
                f"| {r['strategy']} | {r['transport']} | {ok} | {fmt(r['calls'])} | {fmt(r['errors'])} | "
                f"{fmt(t['outputTokens'])} | {fmt(t['responseTokens'])} | {fmt(t['images'])} | {fmt(t['imageTokens'])} | "
                f"{fmt(t['inputTokensUnique'])} | {fmt(t['inputTokensCumulativeNoCache'])} | "
                f"{fmt(r['requestBytes'])} / {fmt(r['responseBytes'])} | {fmt(r['wallMs'])} | {'; '.join(notes)} |")
        lines.append("")
    return "\n".join(lines)


# ---------------------------------------------------------------- main


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--binary", default=str(ROOT / "target" / "debug" / "nautaz"))
    parser.add_argument("--runs", type=int, default=3)
    parser.add_argument("--tokenizer", action="append", help="tiktoken | anthropic-count-tokens (repeatable)")
    parser.add_argument("--tasks", help="comma-separated task ids or prefixes (e.g. T1,T4)")
    parser.add_argument("--strategies", default="A,B,C,D")
    parser.add_argument("--transports", default="cli,mcp")
    parser.add_argument("--port", type=int, default=8765)
    parser.add_argument("--json", help="write full results (per run and aggregates)")
    parser.add_argument("--markdown", help="write the results tables (first tokenizer)")
    parser.add_argument("--keep", action="store_true", help="keep the session dir (PNG evidence)")
    parser.add_argument("--suite", default="corpus,miniwob", help="corpus (own fixtures), miniwob, or both")
    parser.add_argument("--miniwob-countdown", action="store_true",
                        help="keep MiniWoB's 1 s countdown display (rewrites the DOM every second)")
    parser.add_argument("--strict-refs", action="store_true",
                        help="send `revision` with every ref (strict mode, the pre-spec-007 policies)")
    args = parser.parse_args()
    if args.strict_refs:
        import tasks as task_module

        task_module.STRICT_REFS = True

    tokenizers = []
    for spec in args.tokenizer or ["tiktoken"]:
        try:
            tokenizers.append(make_tokenizer(spec))
        except RuntimeError as error:  # anthropic without a key: skipped, and said so
            print(f"tokenizer {spec} skipped: {error}", file=sys.stderr)
    if not tokenizers:
        raise SystemExit("no tokenizer available")
    names = [t.name for t in tokenizers]
    strategies = args.strategies.split(",")
    transports_wanted = args.transports.split(",")
    suites = args.suite.split(",")
    pool = (TASKS if "corpus" in suites else []) + (MINIWOB_TASKS if "miniwob" in suites else [])
    tasks = [t for t in pool if not args.tasks or any(t["id"].startswith(p) for p in args.tasks.split(","))]

    session = Session(args.binary, "bench")
    server = CorpusServer(args.port)
    daemon = Daemon(session)
    records = []
    try:
        assert daemon.ready(), daemon.stderr_path.read_text()
        transports = []
        if "cli" in transports_wanted:
            transports.append(CliTransport(daemon))
        mcp = McpTransport(daemon)  # always started: its tools/list is the measured catalog
        if "mcp" in transports_wanted:
            transports.append(mcp)
        skill_text = SKILL.read_text()
        catalog_text = mcp.catalog
        fixed_items = {"skill": skill_text, "catalog": catalog_text}
        for run_index in range(1, args.runs + 1):
            for task in tasks:
                for strategy in strategies:
                    policy = task["policies"].get(strategy)
                    for transport in transports:
                        base = {"task": task["id"], "strategy": strategy, "transport": transport.name, "run": run_index}
                        if isinstance(policy, str) or policy is None:
                            records.append({**base, "na": policy or "sin política"})
                            continue
                        if strategy == "D" and transport.name == "mcp":
                            records.append({**base, "na": NA_MCP_ACT})
                            continue
                        fixed_texts = transport.fixed_context(skill_text, catalog_text)
                        record = run_one(daemon, server, transport, task, strategy, policy, run_index, fixed_texts,
                                         args.miniwob_countdown)
                        record["tokens"] = {t.name: measure(record, t) for t in tokenizers}
                        status = {True: "OK", False: "FAIL", None: "N/P"}[record["success"]]
                        print(f"run {run_index} {task['id']:<13} {strategy} {transport.name:<3} {status:<4} "
                              f"calls={record['calls']:<3} err={record['errors']} wall={record['wallMs']:.0f}ms "
                              f"{record['exception'] or ''}", flush=True)
                        records.append(record)
        mcp.close()
    finally:
        daemon.shutdown()
        server.close()
        session.cleanup(keep=args.keep)

    for r in records:
        r.pop("stepObjects", None)
        r.pop("fixedTexts", None)
        if r.get("answer") == VISION:
            r["answer"] = "vision-required"
    fixed = {
        name: {"bytes": len(text.encode()), "tokens": {t.name: t.count_text(text) for t in tokenizers}}
        for name, text in fixed_items.items()
    }
    meta = {**versions(args.binary, tokenizers), "runs": args.runs, "strategies": STRATEGIES,
            "transports": [t.name for t in transports], "corpusPort": server.port,
            "suites": suites, "miniwobCountdown": args.miniwob_countdown, "strictRefs": args.strict_refs,
            "miniwobCommit": MINIWOB_COMMIT}
    rows = aggregate(records, names)
    own = [r for r in records if not r["task"].startswith("MW-")]
    mw = [r for r in records if r["task"].startswith("MW-")]
    sections = []
    if own:
        sections.append(("Corpus propio: tareas comunes a las cuatro estrategias (T1–T7, T9)",
                         totals(own, names, exclude=("T8-resources",))))
        sections.append(("Corpus propio: todas las tareas aplicables (A y B incluyen T8)", totals(own, names)))
    if mw:
        sections.append((f"MiniWoB++ ({len({r['task'] for r in mw})} tareas, semilla = nº de corrida)", totals(mw, names)))
    result = {"meta": meta, "fixedContext": fixed, "aggregates": rows,
              "totals": {title: table for title, table in sections}, "runs": records}
    if args.json:
        pathlib.Path(args.json).write_text(json.dumps(result, indent=2, ensure_ascii=False, default=str))
        print("json:", args.json)
    text = markdown(meta, fixed, rows, sections, names[0], tasks)
    if args.markdown:
        pathlib.Path(args.markdown).write_text(text)
        print("markdown:", args.markdown)
    failures = sum(1 for r in records if not r.get("na") and r["success"] is False)
    print(f"\nconfigs run: {sum(1 for r in records if not r.get('na'))}, failures: {failures}")


if __name__ == "__main__":
    main()
