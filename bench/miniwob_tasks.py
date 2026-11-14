"""MiniWoB++ subset (vendored under `bench/corpus/miniwob/`, MIT) with scripted policies A–D.

Episode protocol (mirrors the MiniWoB++ Python environment's `reset`):
1. Out of band (not counted) the harness opens `/miniwob/miniwob/<task>.html?seed=<run>` and
   waits until `bench/corpus/miniwob-bench.js` seeded Math.random, set the 120 s limit and
   started the episode. The page is already open when the policy starts.
2. The utterance (`core.getUtterance()`, beaconed by the bootstrap) goes into the task prompt,
   which IS counted, exactly as the environment hands it to an agent.
3. Success = MiniWoB's own reward: the raw reward the core passes to `core.endEpisode`
   (`WOB_RAW_REWARD_GLOBAL`) is > 0. The time-penalised reward is recorded too.

MiniWoB's core marks every clicked element (`data-tampered`, `core.canvasDrawClick`). That
attribute mutation renews ALL snapshot refs (gap G1), so after any click the old refs are
stale. Policies handle it as an agent would:
- B and D act by ref and, on `STALE_REFERENCE`, re-snapshot once and retry (counted).
- C cannot refresh refs inside one plan, so when a plan needs several clicks it clicks the
  centres of the snapshot rects (coordinates stay valid); single clicks and fills use refs.

A (baseline, no snapshot) takes coordinates and visible text from an out-of-band ORACLE
snapshot that is never counted: it models a vision model that reads the screenshot perfectly;
only screenshots and coordinate actions are measured. Where the DOM oracle cannot see what a
screenshot shows (the selected option of a closed <select>; text beyond the snapshot's
500-character value cap), A returns "vision required" and the episode is not scored.
"""
import json
import re

import tasks
from tasks import VISION, RefSession, StrategyError, a_do, act, find, plan, ref_params, shot

READY = {"kind": "selector", "selector": "body[data-bench-ready]"}
VALUE_CAP = 500  # snapshot value truncation in the engine probe (see docs/benchmarks-s2.md)


def center(node):
    r = node["rect"]
    return {"x": int(r["x"] + r["width"] / 2), "y": int(r["y"] + r["height"] / 2)}


def by_y(snapshot, role):
    return sorted((n for n in snapshot["nodes"] if n.get("role") == role), key=lambda n: (n["rect"]["y"], n["rect"]["x"]))


def nth(role, index):
    return lambda snapshot: by_y(snapshot, role)[index]


def need(pattern, utterance):
    match = re.search(pattern, utterance)
    if not match:
        raise StrategyError(f"utterance did not match {pattern!r}: {utterance!r}")
    return match.groups()


def a_click(ctx, node):
    return a_do(ctx, "click", **center(node))


def resolve(params, snapshot):
    """Parameter values may be callables of the snapshot the policy just read."""
    return {k: (v(snapshot) if callable(v) else v) for k, v in params.items()}


def node_of(snapshot, target):
    return target(snapshot) if callable(target) else find(snapshot, **target)


class Steps:
    """A strategy-neutral list of steps for one observation: ("click"|"fill"|"select", target, params)."""

    def __init__(self, ctx, strategy, query):
        self.ctx, self.strategy, self.query = ctx, strategy, query

    def run(self, steps):
        ctx, strategy = self.ctx, self.strategy
        if strategy == "A":
            shot(ctx)
            for kind, target, params in steps:
                node = node_of(ctx.oracle(**self.query), target)
                if kind == "click":
                    a_click(ctx, node)
                elif kind == "fill":
                    a_click(ctx, node)
                    a_do(ctx, "type", text=params["text"])
                else:
                    raise StrategyError(f"A has no coordinate equivalent for {kind}")
            return
        session = RefSession(ctx, **self.query)
        if strategy == "B":
            for kind, target, params in steps:
                session.do(kind, target, **resolve(params, session.snapshot))
        elif strategy == "C":
            snap = session.snapshot
            clicks = sum(1 for kind, _, _ in steps if kind == "click")
            ops = []
            for kind, target, params in steps:
                node = node_of(snap, target)
                if kind == "click" and clicks > 1 and tasks.STRICT_REFS:
                    ops.append({"op": "click", **center(node)})  # strict refs die after the first click
                else:
                    ops.append({"op": kind, **ref_params(node, snap), **resolve(params, snap)})
            plan(ctx, ops)
        else:
            for kind, target, params in steps:
                if kind == "click":
                    session.act("click", target)
                elif kind == "fill":
                    session.act("click", target)  # act fill targets the focused field
                    act(ctx, {"kind": "fill", "text": resolve(params, session.snapshot)["text"]})
                else:
                    session.do(kind, target, **resolve(params, session.snapshot))  # act has no select action


