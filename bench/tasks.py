"""Benchmark tasks and scripted (deterministic, no-LLM) agent policies.

Each task has a natural-language prompt (counted as context), a deterministic success check
evaluated OUT OF BAND (server-side outcome records or ground truth compared with the policy's
answer; never counted as context) and up to four policies:

- A `baseline`: coordinates + a viewport screenshot after every step; never `snapshot`.
  The coordinates are oracle constants taken from the fixed fixture layout: the policy models a
  vision agent that reads every coordinate correctly from the screenshot. Text answers would
  require reading pixels, so extraction answers for A are "vision required" (not scored).
- B `snapshot+refs`: a compact, filtered snapshot, actions by ref (spec 007 identity refs;
  `--strict-refs` adds `revision`), re-snapshot only when a ref went stale (a
  `STALE_REFERENCE` triggers one re-snapshot and one retry).
- C `plan`: typed `plan` calls; one call when the refs are not needed in advance, otherwise
  one plan to observe (navigate+wait+snapshot) and one plan per DOM change.
- D `act`: F54 `act` (action + wait + observation in one call). Commands `act` does not cover
  (`select`, `scrollTo`) are sent directly.

Policies only see what a model would see (the responses); they do not peek at the server.
"""
import re
import urllib.parse

from server import FRAME_CODE, LOGIN_EMAIL, LOGIN_SECRET

VISION = "__vision_required__"
WAIT_MS = 8000
VIEWPORT = (1280, 800)


class StrategyError(Exception):
    pass


class Ctx:
    """What a policy may use: `call()` (recorded) and the task inputs."""

    def __init__(self, transport, space, base):
        self.transport = transport
        self.space = space
        self.base = base
        self.steps = []

    def raw(self, method, params):
        step = self.transport.call(method, params)
        self.steps.append(step)
        return step

    def call(self, method, allow=(), **params):
        params = {"space": self.space, **params}
        step = self.raw(method, params)
        if not step.ok and step.error not in allow:
            raise StrategyError(f"{method} failed: {step.error}: {str(step.result)[:200]}")
        return step

    def url(self, path):
        return self.base + path


# ---------------------------------------------------------------- shared helpers


def find(snapshot, name=None, role=None, contains=None):
    for node in snapshot.get("nodes", []):
        if role is not None and node.get("role") != role:
            continue
        if name is not None and node.get("name") != name:
            continue
        if contains is not None and contains not in (node.get("name") or ""):
            continue
        if node.get("visible") is False:
            continue
        return node
    raise StrategyError(f"node not found: name={name!r} role={role!r} contains={contains!r}")


# Spec 007: refs are bound to their element; `revision` (strict mode) is opt-in. The
# published S2 numbers used strict refs; `run.py --strict-refs` reproduces them.
STRICT_REFS = False


def ref_params(node, snapshot):
    params = {"ref": node["ref"]}
    if STRICT_REFS:
        params["revision"] = snapshot["revision"]
    return params


def ref_of(snapshot, **query):
    return ref_params(find(snapshot, **query), snapshot)


def wait(ctx, condition, **kw):
    return ctx.call("wait", condition=condition, timeoutMs=WAIT_MS, **kw)


def role_cond(role, name):
    return {"kind": "role", "role": role, "name": name}


def text_cond(text):
    return {"kind": "text", "text": text}


class RefSession:
    """B policy state: one snapshot query; refresh only on STALE_REFERENCE."""

    def __init__(self, ctx, **query):
        self.ctx, self.query = ctx, query
        self.snapshot = None
        self.refresh()

    def refresh(self):
        self.snapshot = self.ctx.call("snapshot", **self.query).result
        return self.snapshot

    def ref(self, target):
        """`target` is a `find()` query dict or a callable(snapshot) -> node."""
        node = target(self.snapshot) if callable(target) else find(self.snapshot, **target)
        return ref_params(node, self.snapshot)

    def do(self, method, target, **params):
        step = self.ctx.call(method, allow=("STALE_REFERENCE",), **self.ref(target), **params)
        if step.ok:
            return step
        self.refresh()
        return self.ctx.call(method, **self.ref(target), **params)

    def act(self, kind, target, wait_cond=None, **extra):
        """D policy: F54 `act` by ref; on STALE_REFERENCE re-snapshot once and retry."""
        step = act(self.ctx, {"kind": kind, **self.ref(target), **extra}, wait_cond, allow=("STALE_REFERENCE",))
        if step.ok:
            return step
        self.refresh()
        return act(self.ctx, {"kind": kind, **self.ref(target), **extra}, wait_cond)


