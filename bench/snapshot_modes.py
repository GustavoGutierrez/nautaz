#!/usr/bin/env python3
"""Spec 024: bytes and tokens of the snapshot modes on local fixtures.

For each fixture (a 60-item catalog, a long form, an article and a virtual-list SPA) it
measures the daemon result of:

- `dom`: `snapshot` (default mode, limit 500)
- `ax`: `snapshot mode:"ax"` (limit 500)
- `ax-interactive`: `snapshot mode:"ax", interactiveOnly:true` (limit 500)
- `delta`: `snapshot mode:"ax", interactiveOnly:true, delta:true` after one small page
  change (a button toggles one element)
- `find`: `find {role:"button", name:...}` for one element
- `dom-100`/`ax-100`: latency with `limit:100` (spec 030 R1: `ax` within 2x `dom`)

Spec 036 R5: `crossOriginFrames` reports `dom`/`ax` with and without `crossOriginFrames:true`
on a page with 1 and with 4 cross-origin iframes (`localhost` vs `127.0.0.1`: OOPIFs), and
how many frame nodes came from the frames' own AX trees (`axFrameNodes`) or the DOM fill
(`domFillNodes`).

Spec 030 R2/P6: `order` compares the document order of the `ax` + `interactiveOnly` nodes
with a paint/box order (top-to-bottom, then left-to-right, like browser-use): how many
nodes change place and the share of inverted pairs. The bytes do not depend on the order.

and the MCP compact view of the same call (`nautaz mcp`, `observe`, default
`detail:"compact"`). Bytes are the compact JSON; tokens use `bench/tokenizers.py`
(`tiktoken:o200k_base` by default, a proxy, not Claude's tokenizer). Latency is the median
wall-clock of --runs calls (`medianMs`) and of the daemon's own `duration_ms`
(`engineMedianMs`, spec 030). Prints one JSON document on stdout.

Headless, never a window:
  export LD_LIBRARY_PATH=$PWD/target/debug
  env -u DISPLAY -u WAYLAND_DISPLAY python3 bench/snapshot_modes.py $PWD/target/debug/nautaz [--runs 3]
"""
import argparse
import json
import pathlib
import statistics
import sys
import time

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "examples"))
sys.path.insert(0, str(HERE))

from gate_common import Daemon, Fixture, Mcp, Session, wait_until  # noqa: E402
from tokenizers import make_tokenizer  # noqa: E402

TOGGLE = """<button id=toggle type=button onclick="
  const box = document.getElementById('flash');
  box.hidden = !box.hidden;">Toggle notice</button>
<div id=flash role=alert hidden>Saved</div>"""

ROWS = "".join(
    f'<li><a href="/item/{i}">Item number {i}</a> <span class="price">{i * 3} EUR</span>'
    f' <button type="button">Add {i}</button></li>'
    for i in range(1, 61)
)
CATALOG = f"""<!doctype html><meta charset="utf-8"><title>Catalog</title>
<header><nav><a href="/">Home</a> <a href="/about">About</a> <a href="/cart">Cart</a></nav></header>
<main><h1>Catalog</h1>{TOGGLE}
<form id="search" action="/search"><label>Query <input name="q" type="search"></label>
<label>Email <input name="email" type="email"></label>
<select name="sort"><option>Price</option><option>Name</option></select>
<button type="submit">Search</button></form>
<p>{"Lorem ipsum dolor sit amet, consectetur adipiscing elit. " * 40}</p>
<ul>{ROWS}</ul></main>"""

FIELDS = "".join(
    f'<div class="row"><label for="f{i}">Field {i}</label> <input id="f{i}" name="f{i}">'
    f' <small>Help text for field {i}, explaining what to type.</small></div>'
    for i in range(1, 81)
)
FORM = f"""<!doctype html><meta charset="utf-8"><title>Form</title>
<main><h1>Registration</h1>{TOGGLE}<form>{FIELDS}
<fieldset><legend>Plan</legend><label><input type=radio name=p> Free</label>
<label><input type=radio name=p> Pro</label></fieldset>
<label><input type=checkbox> Accept the terms</label>
<button type=submit>Register</button></form></main>"""

SECTIONS = "".join(
    f"<h2>Section {i}</h2>" + "".join(
        f"<p>{'Paragraph text about the topic, with enough words to look like an article. ' * 6}"
        f'<a href="#ref{i}-{j}">reference {i}.{j}</a></p>'
        for j in range(1, 6)
    )
    for i in range(1, 13)
)
ARTICLE = f"""<!doctype html><meta charset="utf-8"><title>Article</title>
<header><nav><a href="/">Home</a> <a href="/blog">Blog</a></nav></header>
<main><article><h1>A long article</h1>{TOGGLE}{SECTIONS}</article></main>
<footer><a href="/privacy">Privacy</a> <a href="/terms">Terms</a></footer>"""

