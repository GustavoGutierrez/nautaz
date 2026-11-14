#!/usr/bin/env python3
"""Gate: values typed into secret inputs are redacted in snapshot/console/resources/plan.

A fixture login form has a password field (and an API-token field). A synthetic secret
(never a real credential) is filled by ref and via a `plan` variable; the form submits
with GET so the secret reaches the URL. The raw secret string must not appear in any
host output: snapshot (with includeValues), console (page logs the value in several
shapes), resources, status/navigation events and the plan result.

Each surface is checked separately and reported as is; leaks are FAIL, not hidden.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug DISPLAY=${DISPLAY:-:1}
  python3 examples/gate_s2_secrets.py $PWD/target/debug/nautaz
"""
import json

from gate_common import Daemon, Fixture, find_node, run_gate, wait_until

SECRET = "Gx7-NAUTAZ-FAKE-SECRET-91"
TOKEN = "tk-NAUTAZ-FAKE-TOKEN-55"

LOGIN = """<!doctype html><meta charset="utf-8"><title>Login</title>
<form action="/session" method="get">
<label>User <input id="u" name="user" value="ana"></label>
<label>Password <input id="p" name="password" type="password"></label>
<label>Code <input id="c" name="pin" type="password"></label>
<label>API token <input id="t" name="apitoken"></label>
<button id="go">Sign in</button></form>
<script>
const p = document.getElementById('p');
p.addEventListener('change', () => {
  console.log('password=' + p.value);
  console.log('typed value', p.value);
  console.log(JSON.stringify({password: p.value}));
  console.warn('Bearer ' + p.value);
});
</script>"""


def leaks(value, *secrets):
    text = json.dumps(value, ensure_ascii=False)
    return [s for s in secrets if s in text]