def shot(ctx):
    """Viewport screenshot. Right after `wait load` the first frame may not be painted yet
    (`NO_FRAME`); a real agent would just ask again, so up to two retries are made (and counted)."""
    for _ in range(2):
        step = ctx.call("screenshot", allow=("NO_FRAME",))
        if step.ok:
            return step
    return ctx.call("screenshot")


def a_open(ctx, path):
    ctx.call("navigate", url=ctx.url(path))
    wait(ctx, {"kind": "load"})
    shot(ctx)


def a_do(ctx, method, **params):
    """Baseline step: one action, then a screenshot."""
    step = ctx.call(method, **params)
    shot(ctx)
    return step


def plan(ctx, steps, variables=None):
    params = {"space": ctx.space, "deadlineMs": 20000, "stopOnError": True, "steps": steps}
    if variables:
        params["variables"] = variables
    step = ctx.call("plan", **params)
    result = step.result
    if not result.get("completed"):
        raise StrategyError(f"plan incomplete: {result.get('planError')}")
    return result


def plan_snapshot(result, index=-1):
    snaps = [s["result"] for s in result["steps"] if s.get("op") == "snapshot"]
    return snaps[index]


def act(ctx, action, wait_cond=None, snapshot=False, allow=()):
    params = {"action": action, "timeoutMs": WAIT_MS}
    if wait_cond is not None:
        params["wait"] = wait_cond
    if snapshot:
        params["include"] = {"snapshot": True}
    return ctx.call("act", allow=allow, **params)


def act_click(ctx, snapshot, wait_cond=None, include=False, **target):
    return act(ctx, {"kind": "click", **ref_of(snapshot, **target)}, wait_cond, include)


# ---------------------------------------------------------------- T1 login


def login_a(ctx):
    a_open(ctx, "/login")
    a_do(ctx, "click", x=190, y=118)
    a_do(ctx, "type", text=LOGIN_EMAIL)
    a_do(ctx, "click", x=190, y=188)
    a_do(ctx, "type", text=LOGIN_SECRET)
    a_do(ctx, "click", x=100, y=248)
    wait(ctx, {"kind": "url", "url": "/welcome", "mode": "contains"})
    shot(ctx)


def login_b(ctx):
    ctx.call("navigate", url=ctx.url("/login"))
    wait(ctx, role_cond("textbox", "Correo"))
    s = RefSession(ctx, limit=20)
    s.do("fill", {"name": "Correo"}, text=LOGIN_EMAIL)
    s.do("fill", {"name": "Contraseña"}, text=LOGIN_SECRET)
    s.do("click", {"name": "Entrar", "role": "button"})
    wait(ctx, text_cond("Bienvenido"))


def login_c(ctx):
    first = plan(ctx, [
        {"op": "navigate", "url": ctx.url("/login")},
        {"op": "wait", "condition": role_cond("textbox", "Correo")},
        {"op": "snapshot", "limit": 20},
    ])
    snap = plan_snapshot(first)
    plan(ctx, [
        {"op": "fill", "text": "${email}", **ref_of(snap, name="Correo")},
        {"op": "fill", "text": "${password}", **ref_of(snap, name="Contraseña")},
        {"op": "click", **ref_of(snap, name="Entrar", role="button")},
        {"op": "wait", "condition": text_cond("Bienvenido")},
    ], variables={"email": LOGIN_EMAIL, "password": LOGIN_SECRET})


def login_d(ctx):
    snap = act(ctx, {"kind": "navigate", "url": ctx.url("/login")}, role_cond("textbox", "Correo"), True).result["snapshot"]
    act_click(ctx, snap, name="Correo")
    act(ctx, {"kind": "fill", "text": LOGIN_EMAIL})
    act_click(ctx, snap, name="Contraseña")
    act(ctx, {"kind": "fill", "text": LOGIN_SECRET})
    act_click(ctx, snap, text_cond("Bienvenido"), name="Entrar", role="button")


