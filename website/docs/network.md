---
title: Network, storage and scripts
description: Mock or break requests with route, slow the network or CPU, fake a location and permissions, export HAR and performance traces, read localStorage, and the double key that keeps evaluate off by default.
---

# Network, storage and scripts

Everything on this page is per space and in memory: other spaces and your profile are never
affected, and `emulation` with `reset:true` undoes it.

## Mock or break requests: `route`

Routes are off until the space allows them:

```bash
nautaz cli policy '{"space":"SP","routes":"allow"}'
nautaz cli route '{"space":"SP","action":"add","rule":{"url":"*/api/cart","method":"GET","fulfill":{"status":200,"contentType":"application/json","body":"{\"items\":[]}"}}}'
nautaz cli route '{"space":"SP","action":"add","rule":{"url":"*/api/orders*","times":1,"fulfill":{"status":500,"contentType":"application/json","body":"{\"error\":\"boom\"}"}}}'
nautaz cli route '{"space":"SP","action":"add","rule":{"urlRegex":"\\.(png|jpg)$","abort":"blockedbyclient"}}'
nautaz cli route '{"space":"SP","action":"list"}'
nautaz cli route '{"space":"SP","action":"clear"}'
```

| Action | What the page sees |
| --- | --- |
| `fulfill` | Your status, headers and body, without touching the network. `bodyFile` reads a mock file (≤ 1 MiB) from the uploads folder. |
| `abort` | The request fails with a network error (`failed`, `timedout`, `namenotresolved`…). |
| `continue` | The real request, with headers you add; `{}` lets it through unchanged. |

Rules are checked in order and the first match wins; `url` is a glob (`*` matches anything) and
`urlRegex` a regular expression; `times` limits how often a rule applies. Up to 32 rules. The
page's own `fetch` and XHR, subresources, navigations and service-worker fetches are routed;
WebSocket handshakes are not. Intercepted requests are marked in `resources`, and the window
shows **Simulated network** on the panel.

## Slow network, offline, slow CPU

```bash
nautaz cli emulation '{"space":"SP","network":"slow3g"}'
nautaz cli emulation '{"space":"SP","network":{"latencyMs":300,"downloadKbps":1000,"uploadKbps":500}}'
nautaz cli emulation '{"space":"SP","network":"offline"}'
nautaz cli emulation '{"space":"SP","network":"none","cpuThrottling":4}'
```

While throttled, `metrics` and `trace` say `throttled:true`: never report those timings as real.

## Location, language, permissions, device

```bash
nautaz cli emulation '{"space":"SP","geolocation":{"latitude":35.6762,"longitude":139.6503,"accuracy":30},"permissions":{"geolocation":"grant"},"timezone":"Asia/Tokyo","acceptLanguage":"ja-JP,ja;q=0.9"}'
nautaz cli emulation '{"space":"SP","permissions":{"notifications":"grant","camera":"deny"}}'
nautaz cli emulation '{"space":"SP","dpr":2.0,"userAgent":"Mozilla/5.0 (Linux; Android 14) Mobile","touch":true}'
nautaz cli emulation '{"space":"SP","reset":true}'
```

A page only ever gets the coordinates you set, never your real location: coordinates need a
geolocation grant and a grant needs coordinates. Permissions (geolocation, notifications,
camera, microphone, clipboard) are denied by default. For accessibility simulations (forced
colors, contrast, color-vision deficiency…), see [Responsive review](/docs/review#simulations).

## Export the network and profile performance

```bash
nautaz cli har '{"space":"SP","urlContains":"/api/","resourceType":"xhr"}'   # HAR 1.2 file, no bodies
nautaz cli trace '{"space":"SP","action":"start"}'
# … do the thing …
nautaz cli trace '{"space":"SP","action":"stop"}'                             # long tasks, blocking time
nautaz cli metrics '{"space":"SP","scope":"page"}'                            # lab LCP, CLS, FCP, TTFB
```

The HAR is built from what `resources` recorded: redacted URLs, no bodies, no cookies. A trace
covers the whole browser, so one runs per process (`TRACE_BUSY`); open its file in Chrome
DevTools › Performance or in Perfetto. `metrics` are local lab numbers; INP stays unavailable
until a real interaction.

## Page storage

```bash
nautaz cli storage '{"space":"SP","action":"list"}'
nautaz cli storage '{"space":"SP","action":"get","keys":["theme","auth_token"]}'
nautaz cli storage '{"space":"SP","action":"set","area":"session","items":{"step":"2"}}'
nautaz cli storage '{"space":"SP","action":"indexedDb"}'
```

`localStorage` (default) or `sessionStorage` (`area:"session"`) of the origins loaded in the
space. Keys that name a credential (`token`, `auth`, `session`, `password`…) and JWT-shaped
values are always `[redacted]`, without their length. IndexedDB lists databases, stores and
counts, never values.

## JavaScript in the page: `evaluate`

Prefer `find`, `text`, `html`, `storage` and `expect`: they cover almost every need. `evaluate`
is **off by default** and needs two keys that only you can turn:

1. Start Nautaz with `--allow-evaluate` (or `NAUTAZ_ALLOW_EVALUATE=1`). No socket, CLI or MCP
   request can turn this on.
2. Allow the space: `nautaz cli policy '{"space":"SP","evaluate":"allow"}'`. MCP cannot.

```bash
nautaz serve --headless --allow-evaluate &
nautaz cli policy '{"space":"SP","evaluate":"allow"}'
nautaz cli evaluate '{"space":"SP","expression":"document.querySelectorAll(\"li\").length"}'
```

The script runs in an **isolated world**: it shares the DOM but not the page's globals. Running
in the page's own world needs a third key, `--allow-evaluate-main-world` plus
`policy evaluate:"main"`. Results are capped (16 KiB by default) and redacted; scripts time out
after 2 s by default (10 s at most). Without the keys you get `EVALUATE_DISABLED` or
`POLICY_DENY`. To keep a script away from third parties, allow your origin with a `continue`
route and `abort` everything else.