def body(session, r):
    fx = Fixture({"/login": LOGIN, "/session": "<!doctype html><title>Signed</title><p>Signed in</p>"})
    d = Daemon(session)
    assert d.ready(), d.stderr_path.read_text()
    space = d.create_space(800, 600)
    try:
        d.goto(space, fx.base + "/login")
        snap = d.call("snapshot", {"space": space})
        rev = snap["revision"]
        pw, pin, tok = (find_node(snap, path=p) for p in ("input#p", "input#c", "input#t"))
        filled = d.call("fill", {"space": space, "ref": pw["ref"], "revision": rev, "text": SECRET})
        r.check("fill reply does not echo the secret", not leaks(filled, SECRET), filled)
        d.call("fill", {"space": space, "ref": pin["ref"], "revision": rev, "text": SECRET})
        d.call("fill", {"space": space, "ref": tok["ref"], "revision": rev, "text": TOKEN})

        # snapshot
        plain = d.call("snapshot", {"space": space})
        r.check("snapshot (default) has no values", not leaks(plain, SECRET, TOKEN), leaks(plain, SECRET, TOKEN))
        values = d.call("snapshot", {"space": space, "includeValues": True})
        r.check("snapshot includeValues redacts password fields",
                find_node(values, path="input#p").get("value") == "[redacted]"
                and find_node(values, path="input#c").get("value") == "[redacted]",
                [find_node(values, path=p) for p in ("input#p", "input#c")])
        r.check("snapshot includeValues redacts the API token field", find_node(values, path="input#t").get("value") == "[redacted]",
                find_node(values, path="input#t"))
        r.check("snapshot includeValues keeps non-secret values", find_node(values, path="input#u").get("value") == "ana",
                find_node(values, path="input#u"))
        r.check("snapshot includeValues: raw secret absent", not leaks(values, SECRET, TOKEN), leaks(values, SECRET, TOKEN))

        # console: blur the password field to fire `change` and the page logs.
        snap = d.call("snapshot", {"space": space})
        d.call("click", {"space": space, "ref": find_node(snap, path="input#u")["ref"], "revision": snap["revision"]})
        wait_until(lambda: len(d.call("console", {"space": space}).get("records", [])) >= 4, 5)
        console = d.call("console", {"space": space})
        msgs = [m.get("message") for m in console.get("records", []) if not (m.get("message") or "").startswith("[DOM]")]
        print("info: console messages:", msgs)
        r.check("console captured the page logs", len(msgs) >= 4, msgs)
        by_shape = {
            "password=<v>": any(m and m.startswith("password=") for m in msgs),
            "'typed value', <v>": any(m and m.startswith("typed value") for m in msgs),
            "JSON {password:<v>}": any(m and "password" in m and m.startswith("{") for m in msgs),
            "Bearer <v>": any(m and m.startswith("Bearer") for m in msgs),
        }
        for shape, present in by_shape.items():
            line = next((m for m in msgs if m and (
                (shape.startswith("password=") and m.startswith("password="))
                or (shape.startswith("'typed") and m.startswith("typed value"))
                or (shape.startswith("JSON") and m.startswith("{"))
                or (shape.startswith("Bearer") and m.startswith("Bearer")))), None)
            r.check(f"console redacts secret in shape {shape}", present and line is not None and SECRET not in line, line)

        # submit with GET: the secret goes to the URL of the next page.
        d.call("press", {"space": space, "key": "Enter"})
        d.call("wait", {"space": space, "condition": {"kind": "url", "url": "/session", "mode": "contains"}, "timeoutMs": 6000})
        d.call("wait", {"space": space, "condition": {"kind": "load"}, "timeoutMs": 6000})
        server_saw = fx.hits("/session")
        r.check("fixture really received the secret (precondition)",
                server_saw and server_saw[-1]["query"].get("password") == SECRET, server_saw[-1:] if server_saw else None)
        resources = d.call("resources", {"space": space})
        records = resources.get("records", [])
        session_rec = [x for x in records if "/session" in (x.get("url") or "")]
        r.check("resources: the submission request is recorded (precondition)", bool(session_rec), [x.get("url") for x in records])
        r.check("resources: `password` query value redacted",
                bool(session_rec) and "password=%5Bredacted%5D" in session_rec[-1]["url"], [x.get("url") for x in session_rec])
        pin_leak = [x.get("url") for x in records if SECRET in json.dumps(x)]
        r.check("resources: secret absent in every record (incl. non-standard param name `pin`)", not pin_leak, pin_leak)
        r.check("resources: token param `apitoken` redacted", not leaks(resources, TOKEN), leaks(resources, TOKEN))
        status = d.status(space)
        r.check("status url/requestedUrl/navigationEvents do not expose the secret", not leaks(status, SECRET, TOKEN),
                {"leaks": leaks(status, SECRET, TOKEN), "url": status.get("url")})
        listed = d.call("space.list")
        r.check("space.list does not expose the secret", not leaks(listed, SECRET, TOKEN), leaks(listed, SECRET, TOKEN))
        metrics = d.try_call("metrics", {"space": space, "scope": "resources", "limit": 50})
        r.check("metrics resource timing does not expose the secret", metrics[0] and not leaks(metrics[1], SECRET, TOKEN),
                leaks(metrics[1], SECRET, TOKEN) if metrics[0] else metrics)

        # plan: secret passed as a variable and filled into the password field.
        plan = d.call("plan", {
            "space": space,
            "deadlineMs": 15000,
            "variables": {"base": fx.base, "password": SECRET},
            "steps": [
                {"op": "navigate", "url": "${base}/login"},
                {"op": "wait", "condition": {"kind": "load"}},
                {"op": "wait", "condition": {"kind": "selector", "selector": "#p"}},
                {"op": "snapshot", "as": "form"},
            ],
        })
        snap = d.call("snapshot", {"space": space})
        plan2 = d.call("plan", {
            "space": space,
            "variables": {"password": SECRET},
            "steps": [
                {"op": "fill", "ref": find_node(snap, path="input#p")["ref"], "text": "${password}"},
                {"op": "snapshot", "includeValues": True, "as": "after"},
            ],
        })
        r.check("plan completed (precondition)", plan.get("completed") and plan2.get("completed"),
                [plan.get("planError"), plan2.get("planError")])
        r.check("plan result: snapshot variable redacts the filled secret",
                SECRET not in plan2.get("variables", {}).get("after", ""), "secret in variables.after")
        r.check("plan result: steps[] do not echo the secret", not leaks(plan2.get("steps"), SECRET), leaks(plan2.get("steps"), SECRET))
        r.check("plan result: variables do not echo the secret input variable",
                not leaks(plan2.get("variables"), SECRET), {k: ("<SECRET>" if v == SECRET else "...") for k, v in plan2.get("variables", {}).items()})
        stderr = d.stderr_path.read_text()
        r.check("daemon stderr (default log level) does not contain the secret", SECRET not in stderr and TOKEN not in stderr)
    finally:
        d.shutdown()
        fx.close()


if __name__ == "__main__":
    run_gate("secrets", body)