def login_check(answer, server, verify):
    return server.events("login") == ["ok"]


# ---------------------------------------------------------------- T2 search (UC15)

SEARCH_EXPECTED = ["Rust ownership explained", "Rust async runtimes", "Rust error handling"]


def search_a(ctx):
    a_open(ctx, "/search/")
    a_do(ctx, "click", x=240, y=118)
    a_do(ctx, "type", text="rust")
    a_do(ctx, "press", key="Enter")
    wait(ctx, text_cond("resultados"))
    shot(ctx)
    return VISION


def search_b(ctx):
    ctx.call("navigate", url=ctx.url("/search/"))
    wait(ctx, role_cond("textbox", "Buscar"))
    s = RefSession(ctx, role="textbox", limit=5)
    s.do("fill", {"name": "Buscar"}, text="rust")
    ctx.call("press", key="Enter")
    wait(ctx, text_cond("resultados"))
    top = ctx.call("snapshot", scope="#results", role="link", limit=3).result
    return [n["name"] for n in top["nodes"]]


def search_c(ctx):
    result = plan(ctx, [
        {"op": "navigate", "url": ctx.url("/search/")},
        {"op": "wait", "condition": role_cond("textbox", "Buscar")},
        {"op": "type", "text": "rust"},
        {"op": "press", "key": "Enter"},
        {"op": "wait", "condition": text_cond("resultados")},
        {"op": "snapshot", "scope": "#results", "role": "link", "limit": 3},
    ])
    return [n["name"] for n in plan_snapshot(result)["nodes"]]


def search_d(ctx):
    snap = act(ctx, {"kind": "navigate", "url": ctx.url("/search/")}, role_cond("textbox", "Buscar"), True).result["snapshot"]
    act_click(ctx, snap, name="Buscar", role="textbox")
    act(ctx, {"kind": "fill", "text": "rust"})
    final = act(ctx, {"kind": "press", "key": "Enter"}, text_cond("resultados"), True).result["snapshot"]
    links = [n["name"] for n in final["nodes"] if n.get("role") == "link"]
    return links[:3]


def search_check(answer, server, verify):
    if answer == VISION:
        return None
    return answer == SEARCH_EXPECTED


# ---------------------------------------------------------------- T3 multi-step form


def wizard_a(ctx):
    a_open(ctx, "/wizard/")
    a_do(ctx, "click", x=190, y=118)
    a_do(ctx, "type", text="Ada")
    a_do(ctx, "press", key="Tab")
    a_do(ctx, "press", key="ArrowDown")
    a_do(ctx, "press", key="ArrowDown")
    a_do(ctx, "click", x=110, y=238)
    a_do(ctx, "click", x=50, y=110)
    a_do(ctx, "click", x=110, y=168)
    wait(ctx, text_cond("Solicitud recibida"))
    shot(ctx)


def wizard_b(ctx):
    ctx.call("navigate", url=ctx.url("/wizard/"))
    wait(ctx, role_cond("textbox", "Nombre"))
    s = RefSession(ctx, limit=30)
    s.do("fill", {"name": "Nombre"}, text="Ada")
    s.do("select", {"name": "País"}, value="pt")
    s.do("click", {"name": "Siguiente", "role": "button"})
    s.refresh()  # step 1 was replaced: the DOM changed, so refs must be renewed
    s.do("click", {"name": "Acepto las condiciones", "role": "checkbox"})
    s.do("click", {"name": "Enviar", "role": "button"})
    wait(ctx, text_cond("Solicitud recibida"))