SPA = """<!doctype html><meta charset="utf-8"><title>Virtual list</title>
<style>#viewport{height:600px;overflow:auto;position:relative} .row{height:32px}</style>
<main><h1>Messages</h1>TOGGLE
<div id=viewport role=list aria-label="Messages"><div id=spacer></div></div></main>
<script>
const total = 10000, height = 32, viewport = document.getElementById('viewport');
const spacer = document.getElementById('spacer');
spacer.style.height = (total * height) + 'px';
function render() {
  const first = Math.floor(viewport.scrollTop / height);
  for (const row of viewport.querySelectorAll('.row')) row.remove();
  for (let i = first; i < Math.min(total, first + 25); i++) {
    const row = document.createElement('div');
    row.className = 'row'; row.setAttribute('role', 'listitem');
    row.style.position = 'absolute'; row.style.top = (i * height) + 'px';
    row.innerHTML = `<span>Message ${i}</span> <button type=button>Open ${i}</button>`;
    viewport.append(row);
  }
}
viewport.addEventListener('scroll', render); render();
</script>""".replace("TOGGLE", TOGGLE)

FIXTURES = {
    "catalog": (CATALOG, "Add 42"),
    "form": (FORM, "Register"),
    "article": (ARTICLE, "Toggle notice"),
    "spa": (SPA, "Open 7"),
}

# Spec 036 R5: `crossOriginFrames` with 1 and 4 cross-origin iframes (another site:
# `localhost` vs `127.0.0.1`, so each one is an OOPIF with its own renderer).
FRAME_CHILD = """<!doctype html><meta charset="utf-8"><title>Widget</title>
<h2>Widget</h2><label>Code <input name="code"></label>
<button type="button">Apply</button> <button type="button">Reset</button>
<a href="#help">Help</a>"""


def frames_page(count, cross):
    frames = "".join(
        f'<iframe name="w{i}" src="{cross}/child?n={i}" style="width:300px;height:120px;border:0"></iframe>'
        for i in range(count)
    )
    return f"""<!doctype html><meta charset="utf-8"><title>Frames</title>
<main><h1>Embedded widgets</h1><button type="button">Toggle notice</button>
<p>{"Some text around the widgets. " * 10}</p>{frames}</main>"""


FRAME_COUNTS = (1, 4)


def size(value):
    return len(json.dumps(value, separators=(",", ":"), ensure_ascii=False).encode())


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    parser.add_argument("--runs", type=int, default=3)
    parser.add_argument("--tokenizer", default="tiktoken")
    args = parser.parse_args()
    tokenizer = make_tokenizer(args.tokenizer)
    session = Session(args.binary, "bench-snapshot-modes")
    report = {"tokenizer": tokenizer.describe(), "runs": args.runs, "fixtures": {}}
    try:
        fixture = Fixture({f"/{name}": page for name, (page, _) in FIXTURES.items()})
        daemon = Daemon(session, extra_args=["--headless"])
        assert daemon.ready()
        mcp = Mcp(daemon)
        space = daemon.create_space(1280, 800)
        for name, (_, target) in FIXTURES.items():
            daemon.goto(space, f"{fixture.base}/{name}")
            wait_until(lambda: daemon.call("find", {"space": space, "locator": {"text": "Toggle notice", "exact": True}})["total"] >= 1, timeout=5)
            calls = {
                "dom": {"limit": 500},
                "ax": {"mode": "ax", "limit": 500},
                "ax-interactive": {"mode": "ax", "interactiveOnly": True, "limit": 500},
                "dom-100": {"limit": 100},
                "ax-100": {"mode": "ax", "limit": 100},
            }
            rows = {}
            for label, params in calls.items():
                rows[label] = measure(daemon, mcp, tokenizer, "snapshot", {"space": space, **params}, args.runs)
            order = box_order(rows["ax-interactive"]["_result"]["nodes"])
            # delta: baseline, one small change, delta against it (one run: it mutates).
            base = daemon.call("snapshot", {"space": space, "mode": "ax", "interactiveOnly": True, "limit": 500})
            toggle = daemon.call("find", {"space": space, "locator": {"role": "button", "name": "Toggle notice"}})
            daemon.call("click", {"space": space, "ref": toggle["matches"][0]["ref"]})
            wait_until(lambda: daemon.call("find", {"space": space, "locator": {"role": "alert"}})["total"] == 1, timeout=3)
            rows["delta"] = measure(
                daemon, mcp, tokenizer, "snapshot",
                {"space": space, "mode": "ax", "interactiveOnly": True, "delta": True, "since": base["snapshotId"]},
                1,
            )
            rows["delta"]["baseline"] = "found" if "nodes" not in rows["delta"].pop("_result") else "missing"
            rows["find"] = measure(
                daemon, mcp, tokenizer, "find",
                {"space": space, "locator": {"role": "button", "name": target}}, args.runs,
            )
            for row in rows.values():
                row.pop("_result", None)
            report["fixtures"][name] = {"nodes": {"dom": rows["dom"].pop("total"), "ax": rows["ax"].pop("total"),
                                                  "ax-interactive": rows["ax-interactive"].pop("total")},
                                        "modes": rows, "order": order}
            for row in rows.values():
                row.pop("total", None)
        report["crossOriginFrames"] = cross_origin_frames(daemon, mcp, tokenizer, space, args.runs)
        mcp.close()
        daemon.shutdown()
        fixture.close()
    finally:
        session.cleanup()
    print(json.dumps(report, indent=2))


