#!/usr/bin/env python3
"""Gate: CLI vs MCP parity on the same small flow.

One daemon; the same flow runs once through `nautaz cli` (one process per request)
and once through `nautaz mcp` (stdio JSON-RPC), each in its own space:
create -> navigate -> wait load -> snapshot(role textbox) -> fill by ref ->
press Enter -> wait url -> wait text -> status -> click empty area (NO_TARGET) ->
type without focus (NO_FOCUS) -> plan -> close.
Results are normalised (space ids, ports, timings, refs removed) and compared step by
step. Error codes must match; CLI must exit non-zero exactly when MCP sets isError.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug DISPLAY=${DISPLAY:-:1}
  python3 examples/gate_s2_parity.py $PWD/target/debug/nautaz
"""
import html
import json

from gate_common import Daemon, Fixture, Mcp, find_node, run_gate

FORM = """<!doctype html><meta charset="utf-8"><title>Parity form</title>
<form action="/done"><input id="q" name="q" aria-label="Query"></form><p style="height:400px"></p>"""


def done(_h, query):
    q = html.escape(query.get("q", ""))
    return 200, {"Content-Type": "text/html; charset=utf-8"}, f"<!doctype html><title>Done {q}</title><p>Thanks {q}</p>"


def normalise(step, ok, value, base):
    """Keep only fields that must be equal across interfaces."""
    if not ok:
        return {"ok": False, "code": value.get("code") or value.get("error", {}).get("code")}
    out = {"ok": True}
    if step == "navigate":
        out["accepted"] = value.get("accepted")
    elif step.startswith("wait"):
        out.update(matched=value.get("matched"), kind=value.get("kind"), url=(value.get("url") or "").replace(base, "BASE"))
    elif step == "snapshot":
        out["nodes"] = [(n.get("tag"), n.get("role"), n.get("name"), n.get("path")) for n in value.get("nodes", [])]
        out["count"] = value.get("count")
    elif step in ("fill", "click"):
        out["target"] = (value.get("target") or {}).get("path")
        out["focusAfter"] = ((value.get("focus") or {}).get("after") or {}).get("path")
    elif step == "press":
        out["accepted"] = value.get("accepted")
    elif step == "status":
        out.update(phase=value.get("phase"), url=value.get("url", "").replace(base, "BASE"), title=value.get("title"),
                   navigationId=value.get("navigationId"), canGoBack=value.get("canGoBack"))
    elif step == "plan":
        out.update(completed=value.get("completed"), steps=[(s.get("op"), s.get("ok")) for s in value.get("steps", [])])
    elif step == "close":
        out["closing"] = value.get("closing")
    return out