def wizard_c(ctx):
    first = plan(ctx, [
        {"op": "navigate", "url": ctx.url("/wizard/")},
        {"op": "wait", "condition": role_cond("textbox", "Nombre")},
        {"op": "snapshot", "limit": 30},
    ])
    s1 = plan_snapshot(first)
    second = plan(ctx, [
        {"op": "fill", "text": "Ada", **ref_of(s1, name="Nombre")},
        {"op": "select", "value": "pt", **ref_of(s1, name="País")},
        {"op": "click", **ref_of(s1, name="Siguiente", role="button")},
        {"op": "snapshot", "limit": 30},
    ])
    s2 = plan_snapshot(second)
    plan(ctx, [
        {"op": "click", **ref_of(s2, name="Acepto las condiciones", role="checkbox")},
        {"op": "click", **ref_of(s2, name="Enviar", role="button")},
        {"op": "wait", "condition": text_cond("Solicitud recibida")},
    ])


def wizard_d(ctx):
    s1 = act(ctx, {"kind": "navigate", "url": ctx.url("/wizard/")}, role_cond("textbox", "Nombre"), True).result["snapshot"]
    act_click(ctx, s1, name="Nombre")
    act(ctx, {"kind": "fill", "text": "Ada"})
    ctx.call("select", value="pt", **ref_of(s1, name="País"))
    s2 = act_click(ctx, s1, None, True, name="Siguiente", role="button").result["snapshot"]
    act_click(ctx, s2, name="Acepto las condiciones", role="checkbox")
    act_click(ctx, s2, text_cond("Solicitud recibida"), name="Enviar", role="button")


def wizard_check(answer, server, verify):
    return server.events("wizard") == ["ok"]


# ---------------------------------------------------------------- T4 table extraction

TABLE_ROWS = [
    ["Cuaderno A5", "3.50", "120"],
    ["Bolígrafo azul", "0.90", "540"],
    ["Grapadora", "7.25", "35"],
    ["Carpeta", "2.10", "210"],
    ["Rotulador", "1.60", "300"],
    ["Tijeras", "4.80", "48"],
    ["Calculadora", "12.90", "17"],
    ["Regla 30 cm", "1.20", "95"],
]


def rows_from(snapshot):
    rows = []
    for node in snapshot["nodes"]:
        if node.get("role") != "row" or node.get("name") == "Producto Precio Stock":
            continue
        rows.append(node["name"].rsplit(" ", 2))
    return rows


def table_a(ctx):
    a_open(ctx, "/table")
    return VISION


def table_b(ctx):
    ctx.call("navigate", url=ctx.url("/table"))
    wait(ctx, {"kind": "selector", "selector": "#inventory"})
    return rows_from(ctx.call("snapshot", scope="#inventory tbody", role="row", limit=50).result)


def table_c(ctx):
    result = plan(ctx, [
        {"op": "navigate", "url": ctx.url("/table")},
        {"op": "wait", "condition": {"kind": "selector", "selector": "#inventory"}},
        {"op": "snapshot", "scope": "#inventory tbody", "role": "row", "limit": 50},
    ])
    return rows_from(plan_snapshot(result))


def table_d(ctx):
    snap = act(ctx, {"kind": "navigate", "url": ctx.url("/table")}, {"kind": "selector", "selector": "#inventory"}, True)
    return rows_from(snap.result["snapshot"])


def table_check(answer, server, verify):
    if answer == VISION:
        return None
    return answer == TABLE_ROWS


# ---------------------------------------------------------------- T5 SPA route change


def count_from(snapshot):
    node = find(snapshot, contains="pedidos pendientes")
    match = re.search(r"(\d+) pedidos pendientes", node["name"])
    return int(match.group(1)) if match else None


def spa_a(ctx):
    a_open(ctx, "/app")
    a_do(ctx, "click", x=210, y=35)
    wait(ctx, text_cond("pedidos pendientes"))
    shot(ctx)
    return VISION


def spa_b(ctx):
    ctx.call("navigate", url=ctx.url("/app"))
    wait(ctx, role_cond("link", "Pedidos"))
    s = RefSession(ctx, role="link", limit=10)
    s.do("click", {"name": "Pedidos"})
    wait(ctx, text_cond("pedidos pendientes"))
    return count_from(ctx.call("snapshot", text="pedidos pendientes", limit=3).result)


