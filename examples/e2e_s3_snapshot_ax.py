#!/usr/bin/env python3
"""Spec 024: `snapshot mode:"ax"`, `interactiveOnly`, `scopeRef`, deltas and `find`, with
real CEF and local fixtures only.

- AX and DOM give the same ref for the same element; click/fill by an AX ref.
- `interactiveOnly` (both modes), `scopeRef` (STALE_REFERENCE when gone), depth budget.
- `delta`/`since`: added/removed/changed after a mutation; `baseline:"missing"` after a
  navigation, a parameter change, an unknown id and with paging.
- `find`: role+name exact/contains, ambiguous matches, text, selector, invisible matches,
  AX mode, no lease, no `revision` change and no Canopy host.
- Same-origin iframe and closed/open shadow DOM in AX; a cross-origin iframe filled by the
  DOM probe and flagged `derivation:"dom-js"`.
- `snapshotId`, capabilities, plan steps, evidence and MCP `observe` (compact view).

Spec 030:
- R4: a cross-origin iframe gets its real AX tree through its own DevTools session (roles,
  states, `f<n>:r<m>` refs equal to `dom`, act by ref); `scopeRef` there keeps the DOM fill.
- R2: every row of an `interactiveOnly` snapshot stays actionable by ref; the MCP compact
  view turns the rows into an action list.
- R6: `act` `include.snapshot` returns a `snapshotId` a delta can start from; other
  parameters never evict a baseline; `delta` without `since` uses the latest with the same
  parameters.
- R3: with the debug-only `NAUTAZ_TEST_AX_FAULT=getFullAXTree`, a real DevTools error is
  `AX_UNAVAILABLE` (`snapshot` and `find`), never a silent DOM fallback.

Spec 036:
- R3: a cross-origin iframe nested in another cross-origin iframe (three sites:
  `127.0.0.1` > `localhost` > `nested.localhost`) gets its own AX tree through the session
  chain: AX states, refs and rects equal to `dom`, no `dom-js` fill, act by ref.
- R4: `scopeRef` on an `f<n>:r<m>` ref reads that frame's AX tree (first-level and nested),
  with `interactiveOnly`, and STALE_REFERENCE once the element is gone.

Headless, never a window; never pass --xephyr.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s3_snapshot_ax.py $PWD/target/debug/nautaz
"""
import json
import os
import pathlib

from gate_common import Daemon, Fixture, Mcp, run_gate, wait_until

MAIN = """<!doctype html><meta charset=utf-8><title>Login</title>
<style>body{font:14px sans-serif;margin:16px} iframe{width:320px;height:90px;border:0}</style>
<header><nav aria-label="Principal"><a href="#inicio">Inicio</a> <a href="#ayuda">Ayuda</a></nav></header>
<main>
<h1>Acceso</h1>
<form id=login onsubmit="event.preventDefault()">
  <label>Correo <input id=email name=email></label>
  <label>Contraseña <input id=pw type=password name=password></label>
  <label>Ciudad <input id=city name=city></label>
  <label><input id=remember type=checkbox> Recordarme</label>
  <button id=enter type=submit>Entrar</button>
  <button type=button>Entrar con Google</button>
  <button type=button disabled>Entrar más tarde</button>
</form>
<section id=list aria-label="Lista"><p>Texto de relleno de la sección.</p><button id=b1>Uno</button><button id=b2>Dos</button></section>
<div role=switch aria-checked=true tabindex=0>Wifi</div>
<select aria-label=Idioma><option>Español</option><option>English</option></select>
<table role=presentation><tr><td>Celda de maqueta</td></tr></table>
<fieldset><legend>Envío</legend><label><input type=radio name=ship> Rápido</label></fieldset>
<p id=forgot>Olvidé mi contraseña</p>
<p id=status>clicks:0 closed:0</p>
<button id=mutate type=button>Mutar</button>
<div style="display:none"><button>Oculto</button></div>
<div id=open></div><div id=closed></div>
<iframe id=same src="/inner"></iframe>
<iframe id=cross src="CROSS/xinner"></iframe>
</main>
<script>
let clicks = 0, closedClicks = 0;
const show = () => { document.getElementById('status').textContent = `clicks:${clicks} closed:${closedClicks}`; };
document.getElementById('enter').addEventListener('click', () => { clicks++; show(); });
document.getElementById('mutate').addEventListener('click', () => {
  document.getElementById('b2').remove();
  const added = document.createElement('button');
  added.textContent = 'Nuevo';
  document.getElementById('list').append(added);
  document.getElementById('remember').checked = true;
});
document.getElementById('open').attachShadow({mode:'open'}).innerHTML = '<button>Botón abierto</button>';
const closed = document.getElementById('closed').attachShadow({mode:'closed'});
closed.innerHTML = '<button id=cb>Botón cerrado</button>';
closed.getElementById('cb').addEventListener('click', () => { closedClicks++; show(); });
</script>"""
INNER = "<!doctype html><meta charset=utf-8><title>Inner</title><button>Botón interno</button><input aria-label='Campo interno'>"
XINNER = """<!doctype html><meta charset=utf-8><title>X</title>
<button onclick="this.textContent='Externo pulsado'">Botón externo</button>
<div role=switch aria-checked=false tabindex=0>Modo externo</div>
<label>Campo externo <input></label>"""
CONTROLS = """<!doctype html><meta charset=utf-8><title>Controles</title>
<style>body{font:14px sans-serif} .tall{height:1400px}</style>
<main><h1>Controles</h1>
<form onsubmit="event.preventDefault()">
<label>Nombre <input data-c></label>
<label>Buscar <input type=search data-c></label>
<label>Cantidad <input type=number data-c></label>
<label>Notas <textarea data-c></textarea></label>
<label><input type=checkbox data-c> Acepto</label>
<label><input type=radio name=r data-c> Uno</label>
<label>País <select data-c><option>Perú</option><option>Chile</option></select></label>
<button type=button data-c>Guardar</button>
<a href="#ancla" data-c>Enlace</a>
<div role=button tabindex=0 data-c>Botón ARIA</div>
<div role=tab tabindex=0 data-c>Pestaña</div>
<div class=tall></div>
<button type=button data-c>Abajo del todo</button>
</form></main>
<script>
window.hits = new Set();
for (const el of document.querySelectorAll('[data-c]')) {
  const mark = () => { window.hits.add(el); document.title = 'hits:' + window.hits.size; };
  el.addEventListener('click', mark); el.addEventListener('input', mark); el.addEventListener('change', mark);
}
</script>"""
OTHER = "<!doctype html><meta charset=utf-8><title>Otra</title><button>Otro</button>"
# Spec 036 R3/R4: a cross-origin frame (`localhost`) hosting another one (`nested.localhost`,
# a third site: Chromium resolves *.localhost to loopback by itself).
NEST = """<!doctype html><meta charset=utf-8><title>Anidado</title><h1>Anidado</h1>
<iframe src="CROSS/xmid" style="width:420px;height:220px;border:0"></iframe>"""
XMID = """<!doctype html><meta charset=utf-8><title>Medio</title><button>Botón medio</button>
<iframe src="LEAF/xleaf" style="width:320px;height:140px;border:0"></iframe>"""
XLEAF = """<!doctype html><meta charset=utf-8><title>Hoja</title>
<main aria-label="Hoja"><button onclick="this.textContent='Hoja pulsada'">Botón hoja</button>
<div role=checkbox aria-checked=true tabindex=0>Opción hoja</div>
<label>Campo hoja <input></label>
<button id=gone onclick="this.remove()">Quitar</button></main>"""