def cross_origin_frames(daemon, mcp, tokenizer, space, runs):
    """Spec 036 R5: cost of `crossOriginFrames` per mode with 1 and 4 OOPIFs."""
    child = Fixture({"/child": FRAME_CHILD})
    cross = child.base.replace("127.0.0.1", "localhost")
    host = Fixture({f"/frames{count}": frames_page(count, cross) for count in FRAME_COUNTS})
    out = {}
    try:
        for count in FRAME_COUNTS:
            daemon.goto(space, f"{host.base}/frames{count}")
            wait_until(lambda: len([f for f in daemon.call("frames", {"space": space}).get("frames", [])
                                    if f.get("crossOrigin")]) >= count, timeout=10)
            # Every frame painted its widget before measuring (the DOM fill sees them).
            wait_until(lambda: sum(1 for n in daemon.call("snapshot", {"space": space, "crossOriginFrames": True, "limit": 500})["nodes"]
                                   if n.get("crossOrigin") and n.get("name") == "Apply") >= count, timeout=10)
            calls = {
                "dom": {"limit": 500},
                "ax": {"mode": "ax", "limit": 500},
                "dom-frames": {"crossOriginFrames": True, "limit": 500},
                "ax-frames": {"mode": "ax", "crossOriginFrames": True, "limit": 500},
            }
            rows = {}
            for label, params in calls.items():
                rows[label] = measure(daemon, mcp, tokenizer, "snapshot", {"space": space, **params}, runs)
            ax_nodes = rows["ax-frames"]["_result"]["nodes"]
            rows["ax-frames"]["axFrameNodes"] = sum(1 for n in ax_nodes if n.get("crossOrigin") and "derivation" not in n)
            rows["ax-frames"]["domFillNodes"] = sum(1 for n in ax_nodes if n.get("derivation") == "dom-js")
            for row in rows.values():
                row.pop("_result", None)
                row.pop("total", None)
            out[f"frames{count}"] = rows
    finally:
        host.close()
        child.close()
    return out


def box_order(nodes):
    """Document order vs paint/box order (y, then x) of the same nodes."""
    document = [node["ref"] for node in nodes]
    boxed = [node["ref"] for node in sorted(nodes, key=lambda node: (node["rect"]["y"], node["rect"]["x"]))]
    position = {ref: index for index, ref in enumerate(boxed)}
    ranks = [position[ref] for ref in document]
    pairs = len(ranks) * (len(ranks) - 1) // 2
    inversions = sum(1 for i in range(len(ranks)) for j in range(i + 1, len(ranks)) if ranks[i] > ranks[j])
    return {
        "nodes": len(document),
        "moved": sum(1 for index, ref in enumerate(document) if boxed[index] != ref),
        "invertedPairs": round(inversions / pairs, 4) if pairs else 0.0,
    }


def measure(daemon, mcp, tokenizer, method, params, runs):
    latencies = []
    engine = []
    result = None
    for _ in range(runs):
        started = time.perf_counter()
        reply = daemon.raw(method, params)
        latencies.append((time.perf_counter() - started) * 1000)
        assert reply.get("ok") is True, (method, reply)
        result = reply["result"]
        # Spec 030: the daemon's own execution time, without the socket polling tick that
        # rounds the wall clock of a fast command up to ~10/20 ms.
        if isinstance(reply.get("duration_ms"), (int, float)):
            engine.append(reply["duration_ms"])
    raw = json.dumps(result, separators=(",", ":"), ensure_ascii=False)
    tool = {"action": method, **{k: v for k, v in params.items() if k != "locator"}}
    if method == "find":
        tool.update(params["locator"])
    if method == "snapshot" and params.get("delta"):
        # The MCP call would store another baseline; the compact view of this very result
        # is what the model reads, so compute it through a second identical delta.
        tool["since"] = params["since"]
    error, compact = mcp.tool("observe", tool)
    compact_text = json.dumps(compact, separators=(",", ":"), ensure_ascii=False)
    return {
        "bytes": len(raw.encode()),
        "tokens": tokenizer.count_text(raw),
        "mcpCompactBytes": None if error else len(compact_text.encode()),
        "mcpCompactTokens": None if error else tokenizer.count_text(compact_text),
        "medianMs": round(statistics.median(latencies), 1),
        "engineMedianMs": round(statistics.median(engine), 1) if engine else None,
        "total": result.get("total"),
        "_result": result,
    }


if __name__ == "__main__":
    main()