def spa_c(ctx):
    first = plan(ctx, [
        {"op": "navigate", "url": ctx.url("/app")},
        {"op": "wait", "condition": role_cond("link", "Pedidos")},
        {"op": "snapshot", "role": "link", "limit": 10},
    ])
    second = plan(ctx, [
        {"op": "click", **ref_of(plan_snapshot(first), name="Pedidos")},
        {"op": "wait", "condition": text_cond("pedidos pendientes")},
        {"op": "snapshot", "text": "pedidos pendientes", "limit": 3},
    ])
    return count_from(plan_snapshot(second))


def spa_d(ctx):
    snap = act(ctx, {"kind": "navigate", "url": ctx.url("/app")}, role_cond("link", "Pedidos"), True).result["snapshot"]
    final = act_click(ctx, snap, text_cond("pedidos pendientes"), True, name="Pedidos").result["snapshot"]
    return count_from(final)


def spa_check(answer, server, verify):
    status = verify("status")
    reached = status.get("url", "").endswith("/app/orders")
    if answer == VISION:
        return None if reached else False
    return reached and answer == 12


# ---------------------------------------------------------------- T6 modal / consent


def consent_a(ctx):
    a_open(ctx, "/consent")
    a_do(ctx, "click", x=530, y=420)
    a_do(ctx, "click", x=120, y=320)


def consent_b(ctx):
    ctx.call("navigate", url=ctx.url("/consent"))
    wait(ctx, role_cond("button", "Rechazar todo"))
    s = RefSession(ctx, role="button", limit=10)
    s.do("click", {"name": "Rechazar todo"})
    s.do("click", {"name": "Continuar"})  # the overlay removal mutated the DOM: expect one stale retry
    wait(ctx, text_cond("Continuado"))


def consent_c(ctx):
    first = plan(ctx, [
        {"op": "navigate", "url": ctx.url("/consent")},
        {"op": "wait", "condition": role_cond("button", "Rechazar todo")},
        {"op": "snapshot", "role": "button", "limit": 10},
    ])
    second = plan(ctx, [
        {"op": "click", **ref_of(plan_snapshot(first), name="Rechazar todo")},
        {"op": "snapshot", "role": "button", "limit": 10},
    ])
    plan(ctx, [
        {"op": "click", **ref_of(plan_snapshot(second), name="Continuar")},
        {"op": "wait", "condition": text_cond("Continuado")},
    ])


def consent_d(ctx):
    snap = act(ctx, {"kind": "navigate", "url": ctx.url("/consent")}, role_cond("button", "Rechazar todo"), True).result["snapshot"]
    after = act_click(ctx, snap, None, True, name="Rechazar todo").result["snapshot"]
    act_click(ctx, after, text_cond("Continuado"), name="Continuar")


def consent_check(answer, server, verify):
    return server.events("consent") == ["reject"] and server.events("continue") == ["1"]


# ---------------------------------------------------------------- T7 long page

LONG_BUTTON_Y, LONG_BUTTON_H = 5200, 40


