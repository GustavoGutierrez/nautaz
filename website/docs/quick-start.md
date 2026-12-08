---
title: Quick start
description: Open a space, navigate, read the page as a snapshot with refs, fill and click by ref, check the result with expect and take a screenshot, all from the Nautaz CLI.
---

# Quick start

This page drives a small sign-in page from a terminal with `nautaz cli`. Agents use the same
commands over [MCP](/docs/agents). Start the window (`nautaz`) or the daemon
(`nautaz serve --headless &`) first; see [Installation](/docs/installation).

Every call is `nautaz cli METHOD 'PARAMS_JSON'` and prints one JSON line with `"ok":true` and a
`result`, or `"ok":false` and an `error` with its `code`.

## 0. A page to test

Two static files and Python's web server are enough:

```bash
mkdir demo
echo '<!doctype html><title>Demo</title><form action="/done.html"><label>Email <input name="email" type="email"></label> <button>Sign in</button></form>' > demo/index.html
echo '<!doctype html><title>Done</title><h1>Signed in</h1>' > demo/done.html
python3 -m http.server 8765 -b 127.0.0.1 -d demo &
```

## 1. Open a space

```bash
nautaz cli capabilities          # "engine":"cef"; window.present:true when the window owns the socket
SP=$(nautaz cli space.create '{}' | python3 -c 'import json,sys; print(json.load(sys.stdin)["result"]["space"])')
```

`space.create` returns the id of a new, isolated space; the rest of this page keeps it in `$SP`.

## 2. Navigate and wait

```bash
nautaz cli navigate '{"space":"'"$SP"'","url":"http://127.0.0.1:8765/"}'
nautaz cli wait '{"space":"'"$SP"'","condition":{"kind":"load"}}'
```

`navigate` returns as soon as the navigation starts; `wait` blocks until the condition holds
(`load`, `text`, `selector`, `role`, `url`, `networkQuiet`…) or answers `WAIT_TIMEOUT`.

## 3. Read the page: snapshot and refs

```bash
nautaz cli snapshot '{"space":"'"$SP"'","mode":"ax","interactiveOnly":true}'
```

The result lists what you can act on. Each node has a `ref`, its `role` and its accessible
`name` (shortened here):

```jsonc
{"nodes":[{"ref":"r1","role":"textbox","name":"Email","editable":true, …},
          {"ref":"r2","role":"button","name":"Sign in", …}],
 "count":2, "snapshotId":"1:1", …}
```

Use the refs from your latest snapshot. A ref stays valid while its element exists; once it is
gone you get `STALE_REFERENCE`: take a new snapshot. To look for one element, `find` is much
cheaper than a snapshot:

```bash
nautaz cli find '{"space":"'"$SP"'","locator":{"role":"button","name":"Sign in"}}'
```

## 4. Act by ref

```bash
nautaz cli fill '{"space":"'"$SP"'","ref":"r1","text":"agent@example.test"}'
nautaz cli click '{"space":"'"$SP"'","ref":"r2"}'
```

Use the refs your snapshot returned. Acting by ref scrolls the element into view and checks
that nothing covers it (`TARGET_OBSCURED`) before sending the input.

## 5. Check the result with expect

`expect` makes one assertion and retries it until it holds or `timeoutMs` runs out:

```bash
nautaz cli expect '{"space":"'"$SP"'","assert":{"kind":"url","url":"/done.html","match":"contains"},"timeoutMs":10000}'
nautaz cli expect '{"space":"'"$SP"'","assert":{"kind":"text","text":"Signed in"}}'
```

On failure it answers `EXPECT_FAILED` with `expected`, `actual` and, for element assertions,
the closest `candidates`. Other kinds: `title`, `count`, `state`, `value`, `attribute` and
`screenshot` (visual comparison against a saved baseline).

## 6. Screenshot

```bash
nautaz cli screenshot '{"space":"'"$SP"'","mode":"fullPage"}'
```

The result has the `path` of the PNG in the artifacts folder. Agents should navigate with
snapshots, `find` and `expect`; screenshots are for visual questions.

## 7. Several steps in one call

A `plan` runs up to 64 steps in one round trip and, by default, stops at the first error:

```bash
nautaz cli plan '{"space":"'"$SP"'","steps":[{"op":"navigate","url":"http://127.0.0.1:8765/"},{"op":"wait","condition":{"kind":"load"}},{"op":"expect","assert":{"kind":"title","title":"Demo"}}]}'
```

## 8. Clean up

```bash
nautaz cli space.close '{"space":"'"$SP"'"}'
nautaz cli shutdown              # stops the daemon (or closes the window)
```

The full list of commands, with every parameter and limit, is in
[`references/commands.md`](https://github.com/GustavoGutierrez/nautaz/blob/main/skills/nautaz-browser/references/commands.md).

## Next steps

- [Connect your agent](/docs/connect) so it drives Nautaz over MCP.
- [Read and act on a page](/docs/pages): snapshots, locators, waits and plans in depth.
- [Assertions and visual checks](/docs/assertions) and [Gherkin tests](/docs/gherkin).