# ---------------------------------------------------------------- tasks


def click_button(ctx, strategy):
    (label,) = need(r'Click on the "(.+)" button', ctx.utterance)
    Steps(ctx, strategy, {"role": "button", "limit": 20}).run([("click", {"name": label}, {})])


def click_link(ctx, strategy):
    (word,) = need(r'Click on the link "(.+)"', ctx.utterance)
    target = lambda snap: next(n for n in snap["nodes"] if n.get("name") == word and n.get("tag") == "span")  # noqa: E731
    Steps(ctx, strategy, {"scope": "#area", "text": word, "limit": 20}).run([("click", target, {})])


def enter_text(ctx, strategy):
    (text,) = need(r'Enter "(.+)" into the text field', ctx.utterance)
    Steps(ctx, strategy, {"scope": "#area", "limit": 30}).run([
        ("fill", nth("textbox", 0), {"text": text}),
        ("click", {"name": "Submit", "role": "button"}, {}),
    ])


def login_user(ctx, strategy):
    user, password = need(r'username "(.+)" and the password "(.+)" into', ctx.utterance)
    Steps(ctx, strategy, {"scope": "#area", "limit": 30}).run([
        ("fill", nth("textbox", 0), {"text": user}),
        ("fill", nth("textbox", 1), {"text": password}),
        ("click", {"name": "Login", "role": "button"}, {}),
    ])


def choose_list(ctx, strategy):
    (label,) = need(r"Select (.+) from the list and click Submit", ctx.utterance)
    if strategy == "A":
        shot(ctx)
        return VISION  # the DOM oracle does not expose the selected option of a closed <select>
    Steps(ctx, strategy, {"scope": "#area", "limit": 10}).run([
        ("select", {"role": "combobox"}, {"label": label}),
        ("click", {"name": "Submit", "role": "button"}, {}),
    ])


def click_checkboxes(ctx, strategy):
    (names,) = need(r"Select (.+) and click Submit", ctx.utterance)
    wanted = [] if names == "nothing" else names.split(", ")
    Steps(ctx, strategy, {"scope": "#area", "limit": 30}).run(
        [("click", {"name": n, "role": "checkbox"}, {}) for n in wanted]
        + [("click", {"name": "Submit", "role": "button"}, {})]
    )


MENU = {"kind": "selector", "selector": "ul.ui-autocomplete li"}


def suggestion(prefix, suffix):
    def choose(snapshot):
        for node in snapshot["nodes"]:
            name = node.get("name") or ""
            if node.get("role") == "listitem" and name.startswith(prefix) and (suffix is None or name.endswith(suffix)):
                return node
        raise StrategyError(f"no suggestion starting with {prefix!r} and ending with {suffix!r}")
    return choose


def use_autocomplete(ctx, strategy):
    match = re.search(r'starts with "(.+?)"(?: and ends with "(.+?)")?\.', ctx.utterance)
    if not match:
        raise StrategyError(f"utterance: {ctx.utterance!r}")
    prefix, suffix = match.groups()
    query = {"scope": "body", "limit": 40}
    pick = suggestion(prefix, suffix)
    submit = {"name": "Submit", "role": "button"}
    if strategy == "A":
        shot(ctx)
        a_click(ctx, find(ctx.oracle(role="textbox"), role="textbox"))
        a_do(ctx, "type", text=prefix)
        ctx.call("wait", condition=MENU, timeoutMs=5000)
        a_click(ctx, pick(ctx.oracle(**query)))
        a_click(ctx, find(ctx.oracle(**query), **submit))
        return
    session = RefSession(ctx, role="textbox", limit=5)
    if strategy == "B":
        session.do("click", {"role": "textbox"})
        ctx.call("type", text=prefix)
        ctx.call("wait", condition=MENU, timeoutMs=5000)
        menu = RefSession(ctx, **query)
        menu.do("click", pick)
        menu.do("click", submit)  # the menu closed and the click marked the item: one stale retry
    elif strategy == "C":
        box = session.ref({"role": "textbox"})
        first = plan(ctx, [{"op": "click", **box}, {"op": "type", "text": prefix},
                           {"op": "wait", "condition": MENU}, {"op": "snapshot", **query}])
        menu = first["steps"][-1]["result"]
        plan(ctx, [{"op": "click", **center(pick(menu))}, {"op": "click", **center(find(menu, **submit))}])
    else:
        session.act("click", {"role": "textbox"})
        act(ctx, {"kind": "type", "text": prefix}, MENU)
        menu = RefSession(ctx, **query)
        menu.act("click", pick)
        menu.act("click", submit)