def body(session, r):
    fx = Fixture({"/form": FORM, "/done": done})
    d = Daemon(session)
    assert d.ready(), d.stderr_path.read_text()
    mcp = Mcp(d)
    try:
        exit_codes = []

        def via_cli(step, method, params):
            rc, reply = d.cli(method, params)
            ok = reply.get("ok") is True
            exit_codes.append((step, rc, ok))
            return ok, reply.get("result") if ok else reply.get("error")

        def via_mcp(step, tool, args):
            is_error, body_ = mcp.tool(tool, args)
            if is_error:
                return False, body_.get("error", body_)
            return True, body_

        cli_space = d.cli("space.create", {"viewport": {"width": 800, "height": 600}})[1]["result"]["space"]
        err, created = mcp.tool("workspace", {"action": "create", "viewport": {"width": 800, "height": 600}})
        mcp_space = created["space"]
        r.check("parity: both interfaces create a space", bool(cli_space) and bool(mcp_space) and not err, created)

        def run(kind):
            space = cli_space if kind == "cli" else mcp_space
            out = {}

            def step(name, cli_method, cli_params, tool, tool_args):
                if kind == "cli":
                    out[name] = via_cli(name, cli_method, cli_params)
                else:
                    out[name] = via_mcp(name, tool, tool_args)
                return out[name]

            step("navigate", "navigate", {"space": space, "url": fx.base + "/form"},
                 "act", {"action": "navigate", "space": space, "url": fx.base + "/form"})
            step("wait-load", "wait", {"space": space, "condition": {"kind": "load"}, "timeoutMs": 8000},
                 "observe", {"action": "wait", "space": space, "condition": {"kind": "load"}, "timeoutMs": 8000})
            step("wait-input", "wait", {"space": space, "condition": {"kind": "selector", "selector": "#q"}, "timeoutMs": 4000},
                 "observe", {"action": "wait", "space": space, "condition": {"kind": "selector", "selector": "#q"}, "timeoutMs": 4000})
            ok, snap = step("snapshot", "snapshot", {"space": space, "role": "textbox"},
                            "observe", {"action": "snapshot", "space": space, "role": "textbox"})
            node = find_node(snap, path="input#q") if ok else None
            ref = {"ref": node["ref"], "revision": snap["revision"]} if node else {}
            step("fill", "fill", {"space": space, "text": "par", **ref},
                 "act", {"action": "fill", "space": space, "text": "par", **ref})
            step("press", "press", {"space": space, "key": "Enter"},
                 "act", {"action": "press", "space": space, "key": "Enter"})
            cond = {"kind": "url", "url": "/done", "mode": "contains"}
            step("wait-url", "wait", {"space": space, "condition": cond, "timeoutMs": 8000},
                 "observe", {"action": "wait", "space": space, "condition": cond, "timeoutMs": 8000})
            step("wait-text", "wait", {"space": space, "condition": {"kind": "text", "text": "Thanks par"}, "timeoutMs": 8000},
                 "observe", {"action": "wait", "space": space, "condition": {"kind": "text", "text": "Thanks par"}, "timeoutMs": 8000})
            step("status", "status", {"space": space}, "observe", {"action": "status", "space": space})
            step("click", "click", {"space": space, "x": 700, "y": 500},
                 "act", {"action": "click", "space": space, "x": 700, "y": 500})
            step("type-nofocus", "type", {"space": space, "text": "x"},
                 "act", {"action": "type", "space": space, "text": "x"})
            plan = {"space": space, "steps": [
                {"op": "navigate", "url": fx.base + "/form"},
                {"op": "wait", "condition": {"kind": "selector", "selector": "#q"}},
                {"op": "snapshot", "role": "textbox", "limit": 5},
            ]}
            step("plan", "plan", plan, "run", plan)
            step("bad-wait", "wait", {"space": space, "condition": {"kind": "response"}, "timeoutMs": 300},
                 "observe", {"action": "wait", "space": space, "condition": {"kind": "response"}, "timeoutMs": 300})
            step("close", "space.close", {"space": space}, "workspace", {"action": "close", "space": space})
            return out

        cli_out, mcp_out = run("cli"), run("mcp")
        for name in cli_out:
            a = normalise(name.split("-")[0] if name.startswith("wait") is False else name, *cli_out[name], fx.base)
            b = normalise(name.split("-")[0] if name.startswith("wait") is False else name, *mcp_out[name], fx.base)
            r.check(f"parity: {name} equivalent", a == b, {"cli": a, "mcp": b})
        r.check("parity: flow reached the submitted page in both",
                cli_out["status"][1].get("title") == mcp_out["status"][1].get("title") == "Done par",
                {"cli": cli_out["status"][1].get("title"), "mcp": mcp_out["status"][1].get("title")})
        r.check("parity: expected error codes (NO_TARGET, NO_FOCUS, UNSUPPORTED_CONDITION)",
                [normalise("x", *cli_out[k], fx.base).get("code") for k in ("click", "type-nofocus", "bad-wait")]
                == ["NO_TARGET", "NO_FOCUS", "UNSUPPORTED_CONDITION"],
                [cli_out[k] for k in ("click", "type-nofocus", "bad-wait")])
        mismatched = [(s, rc, ok) for s, rc, ok in exit_codes if (rc == 0) != ok]
        r.check("parity: CLI exit code is 0 exactly when ok:true", not mismatched, mismatched)
    finally:
        mcp.close()
        d.shutdown()
        fx.close()


if __name__ == "__main__":
    run_gate("cli-mcp-parity", body)
