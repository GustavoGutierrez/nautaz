#!/usr/bin/env python3
"""Gate UC15: search and read on a local fixture search engine, without screenshots.

Open the fixture search page, type the query, submit with Enter, wait by text (results
are rendered by JS after a delay, so `load` alone is not enough) and read the top-N
results from the snapshot DOM. No `screenshot` command is sent at any point. Also
covers an empty-result query and a `plan` running the same flow in one call.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug DISPLAY=${DISPLAY:-:1}
  python3 examples/gate_s2_search.py $PWD/target/debug/nautaz
"""
import html
import json

from gate_common import Daemon, Fixture, find_node, run_gate

CORPUS = [
    ("Rust ownership explained", "Borrowing and lifetimes in Rust."),
    ("Chromium Embedded Framework", "CEF embeds Chromium in native apps."),
    ("Rust async runtimes", "Tokio, smol and executors."),
    ("Browser automation for agents", "Refs, snapshots and waits."),
    ("Rust error handling", "Result, ? and thiserror."),
    ("Unix domain sockets", "Local IPC with file permissions."),
    ("Rust macros by example", "Declarative macro_rules!."),
]

HOME = """<!doctype html><meta charset="utf-8"><title>Buscador local</title>
<form action="/search" method="get" role="search">
<input name="q" aria-label="Buscar" autofocus><button>Buscar</button></form>"""


def search(_handler, query):
    q = query.get("q", "")
    hits = [item for item in CORPUS if all(word in item[0].lower() for word in q.lower().split())]
    data = json.dumps([{"title": t, "snippet": s} for t, s in hits])
    page = f"""<!doctype html><meta charset="utf-8"><title>{html.escape(q)} - Buscador local</title>
<p id="state">Buscando…</p><ol id="results"></ol>
<script>
const hits = {data};
setTimeout(() => {{
  const list = document.getElementById('results');
  for (const [i, hit] of hits.entries()) {{
    const li = document.createElement('li');
    li.innerHTML = '<a href="/doc/' + i + '"></a><span class="snippet"></span>';
    li.querySelector('a').textContent = hit.title;
    li.querySelector('.snippet').textContent = hit.snippet;
    list.appendChild(li);
  }}
  document.getElementById('state').textContent = hits.length ? hits.length + ' resultados' : 'Sin resultados';
}}, 700);
</script>"""
    return 200, {"Content-Type": "text/html; charset=utf-8"}, page


def read_top(d, space, n):
    snap = d.call("snapshot", {"space": space, "scope": "#results", "role": "link", "limit": n})
    return [node["name"] for node in snap["nodes"]], snap


def body(session, r):
    fx = Fixture({"/": HOME, "/search": search})
    d = Daemon(session)
    assert d.ready(), d.stderr_path.read_text()
    space = d.create_space(1000, 700)
    sent = []
    original_call = d.call

    def tracking_call(method, params=None, ok=True, timeout=40):
        sent.append(method)
        return original_call(method, params, ok, timeout)

    d.call = tracking_call
    try:
        start = d.goto(space, fx.base + "/")
        d.call("type", {"space": space, "text": "rust"})
        d.call("press", {"space": space, "key": "Enter"})
        # `wait load` right after Enter can match the previous, already loaded document;
        # wait for the URL first, then for load.
        d.call("wait", {"space": space, "condition": {"kind": "url", "url": "/search", "mode": "contains"}, "timeoutMs": 8000})
        early = d.call("wait", {"space": space, "condition": {"kind": "load"}, "timeoutMs": 8000})
        early_names, _ = read_top(d, space, 3)
        r.check("UC15 load alone precedes JS results (wait by text is needed)", early["matched"] and early_names == [],
                {"names": early_names})
        waited = d.call("wait", {"space": space, "condition": {"kind": "text", "text": "resultados"}, "timeoutMs": 8000})
        r.check("UC15 wait by text matched", waited["matched"] is True and waited["kind"] == "text", waited)
        status = d.status(space)
        r.check("UC15 Enter navigated to the results page",
                status["navigationId"] > start["navigationId"] and status["url"] == fx.base + "/search?q=rust"
                and status["title"] == "rust - Buscador local", status)
        names, snap = read_top(d, space, 3)
        expected = [t for t, _ in CORPUS if "rust" in t.lower()][:3]
        r.check("UC15 top-3 result titles read from the DOM snapshot", names == expected, {"got": names, "want": expected})
        r.check("UC15 snapshot reports more results than read (bounded)", snap["total"] == 4 and snap["truncated"] is True,
                {"total": snap["total"], "truncated": snap["truncated"]})
        r.check("UC15 snapshot is DOM-derived", snap.get("derivation") in (None, "dom-js"), snap.get("derivation"))
        items = d.call("snapshot", {"space": space, "scope": "#results", "role": "listitem", "limit": 3})
        snippets_ok = all(
            any(s in (node.get("name") or "") for _, s in CORPUS) for node in items["nodes"]
        )
        r.check("UC15 list items carry snippet text", len(items["nodes"]) == 3 and snippets_ok,
                [n.get("name") for n in items["nodes"]])
        state_node = d.call("snapshot", {"space": space, "text": "resultados"})
        r.check("UC15 result count text readable", find_node(state_node, name="4 resultados") is not None
                or any("4 resultados" in (n.get("name") or "") for n in state_node["nodes"]),
                [n.get("name") for n in state_node["nodes"]])

        # Empty result query.
        d.goto(space, fx.base + "/")
        d.call("type", {"space": space, "text": "zzznada"})
        d.call("press", {"space": space, "key": "Enter"})
        none = d.call("wait", {"space": space, "condition": {"kind": "text", "text": "Sin resultados"}, "timeoutMs": 8000})
        empty_names, _ = read_top(d, space, 3)
        r.check("UC15 empty query: wait by text + zero results", none["matched"] and empty_names == [], empty_names)

        # Same flow as a single plan.
        plan = d.call("plan", {
            "space": space,
            "deadlineMs": 20000,
            "variables": {"base": fx.base, "q": "rust async"},
            "steps": [
                {"op": "navigate", "url": "${base}/"},
                {"op": "wait", "condition": {"kind": "load"}},
                {"op": "type", "text": "${q}"},
                {"op": "press", "key": "Enter"},
                {"op": "wait", "condition": {"kind": "url", "url": "/search", "mode": "contains"}},
                {"op": "wait", "condition": {"kind": "text", "text": "resultados"}},
                {"op": "snapshot", "scope": "#results", "role": "link", "limit": 5, "as": "top"},
            ],
        })
        top = json.loads(plan["variables"].get("top", "{}")) if plan.get("completed") else {}
        r.check("UC15 plan completes the search flow", plan.get("completed") is True, plan.get("planError"))
        r.check("UC15 plan snapshot variable holds the single expected result",
                [n["name"] for n in top.get("nodes", [])] == ["Rust async runtimes"], top.get("nodes"))
        r.check("UC15 no screenshot command was used", "screenshot" not in sent, sent)
    finally:
        d.call = original_call
        d.shutdown()
        fx.close()


if __name__ == "__main__":
    run_gate("uc15-search", body)