def last_word(text):
    words = (text or "").split()
    if not words:
        raise StrategyError("empty text area")
    return re.sub(r"[^a-zA-Z0-9]", "", words[-1])


def scroll_text(ctx, strategy):
    query = {"scope": "#area", "includeValues": True, "limit": 10}
    if strategy == "A":
        shot(ctx)
        oracle = ctx.oracle(**query)
        area = by_y(oracle, "textbox")[0]
        a_do(ctx, "wheel", deltaY=-2000, **center(area))  # legacy wheel sign: negative = down
        if len(area.get("value") or "") >= VALUE_CAP:
            return VISION  # the oracle sees only the first 500 characters; a screenshot would show the end
        word = last_word(area.get("value"))
        Steps(ctx, "A", query).run([("fill", nth("textbox", 1), {"text": word}),
                                     ("click", {"name": "Submit", "role": "button"}, {})])
        return
    # the value is silently truncated at 500 characters by the snapshot probe
    word = lambda snap: last_word(by_y(snap, "textbox")[0].get("value"))  # noqa: E731
    Steps(ctx, strategy, query).run([
        ("fill", nth("textbox", 1), {"text": word}),
        ("click", {"name": "Submit", "role": "button"}, {}),
    ])


def click_tab(ctx, strategy):
    (number,) = need(r"Click on Tab #(\d)", ctx.utterance)
    Steps(ctx, strategy, {"scope": "#area ul", "limit": 10}).run(
        [("click", {"name": f"Tab #{number}", "role": "presentation"}, {})])


RESULTS = {"scope": "#area", "role": "link", "limit": 20}
RESULTS_READY = {"kind": "selector", "selector": "#page-content a"}


def result_slot(slot):
    def choose(snapshot):
        links = [n for n in by_y(snapshot, "link") if n["rect"]["y"] < 185]  # pagination sits at y≈191
        if len(links) <= slot:
            raise StrategyError(f"only {len(links)} results visible")
        return links[slot]
    return choose


def search_engine(ctx, strategy):
    name, position = need(r'enter "(.+)" and press "Search", then find and click the (\d+)\w\w search result', ctx.utterance)
    index = int(position) - 1
    page, slot = index // 3 + 1, index % 3
    Steps(ctx, strategy, {"scope": "#search-bar", "limit": 5}).run([
        ("fill", {"role": "textbox"}, {"text": name}),
        ("click", {"name": "Search", "role": "button"}, {}),
    ])
    ctx.call("wait", condition=RESULTS_READY, timeoutMs=5000)
    if page > 1:
        Steps(ctx, strategy, RESULTS).run([("click", {"name": str(page), "role": "link"}, {})])
    Steps(ctx, strategy, RESULTS).run([("click", result_slot(slot), {})])


# ---------------------------------------------------------------- registry


def reward_of(server):
    events = server.events("miniwob")
    return json.loads(events[-1]) if events else None


def check(answer, server, verify):
    if answer == VISION:
        return None
    reward = reward_of(server)
    return bool(reward) and reward.get("raw", 0) > 0


TASK_FUNCS = {
    "click-button": click_button,
    "click-link": click_link,
    "enter-text": enter_text,
    "login-user": login_user,
    "choose-list": choose_list,
    "click-checkboxes": click_checkboxes,
    "use-autocomplete": use_autocomplete,
    "scroll-text": scroll_text,
    "click-tab": click_tab,
    "search-engine": search_engine,
}


def _policy(func, strategy):
    return lambda ctx: func(ctx, strategy)


MINIWOB_TASKS = [
    {
        "id": f"MW-{name}",
        "title": f"MiniWoB++ {name}",
        "miniwob": name,
        "prompt": "Tarea MiniWoB++ {task}: {utterance} La página ya está abierta.",
        "check": check,
        "policies": {s: _policy(func, s) for s in "ABCD"},
    }
    for name, func in TASK_FUNCS.items()
]
