---
title: Read and act on a page
description: The observe, act and verify loop of Nautaz — snapshots and refs, find, text and meta, waits, input by ref or locator, plans, frames, dialogs, popups, downloads and uploads.
---

# Read and act on a page

Agents work in a loop: **observe** the page with structured commands, **act** by ref, then
**verify** with a wait or an assertion. No screenshots are needed to find your way; they are for
visual questions. Examples use `nautaz cli`; over MCP the same commands are actions of
`observe`, `act` and `run`.

## Cheapest first

| Question | Ask Nautaz |
| --- | --- |
| Where am I? Did it load or fail? | `status` (URL, title, `phase`, navigation events, pending dialog) |
| What can I click or fill? | `snapshot` with `mode:"ax"` and `interactiveOnly:true` |
| Is element X there, how many, visible? | `find` with a locator |
| What does the page say? | `text` (plain or Markdown, paged) |
| The exact markup of one block | `html` with a `selector` and `strip` |
| SEO and head metadata | `meta` |
| Did my action work? | `expect` the outcome, or `wait` for a condition |
| Why is it broken? | `console` (`level:"error"`), `resources` (`summaryOnly`), `activity` |
| Several known steps | one `plan` |

## Snapshots and refs

```bash
nautaz cli snapshot '{"space":"SP","mode":"ax","interactiveOnly":true}'
```

Each node has a **ref** (`r12`, or `f3:r12` inside a cross-origin frame), a `role`, an
accessible `name` and its `states`. A ref is bound to the element itself: it stays valid while
the element exists, whatever else changes on the page. When the element is removed, replaced or
the page navigates, using the ref answers `STALE_REFERENCE` and nothing is sent: take a new
snapshot. Add `revision` only when you want strict mode (any DOM change invalidates the ref).