def long_a(ctx):
    a_open(ctx, "/long")
    scroll_y = 0
    for _ in range(12):
        if LONG_BUTTON_Y + LONG_BUTTON_H <= scroll_y + VIEWPORT[1]:
            break
        scroll_y = a_do(ctx, "scrollBy", dy=700).result["scrollY"]
    a_do(ctx, "click", x=150, y=LONG_BUTTON_Y + LONG_BUTTON_H // 2 - scroll_y)


def long_b(ctx):
    ctx.call("navigate", url=ctx.url("/long"))
    wait(ctx, role_cond("button", "Confirmar lectura"))
    s = RefSession(ctx, role="button", limit=5)
    node = find(s.snapshot, name="Confirmar lectura")
    if node["rect"]["y"] + node["rect"]["height"] > VIEWPORT[1]:
        s.do("scrollTo", {"name": "Confirmar lectura"})
    s.do("click", {"name": "Confirmar lectura"})
    wait(ctx, text_cond("Gracias por leer"))


def long_c(ctx):
    first = plan(ctx, [
        {"op": "navigate", "url": ctx.url("/long")},
        {"op": "wait", "condition": role_cond("button", "Confirmar lectura")},
        {"op": "snapshot", "role": "button", "limit": 5},
    ])
    target = ref_of(plan_snapshot(first), name="Confirmar lectura")
    plan(ctx, [
        {"op": "scrollTo", **target},
        {"op": "click", **target},
        {"op": "wait", "condition": text_cond("Gracias por leer")},
    ])


def long_d(ctx):
    snap = act(ctx, {"kind": "navigate", "url": ctx.url("/long")}, role_cond("button", "Confirmar lectura"), True).result["snapshot"]
    ctx.call("scrollTo", **ref_of(snap, name="Confirmar lectura"))
    act_click(ctx, snap, text_cond("Gracias por leer"), name="Confirmar lectura")


def long_check(answer, server, verify):
    return server.events("long") == ["confirmed"]


# ---------------------------------------------------------------- T8 resource diagnostics (UC08)

ASSETS_EXPECTED = {"js": 3, "css": 2, "late": ["/assets/late.mjs"]}
UNAVAILABLE = "__unavailable__"


def _path(url):
    return urllib.parse.urlsplit(url).path


def _counts(records):
    js = sum(1 for r in records if r.get("resourceType") == "script")
    css = sum(1 for r in records if r.get("resourceType") == "stylesheet")
    return js, css


def assets_a(ctx):
    """Baseline without summaries: the full resource listing, plus screenshots."""
    a_open(ctx, "/assets/")
    first = ctx.call("resources", limit=500).result
    if "records" not in first:  # MCP `inspect resources` forces summaryOnly
        js, css = first["summary"]["byType"].get("script", 0), first["summary"]["byType"].get("stylesheet", 0)
        wait(ctx, text_cond("late-loaded"))
        shot(ctx)
        ctx.call("resources", limit=500)
        return {"js": js, "css": css, "late": UNAVAILABLE}
    js, css = _counts(first["records"])
    seen = {r["url"] for r in first["records"]}
    wait(ctx, text_cond("late-loaded"))
    shot(ctx)
    later = ctx.call("resources", limit=500).result["records"]
    late = sorted(_path(r["url"]) for r in later if r["url"] not in seen and r.get("resourceType") == "script")
    return {"js": js, "css": css, "late": late}


def assets_b(ctx):
    """Counts first (summaryOnly), then only the page of script records added later (cursor)."""
    ctx.call("navigate", url=ctx.url("/assets/"))
    wait(ctx, {"kind": "load"})
    summary = ctx.call("resources", summaryOnly=True).result["summary"]["byType"]
    js, css = summary.get("script", 0), summary.get("stylesheet", 0)
    wait(ctx, text_cond("late-loaded"))
    if ctx.transport.name == "mcp":  # no cursor and no records over MCP
        ctx.call("resources", type="script")
        return {"js": js, "css": css, "late": UNAVAILABLE}
    page = ctx.call("resources", type="script", cursor=js, limit=20).result
    return {"js": js, "css": css, "late": sorted(_path(r["url"]) for r in page.get("records", []))}


def assets_check(answer, server, verify):
    return answer == ASSETS_EXPECTED


# ---------------------------------------------------------------- T9 iframe


def frame_a(ctx):
    a_open(ctx, "/frame/")
    a_do(ctx, "click", x=181, y=179)
    a_do(ctx, "type", text=FRAME_CODE)
    a_do(ctx, "click", x=121, y=239)
    wait(ctx, text_cond("Código válido"))
    shot(ctx)


def frame_b(ctx):
    ctx.call("navigate", url=ctx.url("/frame/"))
    wait(ctx, role_cond("textbox", "Código"))
    s = RefSession(ctx, limit=20)
    s.do("fill", {"name": "Código"}, text=FRAME_CODE)
    s.do("click", {"name": "Validar", "role": "button"})
    wait(ctx, text_cond("Código válido"))


def frame_c(ctx):
    first = plan(ctx, [
        {"op": "navigate", "url": ctx.url("/frame/")},
        {"op": "wait", "condition": role_cond("textbox", "Código")},
        {"op": "snapshot", "limit": 20},
    ])
    snap = plan_snapshot(first)
    plan(ctx, [
        {"op": "fill", "text": FRAME_CODE, **ref_of(snap, name="Código")},
        {"op": "click", **ref_of(snap, name="Validar", role="button")},
        {"op": "wait", "condition": text_cond("Código válido")},
    ])


def frame_d(ctx):
    snap = act(ctx, {"kind": "navigate", "url": ctx.url("/frame/")}, role_cond("textbox", "Código"), True).result["snapshot"]
    act_click(ctx, snap, name="Código")
    act(ctx, {"kind": "fill", "text": FRAME_CODE})
    act_click(ctx, snap, text_cond("Código válido"), name="Validar", role="button")


def frame_check(answer, server, verify):
    return server.events("frame") == ["ok"]


# ---------------------------------------------------------------- registry

NA_RESOURCES = "resources no es un paso de plan ni una acción de act"

TASKS = [
    {
        "id": "T1-login",
        "title": "Login con secreto",
        "prompt": f"Inicia sesión en {{base}}/login con el correo {LOGIN_EMAIL} y la contraseña del secreto "
                  "de fixture. Confirma que aparece la bienvenida.",
        "check": login_check,
        "secret": LOGIN_SECRET,
        "policies": {"A": login_a, "B": login_b, "C": login_c, "D": login_d},
    },
    {
        "id": "T2-search",
        "title": "Buscar y leer top-3 (UC15)",
        "prompt": "Abre el buscador {base}/search/, busca \"rust\" y devuelve los títulos de los 3 primeros resultados.",
        "check": search_check,
        "policies": {"A": search_a, "B": search_b, "C": search_c, "D": search_d},
    },
    {
        "id": "T3-wizard",
        "title": "Formulario multipaso (select + checkbox)",
        "prompt": "En {base}/wizard/ rellena Nombre=Ada, País=Portugal, pulsa Siguiente, acepta las condiciones y envía.",
        "check": wizard_check,
        "policies": {"A": wizard_a, "B": wizard_b, "C": wizard_c, "D": wizard_d},
    },
    {
        "id": "T4-table",
        "title": "Extracción de tabla",
        "prompt": "Abre {base}/table y devuelve todas las filas del inventario como (producto, precio, stock).",
        "check": table_check,
        "policies": {"A": table_a, "B": table_b, "C": table_c, "D": table_d},
    },
    {
        "id": "T5-spa",
        "title": "Cambio de ruta SPA",
        "prompt": "En el panel {base}/app ve a Pedidos y di cuántos pedidos pendientes hay.",
        "check": spa_check,
        "policies": {"A": spa_a, "B": spa_b, "C": spa_c, "D": spa_d},
    },
    {
        "id": "T6-consent",
        "title": "Descartar modal de consentimiento",
        "prompt": "En {base}/consent rechaza todas las cookies y pulsa Continuar.",
        "check": consent_check,
        "policies": {"A": consent_a, "B": consent_b, "C": consent_c, "D": consent_d},
    },
    {
        "id": "T7-long",
        "title": "Página larga con scroll",
        "prompt": "En {base}/long pulsa el botón \"Confirmar lectura\" que está al final de la página.",
        "check": long_check,
        "policies": {"A": long_a, "B": long_b, "C": long_c, "D": long_d},
    },
    {
        "id": "T8-resources",
        "title": "Diagnóstico de recursos JS/CSS (UC08)",
        "prompt": "Abre {base}/assets/ y di cuántos JS y CSS cargaron; después lista los imports dinámicos "
                  "registrados tras la carga.",
        "check": assets_check,
        "policies": {"A": assets_a, "B": assets_b, "C": NA_RESOURCES, "D": NA_RESOURCES},
    },
    {
        "id": "T9-iframe",
        "title": "Formulario dentro de iframe",
        "prompt": f"En {{base}}/frame/ escribe el código {FRAME_CODE} en el formulario del iframe y pulsa Validar.",
        "check": frame_check,
        "policies": {"A": frame_a, "B": frame_b, "C": frame_c, "D": frame_d},
    },
]

STRATEGIES = {
    "A": "baseline: coordenadas + screenshot tras cada paso, sin snapshot",
    "B": "snapshot compacto + acciones por ref, re-snapshot solo si hace falta",
    "C": "plan tipado (una llamada cuando es posible)",
    "D": "act (acción + espera + observación en una llamada)",
}
