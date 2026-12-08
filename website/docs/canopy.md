---
title: Canopy design tools
description: Canopy, the design QA tools built into Nautaz — inspect and measure elements, read the real color and font, computed styles in forced states, alignment, X-Ray, grids, rulers and annotations for walkthroughs.
---

# Canopy design tools

Canopy is a native port of the [Canopy Ruler](https://chromewebstore.google.com/detail/dgohjbfgfkocmjkmmjjbahgfphflidnn)
extension as one `canopy` command, for agents and for the window. Reads are cheap, return
compact JSON and need no lease; drawing overlays needs the lease when one is held.

## Safe overlays

Overlays live in one closed shadow root with `pointer-events: none`. They show in screenshots,
recordings and evidence, but never in `snapshot`, `text`, `html`, `meta`, `wait` or refs, and
they never intercept a click. `screenshot` with `hideOverlays:true` captures without them. They
work under strict CSP and Trusted Types.

## Inspect and measure

```bash
nautaz cli canopy '{"space":"SP","action":"inspect","selector":"#buy","highlight":true}'
nautaz cli canopy '{"space":"SP","action":"measure","from":{"ref":"r4"},"to":{"ref":"r5"},"draw":true}'
nautaz cli canopy '{"space":"SP","action":"color","x":420,"y":230}'
nautaz cli canopy '{"space":"SP","action":"font","selector":"h1"}'
```

| Action | Answers |
| --- | --- |
| `inspect` | Box model, computed styles, a unique selector, colors and WCAG contrast. |
| `measure` | The gap between two elements or points, edges, centers, overlap. |
| `color` | The pixel Chromium really painted (overlays hidden), the declared colors and contrast. |
| `font` | The declared stack, the font actually used and which `@font-face` was selected; whether bold or italic is synthesized. |
| `find` | Every match of a selector, text or role, numbered and highlighted. |
| `xray` | Overflowing elements, elements wider than the page, hidden and zero-size nodes. |
| `cssGrid`, `breakpoints`, `viewport` | Grid tracks, the active media range, viewport and scroll. |
| `page` | Technologies detected and the color palette. |

## Design QA: styles, states and alignment

```bash
nautaz cli canopy '{"space":"SP","action":"style","selector":"input","properties":["border-radius","border"]}'
nautaz cli canopy '{"space":"SP","action":"style","selector":"button.primary","state":"hover","properties":["background-color"]}'
nautaz cli canopy '{"space":"SP","action":"align","from":{"selector":"th span"},"to":{"selector":"td"},"axis":"x"}'
```

- `style` reads the computed CSS of every match from an allowlist; equal sides are folded
  (`"border-radius":"4px"`). `pseudo` reads `::before`, `::placeholder` and others. `state`
  forces `:hover`, `:focus` and friends only for the read: the mouse does not move and nothing
  stays forced.
- `align` compares one element with many (a header with every cell) or pairs by index and
  returns the `delta` of each; with a `tolerance` it becomes a finding and a check.
- `compare` reads the same component in two to four spaces side by side
  ([Responsive review](/docs/review#compare-one-component-across-spaces)).

## Grids, rulers and annotations

```bash
nautaz cli canopy '{"space":"SP","action":"grid","columns":12,"gutter":24,"maxWidth":1200}'
nautaz cli canopy '{"space":"SP","action":"pageRulers","on":true}'
nautaz cli canopy '{"space":"SP","action":"highlight","selector":"#cta","step":1,"label":"Open the menu"}'
nautaz cli canopy '{"space":"SP","action":"draw","verb":"clear"}'
nautaz cli canopy '{"space":"SP","action":"reset"}'
```

`draw` adds rectangles, ellipses, arrows, lines, notes and markers; `highlight` numbers steps
and follows its element; `laser` shows a passing pointer. Combined with
[`record`](/docs/captures#video) they make guided walkthroughs. Marks with `persist:true` and a
`selector` survive navigation; `status` lists what is active and `reset` clears it.

In the window, each panel shows a chip with the active Canopy layers, and the **…** menu turns
them on and off.