def body(session, results):
    lfx = Fixture({"/xleaf": XLEAF})
    leaf = lfx.base.replace("127.0.0.1", "nested.localhost")
    xfx = Fixture({"/xinner": XINNER, "/xmid": XMID.replace("LEAF", leaf)})
    cross = xfx.base.replace("127.0.0.1", "localhost")
    fx = Fixture({"/": MAIN.replace("CROSS", cross), "/inner": INNER, "/other": OTHER, "/controls": CONTROLS,
                  "/nest": NEST.replace("CROSS", cross)})
    daemon = Daemon(session, extra_args=["--headless"])
    check = results.check
    check("daemon ready", daemon.ready())
    space = daemon.create_space(1000, 900)
    daemon.goto(space, fx.base + "/")
    wait_until(lambda: daemon.call("frames", {"space": space}).get("frames") and len(daemon.call("frames", {"space": space})["frames"]) >= 3, timeout=10)

    caps = daemon.call("capabilities")
    check("capabilities list find", "find" in caps.get("commands", []), caps.get("commands"))
    check("capabilities.snapshot modes", caps.get("snapshot", {}).get("modes") == ["dom", "ax"], caps.get("snapshot"))
    check("capabilities.find", caps.get("find", {}).get("readOnly") is True, caps.get("find"))
    snap_caps = caps.get("snapshot", {})
    check("036 capabilities: nested frames and frame scopeRef by frame session",
          snap_caps.get("axNestedCrossOriginFrames") is True and snap_caps.get("axFrameScopeRef") == "frame-session"
          and snap_caps.get("defaultMode") == "dom", snap_caps)

    # --- AX vs DOM: same refs -------------------------------------------------------
    dom = daemon.call("snapshot", {"space": space, "limit": 500})
    ax = daemon.call("snapshot", {"space": space, "mode": "ax", "limit": 500})
    check("ax derivation", ax.get("derivation") == "ax", ax.get("derivation"))
    check("dom derivation", dom.get("derivation") == "dom-js", dom.get("derivation"))
    check("snapshotId present", isinstance(ax.get("snapshotId"), str) and ":" in ax["snapshotId"], ax.get("snapshotId"))

    def by_name(snapshot, name, role=None):
        for node in snapshot.get("nodes", []):
            if node.get("name") == name and (role is None or node.get("role") == role):
                return node
        return None

    dom_enter = by_name(dom, "Entrar", "button")
    ax_enter = by_name(ax, "Entrar", "button")
    check("Entrar in both modes", dom_enter and ax_enter, [dom_enter, ax_enter])
    check("same ref for Entrar", dom_enter and ax_enter and dom_enter["ref"] == ax_enter["ref"], [dom_enter, ax_enter])
    ax_email = by_name(ax, "Correo", "textbox")
    check("AX textbox named by its label", ax_email is not None, [n for n in ax["nodes"] if n.get("role") == "textbox"])
    dom_email = next((n for n in dom["nodes"] if n.get("tag") == "input" and "email" in (n.get("path") or "")), None)
    check("same ref for the email input", ax_email and dom_email and ax_email["ref"] == dom_email["ref"], [ax_email, dom_email])
    ax_remember = by_name(ax, "Recordarme", "checkbox")
    check("checkbox states", ax_remember and ax_remember.get("states", {}).get("checked") in (False, "false"), ax_remember)
    ax_disabled = by_name(ax, "Entrar más tarde", "button")
    check("disabled state", ax_disabled and ax_disabled.get("states", {}).get("disabled") is True, ax_disabled)
    check("hidden button not in AX", by_name(ax, "Oculto") is None)
    with_values = daemon.call("snapshot", {"space": space, "mode": "ax", "role": "textbox", "includeValues": True})
    ax_pw = by_name(with_values, "Contraseña", "textbox")
    check("password value redacted in AX", ax_pw and ax_pw.get("value") == "[redacted]", ax_pw)
    ax_city = by_name(ax, "Ciudad", "textbox")

    # R2: roles and names from Chromium's tree, not the DOM heuristics.
    switch = by_name(ax, "Wifi", "switch")
    check("R2 role=switch with checked state", switch and switch.get("states", {}).get("checked") in (True, "true"), switch)
    check("R2 option role from <select>", by_name(ax, "Español", "option") is not None or by_name(ax, "Idioma", "combobox") is not None,
          [n for n in ax["nodes"] if n.get("role") in ("option", "combobox", "listbox")])
    check("R2 role=presentation table has no table node", not any(n.get("role") == "table" for n in ax["nodes"]),
          [n.get("role") for n in ax["nodes"]])
    check("R2 <fieldset><legend> names the group", by_name(ax, "Envío", "group") is not None,
          [n for n in ax["nodes"] if n.get("role") == "group"])
    check("R2 DOM mode differs on role=switch name/state", by_name(dom, "Wifi") is None or "states" not in by_name(dom, "Wifi"),
          by_name(dom, "Wifi"))

    # Same-origin iframe and shadow DOM.
    inner = by_name(ax, "Botón interno", "button")
    check("same-origin iframe in AX", inner is not None and inner.get("frame"), inner)
    check("open shadow button in AX", by_name(ax, "Botón abierto", "button") is not None)
    closed_btn = by_name(ax, "Botón cerrado", "button")
    check("closed shadow button in AX", closed_btn is not None, closed_btn)
    check("cross-origin button absent without crossOriginFrames", by_name(ax, "Botón externo") is None)

    # --- act by AX ref --------------------------------------------------------------
    daemon.call("click", {"space": space, "ref": ax_enter["ref"]})
    clicks = _wait_text(daemon, space, "clicks:1")
    check("click by AX ref reaches the page", clicks, clicks)
    filled = daemon.call("fill", {"space": space, "ref": ax_city["ref"], "text": "Lima"})
    check("fill by AX ref", filled, filled)
    again = daemon.call("snapshot", {"space": space, "mode": "ax", "role": "textbox", "includeValues": True})
    city_now = by_name(again, "Ciudad", "textbox")
    check("value read back in AX", city_now and city_now.get("value") == "Lima", city_now)
    if closed_btn:
        ok, clicked = daemon.try_call("click", {"space": space, "ref": closed_btn["ref"]})
        check("click a closed-shadow AX ref", ok and _wait_text(daemon, space, "closed:1"), clicked)

    # --- interactiveOnly ------------------------------------------------------------
    inter = daemon.call("snapshot", {"space": space, "mode": "ax", "interactiveOnly": True, "limit": 500})
    roles = {n.get("role") for n in inter["nodes"]}
    check("interactiveOnly drops headings/paragraphs", "heading" not in roles and "paragraph" not in roles, roles)
    check("interactiveOnly keeps buttons/links/textboxes", {"button", "link", "textbox", "checkbox"} <= roles, roles)
    check("interactiveOnly smaller", inter["total"] < ax["total"], [inter["total"], ax["total"]])
    dinter = daemon.call("snapshot", {"space": space, "interactiveOnly": True, "limit": 500})
    check("DOM interactiveOnly", all(n.get("role") not in ("heading", "paragraph") for n in dinter["nodes"]) and dinter["count"] > 0,
          [n.get("role") for n in dinter["nodes"]])

    # --- scopeRef --------------------------------------------------------------------
    section = by_name(ax, "Lista", "region")
    check("region found", section is not None, [n for n in ax["nodes"] if n.get("role") in ("region", "section")])
    if section:
        scoped = daemon.call("snapshot", {"space": space, "mode": "ax", "scopeRef": section["ref"]})
        names = [n.get("name") for n in scoped["nodes"]]
        check("scopeRef AX limits to the subtree", "Uno" in names and "Dos" in names and "Entrar" not in names, names)
        dscoped = daemon.call("snapshot", {"space": space, "scopeRef": section["ref"]})
        dnames = [n.get("name") for n in dscoped["nodes"]]
        check("scopeRef DOM limits to the subtree", "Uno" in dnames and "Entrar" not in dnames, dnames)
    depth = daemon.call("snapshot", {"space": space, "mode": "ax", "maxDepth": 1, "limit": 500})
    check("maxDepth bounds AX depth", all(n["depth"] <= 1 for n in depth["nodes"]) and depth.get("depthTruncated") is True,
          [depth.get("depthTruncated"), max((n["depth"] for n in depth["nodes"]), default=0)])
    paged = daemon.call("snapshot", {"space": space, "mode": "ax", "limit": 3})
    check("AX paging", paged["count"] == 3 and paged.get("truncated") is True and paged.get("nextCursor") == 3, paged)
    page2 = daemon.call("snapshot", {"space": space, "mode": "ax", "limit": 3, "cursor": 3})
    check("AX cursor continues", page2["nodes"][0]["ref"] == ax["nodes"][3]["ref"], [page2["nodes"][0], ax["nodes"][3]])

    # --- delta -----------------------------------------------------------------------
    base = daemon.call("snapshot", {"space": space, "mode": "ax", "interactiveOnly": True, "limit": 500})
    _mutate(daemon, space, by_name(ax, "Mutar", "button"))
    delta = daemon.call("snapshot", {"space": space, "mode": "ax", "interactiveOnly": True, "delta": True, "since": base["snapshotId"]})
    d = delta.get("delta", {})
    added = [n.get("name") for n in d.get("added", [])]
    check("delta has no full nodes", "nodes" not in delta, list(delta))
    check("delta added", "Nuevo" in added, d)
    b2 = by_name(base, "Dos", "button")
    check("delta removed", b2 and b2["ref"] in d.get("removed", []), d)
    remember_change = next((c for c in d.get("changed", []) if ax_remember and c.get("ref") == ax_remember["ref"]), None)
    check("delta changed state", remember_change and remember_change.get("states", {}).get("checked") in (True, "true"), d.get("changed"))
    stale_two = daemon.call("click", {"space": space, "ref": b2["ref"]}, ok=False) if b2 else {}
    check("R3 removed AX ref is STALE_REFERENCE", stale_two.get("code") == "STALE_REFERENCE", stale_two)
    check("delta unchanged count", isinstance(delta.get("unchanged"), int) and delta["unchanged"] > 3, delta.get("unchanged"))
    check("delta since echoes the baseline", delta.get("since") == base["snapshotId"], delta.get("since"))
    latest = daemon.call("snapshot", {"space": space, "mode": "ax", "interactiveOnly": True, "delta": True})
    check("delta against the latest baseline: nothing changed", latest.get("delta", {}).get("added") == [] and latest["delta"].get("removed") == [], latest.get("delta"))
    params = daemon.call("snapshot", {"space": space, "mode": "ax", "delta": True, "since": latest["snapshotId"]})
    check("delta with other parameters falls back", params.get("delta", {}).get("baseline") == "missing" and params["delta"].get("reason") == "parameters" and params.get("nodes"), params.get("delta"))
    unknown = daemon.call("snapshot", {"space": space, "mode": "ax", "interactiveOnly": True, "delta": True, "since": "999:1"})
    check("delta with unknown id falls back", unknown.get("delta", {}).get("baseline") == "missing" and unknown.get("nodes"), unknown.get("delta"))
    bad = daemon.call("snapshot", {"space": space, "delta": True, "since": "nope"}, ok=False)
    check("bad since is INVALID_ARGUMENT", bad.get("code") == "INVALID_ARGUMENT", bad)
    dom_base = daemon.call("snapshot", {"space": space, "interactiveOnly": True})
    dom_delta = daemon.call("snapshot", {"space": space, "interactiveOnly": True, "delta": True, "since": dom_base["snapshotId"]})
    check("DOM delta too", dom_delta.get("derivation") == "dom-js" and "nodes" not in dom_delta and dom_delta.get("delta", {}).get("added") == [], dom_delta)
    before_nav = daemon.call("snapshot", {"space": space, "mode": "ax"})
    daemon.goto(space, fx.base + "/other")
    gone = daemon.call("snapshot", {"space": space, "mode": "ax", "delta": True, "since": before_nav["snapshotId"]})
    check("baseline gone after navigation", gone.get("delta", {}).get("baseline") == "missing" and gone["delta"].get("reason") == "navigated" and by_name(gone, "Otro"), gone.get("delta"))
    stale = daemon.call("snapshot", {"space": space, "scopeRef": section["ref"] if section else "r1"}, ok=False)
    check("scopeRef gone after navigation is STALE_REFERENCE", stale.get("code") == "STALE_REFERENCE", stale)
    daemon.goto(space, fx.base + "/")
    wait_until(lambda: len(daemon.call("frames", {"space": space})["frames"]) >= 3, timeout=10)

    # --- find ------------------------------------------------------------------------
    rev = daemon.call("snapshot", {"space": space, "limit": 1})["revision"]
    exact = daemon.call("find", {"space": space, "locator": {"role": "button", "name": "Entrar"}})
    check("find exact: one match", exact["total"] == 1 and exact["matches"][0]["name"] == "Entrar", exact)
    contains = daemon.call("find", {"space": space, "locator": {"role": "button", "name": "entrar", "exact": False}})
    check("find contains: ambiguous, all listed", contains["total"] == 3, contains)
    snap = daemon.call("snapshot", {"space": space})
    snap_enter = by_name(snap, "Entrar", "button")
    check("find ref = snapshot ref", snap_enter and exact["matches"][0]["ref"] == snap_enter["ref"], [exact["matches"], snap_enter])
    text = daemon.call("find", {"space": space, "locator": {"text": "olvidé"}})
    check("find by text", text["total"] >= 1 and text["matches"][0]["name"].startswith("Olvidé"), text)
    sel = daemon.call("find", {"space": space, "locator": {"selector": "#b1"}})
    check("find by selector", sel["total"] == 1 and sel["matches"][0]["name"] == "Uno", sel)
    hidden = daemon.call("find", {"space": space, "locator": {"role": "button", "name": "Oculto"}})
    check("find hides invisible matches", hidden["total"] == 0, hidden)
    hidden_all = daemon.call("find", {"space": space, "locator": {"role": "button", "name": "Oculto"}, "includeHidden": True})
    check("find includeHidden", hidden_all["total"] == 1 and hidden_all["matches"][0]["visible"] is False, hidden_all)
    nothing = daemon.call("find", {"space": space, "locator": {"role": "button", "name": "No existe"}})
    check("find no match is not an error", nothing["total"] == 0 and nothing["matches"] == [], nothing)
    in_frame = daemon.call("find", {"space": space, "locator": {"role": "button", "name": "Botón interno"}})
    check("find in same-origin iframe", in_frame["total"] == 1 and in_frame["matches"][0].get("frame"), in_frame)
    shadow = daemon.call("find", {"space": space, "locator": {"role": "button", "name": "Botón abierto"}})
    check("find in open shadow root", shadow["total"] == 1, shadow)
    axfind = daemon.call("find", {"space": space, "locator": {"role": "button", "name": "Entrar"}, "mode": "ax"})
    check("find AX mode", axfind["total"] == 1 and axfind["derivation"] == "ax" and axfind["matches"][0]["ref"] == exact["matches"][0]["ref"], axfind)
    axclosed = daemon.call("find", {"space": space, "locator": {"role": "button", "name": "Botón cerrado"}, "mode": "ax"})
    check("find AX reaches closed shadow", axclosed["total"] == 1, axclosed)
    limited = daemon.call("find", {"space": space, "locator": {"role": "button", "name": "Entrar", "exact": False}, "limit": 1})
    check("find limit", len(limited["matches"]) == 1 and limited["total"] == 3 and limited["truncated"] is True, limited)
    badloc = daemon.call("find", {"space": space, "locator": {"role": "button", "text": "x"}}, ok=False)
    check("find two locators is INVALID_ARGUMENT", badloc.get("code") == "INVALID_ARGUMENT", badloc)
    badsel = daemon.call("find", {"space": space, "locator": {"selector": "##"}}, ok=False)
    check("find invalid selector is an error", badsel.get("code") in ("INVALID_ARGUMENT", "INVALID_SELECTOR", "PROBE_FAILED"), badsel)
    after = daemon.call("snapshot", {"space": space, "limit": 1})["revision"]
    check("find does not change revision", after == rev, [rev, after])
    canopy = daemon.call("canopy", {"space": space, "action": "status"})
    check("find leaves Canopy off", "true" not in json.dumps(canopy.get("enabled", False)), canopy)
    token = daemon.call("space.claim", {"space": space, "owner": "e2e-ax", "ttlMs": 60000})["lease"]
    leased = daemon.try_call("find", {"space": space, "locator": {"role": "button", "name": "Entrar"}})
    check("find needs no lease", leased[0], leased)
    denied = daemon.call("click", {"space": space, "ref": exact["matches"][0]["ref"]}, ok=False)
    check("click still lease-gated", denied.get("code") == "LEASE_REQUIRED", denied)
    daemon.call("space.release", {"space": space, "lease": token})

    # --- R4: Canopy active, its host never shows ---------------------------------------
    grid = daemon.try_call("canopy", {"space": space, "action": "grid", "on": True})
    check("Canopy overlay enabled", grid[0], grid)
    with_canopy = daemon.call("snapshot", {"space": space, "mode": "ax", "limit": 500})
    names = json.dumps(with_canopy["nodes"], ensure_ascii=False).lower()
    check("R4 AX snapshot without Canopy nodes", "canopy" not in names, with_canopy["total"])
    canopy_find = daemon.call("find", {"space": space, "locator": {"selector": "nautaz-canopy"}})
    check("R4 find never matches the Canopy host", canopy_find["total"] == 0, canopy_find)
    daemon.try_call("canopy", {"space": space, "action": "reset"})

    # --- R4: cross-origin frame with its own AX tree --------------------------------------
    merged = daemon.call("snapshot", {"space": space, "mode": "ax", "crossOriginFrames": True, "limit": 500})
    ext = by_name(merged, "Botón externo", "button")
    check("R4 cross-origin node from its own AX tree", ext and "derivation" not in ext and ext.get("crossOrigin") is True and ext["ref"].startswith("f"), ext)
    ext_switch = by_name(merged, "Modo externo", "switch")
    check("R4 cross-origin role=switch with its AX state", ext_switch and ext_switch.get("states", {}).get("checked") is False and "derivation" not in ext_switch, ext_switch)
    ext_field = by_name(merged, "Campo externo", "textbox")
    check("R4 cross-origin textbox named by its label", ext_field is not None and ext_field["ref"].startswith("f"), ext_field)
    check("R4 no DOM fill left for that frame", not any(n.get("derivation") == "dom-js" for n in merged["nodes"]),
          [n for n in merged["nodes"] if n.get("derivation")])
    dom_merged = daemon.call("snapshot", {"space": space, "crossOriginFrames": True, "limit": 500})
    dom_ext = next((n for n in dom_merged["nodes"] if n.get("crossOrigin") and n.get("tag") == "button"), None)
    check("R4 same f<n>:r<m> ref in dom and ax", ext and dom_ext and ext["ref"] == dom_ext["ref"], [ext, dom_ext])
    check("R4 cross-origin rect is top-level", ext and dom_ext and ext["rect"] == dom_ext["rect"], [ext and ext.get("rect"), dom_ext and dom_ext.get("rect")])
    check("AX nodes keep ax derivation", by_name(merged, "Entrar", "button") and "derivation" not in by_name(merged, "Entrar", "button"), by_name(merged, "Entrar", "button"))
    xinter = daemon.call("snapshot", {"space": space, "mode": "ax", "crossOriginFrames": True, "interactiveOnly": True, "limit": 500})
    xroles = {n.get("role") for n in xinter["nodes"] if n.get("crossOrigin")}
    check("R4 interactiveOnly inside the cross-origin frame", {"button", "switch", "textbox"} <= xroles, xroles)
    if ext:
        clicked = daemon.try_call("click", {"space": space, "ref": ext["ref"]})
        check("R4 click by a cross-origin AX ref", clicked[0], clicked)
        renamed = wait_until(lambda: by_name(daemon.call("snapshot", {"space": space, "mode": "ax", "crossOriginFrames": True, "limit": 500}), "Externo pulsado", "button"), timeout=3)
        check("R4 the click reached the cross-origin page", renamed and renamed["ref"] == ext["ref"], renamed)
        fscoped = daemon.call("snapshot", {"space": space, "mode": "ax", "scopeRef": ext["ref"]})
        fnode = (fscoped.get("nodes") or [None])[0]
        check("036 R4 scopeRef in a cross-origin frame reads its AX tree",
              fscoped["count"] == 1 and fnode and "derivation" not in fnode and fnode["ref"] == ext["ref"]
              and fnode.get("crossOrigin") is True and fnode.get("frameId") == ext.get("frameId"), fscoped)
        check("036 R4 scoped frame node keeps the top-level rect", fnode and renamed and fnode["rect"] == renamed["rect"],
              [fnode and fnode.get("rect"), renamed and renamed.get("rect")])
    if ext_field:
        filled = daemon.try_call("fill", {"space": space, "ref": ext_field["ref"], "text": "hola"})
        check("R4 fill by a cross-origin AX ref", filled[0], filled)

    # --- plan, evidence ---------------------------------------------------------------
    daemon.call("evidence", {"space": space, "action": "start"})
    daemon.call("find", {"space": space, "locator": {"role": "button", "name": "Entrar"}})
    plan = daemon.call("plan", {"space": space, "steps": [
        {"op": "find", "locator": {"role": "button", "name": "Entrar"}, "as": "found"},
        {"op": "snapshot", "mode": "ax", "interactiveOnly": True, "as": "snap"},
    ]})
    check("plan find + ax snapshot", plan.get("ok") is True or all(s.get("ok") for s in plan.get("steps", [])), plan)
    exported = daemon.call("evidence", {"space": space, "action": "export"})
    timeline = pathlib.Path(exported.get("timeline") or pathlib.Path(exported["dir"]) / "timeline.json")
    ops = [entry.get("op") for entry in json.loads(timeline.read_text()).get("entries", [])]
    check("evidence records find", "find" in ops, ops)
    daemon.call("evidence", {"space": space, "action": "stop"})

    # --- MCP observe -------------------------------------------------------------------
    mcp = Mcp(daemon)
    try:
        error, compact = mcp.tool("observe", {"action": "snapshot", "space": space, "mode": "ax", "interactiveOnly": True})
        check("MCP observe ax snapshot", not error and compact.get("detail") == "compact" and compact.get("derivation") == "ax", compact)
        node = next((n for n in compact.get("nodes", []) if n.get("name") == "Recordarme"), None)
        check("MCP compact keeps states", node and "states" in node, node)
        # Spec 030 R2: an interactiveOnly result is a flat action list (no depth/rect rows).
        check("R2 MCP interactiveOnly rows", compact.get("interactiveOnly") is True and node and "rect" not in node and "depth" not in node, node)
        error, found = mcp.tool("observe", {"action": "find", "space": space, "role": "button", "name": "Entrar"})
        check("MCP observe find", not error and found.get("total") == 1 and isinstance(found["matches"][0]["rect"], list), found)
        error, mdelta = mcp.tool("observe", {"action": "snapshot", "space": space, "mode": "ax", "interactiveOnly": True, "delta": True})
        check("MCP observe delta", not error and "delta" in mdelta, mdelta)
        # R2: every control of an interactiveOnly snapshot keeps an actionable ref.
        daemon.goto(space, fx.base + "/controls")
        rows_error, rows = mcp.tool("observe", {"action": "snapshot", "space": space, "mode": "ax", "interactiveOnly": True, "limit": 500})
        full = daemon.call("snapshot", {"space": space, "mode": "ax", "interactiveOnly": True, "limit": 500})
        check("R2 MCP rows for every control", not rows_error and rows.get("count") == full["count"] and [r["ref"] for r in rows["nodes"]] == [n["ref"] for n in full["nodes"]], rows)
        expected = 12
        acted = []
        for row in rows.get("nodes", []):
            role = row.get("role")
            if role in ("textbox", "searchbox", "spinbutton"):
                params = {"space": space, "ref": row["ref"], "text": "7" if role == "spinbutton" else "x"}
                ok = daemon.try_call("fill", params)
            elif role == "combobox":
                ok = daemon.try_call("select", {"space": space, "ref": row["ref"], "label": "Chile"})
            else:
                ok = daemon.try_call("click", {"space": space, "ref": row["ref"]})
            acted.append((row.get("role"), row.get("name"), ok[0], None if ok[0] else ok[1]))
        hits = wait_until(lambda: daemon.call("status", {"space": space}).get("title") == f"hits:{expected}", timeout=3)
        check("R2 every interactiveOnly row is actionable by ref", len(acted) == expected and all(a[2] for a in acted) and hits,
              [acted, daemon.call("status", {"space": space}).get("title")])

        # R6: act include.snapshot gives a baseline; another parameter set never evicts.
        base = daemon.call("snapshot", {"space": space, "mode": "ax", "interactiveOnly": True, "limit": 500})
        guardar = by_name(base, "Guardar", "button")
        last = None
        for _ in range(3):
            last = daemon.call("act", {"space": space, "action": {"kind": "click", "ref": guardar["ref"]}, "include": {"snapshot": True}})
        act_id = (last or {}).get("snapshot", {}).get("snapshotId")
        check("R6 act include.snapshot returns a snapshotId", isinstance(act_id, str) and ":" in act_id, last and last.get("snapshot", {}).keys())
        kept = daemon.call("snapshot", {"space": space, "mode": "ax", "interactiveOnly": True, "delta": True, "since": base["snapshotId"]})
        check("R6 three act snapshots do not evict the ax baseline", "nodes" not in kept and kept.get("since") == base["snapshotId"], kept.get("delta"))
        latest = daemon.call("snapshot", {"space": space, "mode": "ax", "interactiveOnly": True, "delta": True})
        check("R6 delta without since uses the latest with the same parameters", "nodes" not in latest and latest.get("since") == kept["snapshotId"], [latest.get("since"), latest.get("delta")])
        chained = daemon.call("snapshot", {"space": space, "delta": True, "since": act_id})
        check("R6 delta chained from an act snapshot", "nodes" not in chained and chained.get("since") == act_id, chained.get("delta"))
        listed = mcp.rpc("tools/list")
        size = len(json.dumps({"tools": listed["result"]["tools"]}, separators=(",", ":")))
        # The catalog cap is 14 750 B since spec 043 (observe `audit`, canopy `compare`; `bench/mcp_sizes.py`).
        check("MCP tools/list within budget", size <= 14750, size)
    finally:
        mcp.close()

    # --- 036 R3: a cross-origin frame nested in another one, with its own AX tree ---------
    daemon.goto(space, fx.base + "/nest")
    wait_until(lambda: len(daemon.call("frames", {"space": space}).get("frames", [])) >= 3, timeout=10)
    nest_dom = wait_until(lambda: (lambda s: s if by_name(s, "Botón hoja", "button") else None)(
        daemon.call("snapshot", {"space": space, "crossOriginFrames": True, "limit": 500})), timeout=10)
    nest_ax = daemon.call("snapshot", {"space": space, "mode": "ax", "crossOriginFrames": True, "limit": 500})
    frames = daemon.call("frames", {"space": space})["frames"]
    leaf_frame = next((f for f in frames if f.get("origin", "").startswith("http://nested.localhost")), None)
    check("036 R3 nested frame is cross-origin to its cross-origin parent",
          leaf_frame and leaf_frame.get("crossOrigin") is True and leaf_frame.get("parentId") not in (None, "f0"), frames)
    leaf_button = by_name(nest_ax, "Botón hoja", "button")
    check("036 R3 nested frame node from its own AX tree",
          leaf_button and "derivation" not in leaf_button and leaf_button.get("crossOrigin") is True
          and leaf_frame and leaf_button.get("frameId") == leaf_frame["id"], leaf_button)
    leaf_box = by_name(nest_ax, "Opción hoja", "checkbox")
    check("036 R3 nested frame AX state", leaf_box and leaf_box.get("states", {}).get("checked") is True, leaf_box)
    check("036 R3 no DOM fill left", not any(n.get("derivation") == "dom-js" for n in nest_ax["nodes"]),
          [n for n in nest_ax["nodes"] if n.get("derivation")])
    dom_pairs = {n["ref"]: n["rect"] for n in (nest_dom or {}).get("nodes", []) if n.get("crossOrigin")}
    ax_pairs = {n["ref"]: n["rect"] for n in nest_ax["nodes"] if n.get("crossOrigin")}
    check("036 R3 same f<n>:r<m> refs and rects as dom", ax_pairs and ax_pairs == dom_pairs, [ax_pairs, dom_pairs])
    leaf_field = by_name(nest_ax, "Campo hoja", "textbox")
    if leaf_button and leaf_field:
        clicked = daemon.try_call("click", {"space": space, "ref": leaf_button["ref"]})
        pressed = wait_until(lambda: by_name(daemon.call("snapshot", {"space": space, "mode": "ax", "crossOriginFrames": True, "limit": 500}),
                                             "Hoja pulsada", "button"), timeout=3)
        check("036 R3 click by a nested AX ref", clicked[0] and pressed and pressed["ref"] == leaf_button["ref"], [clicked, pressed])
        filled = daemon.try_call("fill", {"space": space, "ref": leaf_field["ref"], "text": "hoja"})
        check("036 R3 fill by a nested AX ref", filled[0], filled)

    # --- 036 R4: scopeRef on a nested frame ref ---------------------------------------------
    leaf_main = by_name(nest_ax, "Hoja", "main")
    if leaf_main:
        scoped = daemon.call("snapshot", {"space": space, "mode": "ax", "scopeRef": leaf_main["ref"], "limit": 500})
        names = [(n.get("role"), n.get("name")) for n in scoped["nodes"]]
        check("036 R4 nested scopeRef reads the frame's AX tree",
              scoped.get("derivation") == "ax" and ("checkbox", "Opción hoja") in names
              and all("derivation" not in n and n["ref"].startswith(leaf_main["ref"].split(":")[0] + ":") for n in scoped["nodes"]), scoped)
        scoped_box = by_name(scoped, "Opción hoja", "checkbox")
        check("036 R4 nested scopeRef keeps AX states and refs", scoped_box and leaf_box and scoped_box["ref"] == leaf_box["ref"]
              and scoped_box.get("states", {}).get("checked") is True and scoped_box["rect"] == leaf_box["rect"], [scoped_box, leaf_box])
        inter = daemon.call("snapshot", {"space": space, "mode": "ax", "scopeRef": leaf_main["ref"], "interactiveOnly": True, "limit": 500})
        check("036 R4 nested scopeRef with interactiveOnly",
              {n.get("role") for n in inter["nodes"]} == {"button", "checkbox", "textbox"} and inter["count"] == 4, inter)
        gone = by_name(scoped, "Quitar", "button")
        if gone:
            daemon.call("click", {"space": space, "ref": gone["ref"]})
            stale = wait_until(lambda: (lambda r: r if not r[0] else None)(
                daemon.try_call("snapshot", {"space": space, "mode": "ax", "scopeRef": gone["ref"]})), timeout=3)
            check("036 R4 scopeRef on a removed frame element is STALE_REFERENCE",
                  stale and "STALE_REFERENCE" in json.dumps(stale[1]), stale)
    daemon.shutdown()

    # --- R3: a real DevTools failure is AX_UNAVAILABLE (debug-only fault hook) ------------
    os.environ["NAUTAZ_TEST_AX_FAULT"] = "getFullAXTree"
    try:
        faulty = Daemon(session, name="fault", extra_args=["--headless"])
    finally:
        del os.environ["NAUTAZ_TEST_AX_FAULT"]
    check("R3 fault daemon ready", faulty.ready())
    fspace = faulty.create_space(800, 600)
    faulty.goto(fspace, fx.base + "/")
    failed = faulty.call("snapshot", {"space": fspace, "mode": "ax"}, ok=False)
    check("R3 snapshot ax is AX_UNAVAILABLE from the real DevTools error",
          failed.get("code") == "AX_UNAVAILABLE" and failed.get("step") == "Accessibility.getFullAXTree"
          and "frameId" in failed.get("message", ""), failed)
    check("R3 no silent DOM fallback (no nodes)", "nodes" not in failed and failed.get("retry") == "mode:dom", failed)
    ffind = faulty.call("find", {"space": fspace, "locator": {"role": "button", "name": "Entrar"}, "mode": "ax"}, ok=False)
    check("R3 find ax is AX_UNAVAILABLE", ffind.get("code") == "AX_UNAVAILABLE", ffind)
    fdom = faulty.call("snapshot", {"space": fspace})
    check("R3 dom mode unaffected", fdom.get("derivation") == "dom-js" and fdom["count"] > 0, fdom.get("count"))
    fdomfind = faulty.call("find", {"space": fspace, "locator": {"role": "button", "name": "Entrar"}})
    check("R3 find dom unaffected", fdomfind["total"] == 1, fdomfind)
    faulty.shutdown()
    fx.close()
    xfx.close()
    lfx.close()


def _wait_text(daemon, space, needle):
    return wait_until(
        lambda: daemon.try_call("wait", {"space": space, "condition": {"kind": "text", "text": needle}, "timeoutMs": 200})[0],
        timeout=3,
    )


def _mutate(daemon, space, button):
    assert button, "Mutar button"
    daemon.call("click", {"space": space, "ref": button["ref"]})
    wait_until(lambda: daemon.call("find", {"space": space, "locator": {"role": "button", "name": "Nuevo"}})["total"] == 1, timeout=3)


if __name__ == "__main__":
    run_gate("e2e_s3_snapshot_ax", body)