| Option | Use |
| --- | --- |
| `mode` | `dom` (default) or `ax` (Chromium's accessibility tree, same refs). |
| `interactiveOnly` | Only what you can act on. |
| `scopeRef`, `scope`, `role`, `text` | Narrow the snapshot to one region or kind of node. |
| `delta:true`, `since` | Only what changed since an earlier `snapshotId` (2–6 % of a full snapshot). |
| `crossOriginFrames:true` | Also read cross-origin iframes. |
| `includeValues`, `valueMaxChars` | Field values; sensitive ones are always `[redacted]`. |

## Find one element

`find` costs about 1 % of a snapshot and needs no lease:

```bash
nautaz cli find '{"space":"SP","locator":{"role":"button","name":"Sign in"}}'
```

A **locator** is exactly one of `{ref}`, `{role, name?, exact?}`, `{name}`, `{text}` or
`{selector}` (CSS, crossing open shadow roots and same-origin iframes). Names match exactly by
default after collapsing whitespace; `exact:false` makes them case-insensitive substrings. The
same locators are used by `expect`, `audit` and Gherkin.

## Read text, HTML and metadata

```bash
nautaz cli text '{"space":"SP","format":"markdown"}'
nautaz cli html '{"space":"SP","selector":"main article","strip":true}'
nautaz cli meta '{"space":"SP"}'
```

`text` pages long content with a `cursor` and leaves secrets out; `html` returns one block with
sensitive values and URLs redacted; `meta` lists title, canonical, robots, Open Graph,
JSON-LD, hreflang and heuristic `issues`.

## Wait

`navigate` returns as soon as the navigation starts. Pair every change with a wait:

```bash
nautaz cli wait '{"space":"SP","condition":{"kind":"load"}}'
nautaz cli wait '{"space":"SP","condition":{"kind":"text","text":"Saved"},"timeoutMs":5000}'
nautaz cli wait '{"space":"SP","condition":{"kind":"role","role":"alert","name":"Invalid password"}}'
nautaz cli wait '{"space":"SP","condition":{"kind":"networkQuiet","idleMs":500}}'
```

Conditions: `load` (load event and first painted frame), `domReady`, `selector`, `text`, `role`,
`url`, `networkQuiet` and `all` (up to 8 together). A condition not met in `timeoutMs` (up to
30 s) answers `WAIT_TIMEOUT`. To check an outcome rather than wait for it, use
[`expect`](/docs/assertions).

## Act

```bash
nautaz cli fill '{"space":"SP","ref":"r3","text":"agent@example.test"}'
nautaz cli click '{"space":"SP","ref":"r6"}'
nautaz cli click '{"space":"SP","locator":{"role":"button","name":"Sign in"}}'
nautaz cli press '{"space":"SP","key":"Enter"}'
nautaz cli select '{"space":"SP","ref":"r8","label":"Spain"}'
nautaz cli scrollTo '{"space":"SP","ref":"r20"}'
```

Acting by ref scrolls the element into view and checks that nothing covers it: a covered
element answers `TARGET_OBSCURED` with what covers it, and nothing is sent. `click`, `hover`,
`scrollTo` and `drag` also take a `locator`; it must match exactly one visible element
(`ELEMENT_NOT_FOUND` lists near names, `AMBIGUOUS_ELEMENT` lists candidates).

| Commands | Notes |
| --- | --- |
| `click`, `hover`, `drag`, `mouseMove`, `wheel` | Buttons, double and triple click, modifiers. |
| `type`, `fill`, `clear`, `press` | `type` inserts at the caret, `fill` replaces the value. Control characters are refused (`USE_PRESS`): send `press Enter` or `Tab`. |
| `select` | A `<select>` option by `value` or `label`, without the native popup. |
| `scrollTo`, `scrollBy` | To a ref, an edge or coordinates; Y positive is down. |
| `touch` | Real touch events: `tap`, `longPress`, `swipe`, `pinch`. |
| `navigate`, `back`, `forward`, `reload` | http and https only. |

## Several steps in one call: plan

A `plan` runs up to 64 typed steps in one round trip, stops at the first error by default and
takes variables:

```bash
nautaz cli plan '{"space":"SP","steps":[{"op":"navigate","url":"http://127.0.0.1:8765/"},{"op":"wait","condition":{"kind":"load"}},{"op":"find","locator":{"role":"button","name":"Sign in"}},{"op":"expect","assert":{"kind":"title","title":"Demo"}}]}'
```

`ok:true` only means the plan ran: read `completed`, `planError` and each `steps[].ok`.
Variables use `${name}`; values whose name looks secret (`password`, `token`, `pin`…) are
redacted in every output. Steps include every input action, `wait`, `snapshot`, `find`, `text`,
`screenshot`, `pdf`, `expect`, `route`, `emulation` and `audit`. There are no branches or loops:
for those, script the CLI or use the Python client in the skill.

## Frames, dialogs, popups and files

- **Frames**: same-origin iframes and open shadow DOM are read and acted on like the main page.
  Cross-origin iframes need `crossOriginFrames:true`; their refs look like `f3:r12`. `frames`
  lists the frame tree.
- **Dialogs**: `alert`, `confirm` and `prompt` block the page (`status.dialog`; reads answer
  `DIALOG_OPEN`) until you answer:
  `nautaz cli dialog '{"space":"SP","action":"accept","promptText":"Ada"}'`. `policy` with
  `dialogs:"accept"` or `"dismiss"` answers them automatically.
- **Popups**: `window.open` and `target=_blank` open a child space by default; `policy` with
  `popups:"sameSpace"` or `"block"` changes it.
- **Downloads** are denied until `policy` sets `downloads:"allow"`; files land in
  `<downloads>/<space>/` with a SHA-256.
- **Uploads**: `upload` arms the next file chooser with files from the uploads folder, then you
  click the file input. No system dialog ever opens.
- **Cookie banners** are never touched unless you send `consent`; prefer `reject`.

The complete list of commands and parameters is in
[`references/commands.md`](https://github.com/GustavoGutierrez/nautaz/blob/main/skills/nautaz-browser/references/commands.md).
