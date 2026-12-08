---
title: Canopy design tools
description: Canopy, the design QA tools built into Nautaz — diagnose why an element looks wrong, find the CSS rule behind a value, compare with a mockup, inspect and measure elements, read the real color and font, computed styles in forced states, alignment, X-Ray, grids, rulers and annotations for walkthroughs.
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

## Canopy for agents: causes, not pictures

When an agent implements UI or fixes a visual bug, a screenshot tells it that something is
wrong, not why. These reads return the cause in numbers, and need no lease.

```bash
nautaz cli canopy '{"space":"SP","action":"diagnose","selector":".card .title"}'
nautaz cli canopy '{"space":"SP","action":"spacing","selector":"ul.menu"}'
nautaz cli canopy '{"space":"SP","action":"cascade","selector":"#buy","properties":["color","padding"]}'
nautaz cli canopy '{"space":"SP","action":"reference","file":"mock/home.png"}'
nautaz cli canopy '{"space":"SP","action":"annotate","items":[{"selector":"#buy","label":"Covered by the toast"}],"screenshot":true}'
```

| Action | Answers |
| --- | --- |
| `diagnose` | Why an element looks wrong: clipped (which ancestor, how many px per side), covered (by which element, and why it wins: z-index, DOM order, or a stacking context it cannot leave), truncated text, a flex item wider than its parent, a touch target under 24 px, hidden. Each issue carries a hint. |
| `spacing` | The gaps between siblings, the usual gap, the one that differs, the item off the line the others share, and the insets against the container. `draw` shows a ruler per gap. |
| `cascade` | Which declaration set a value: selector, stylesheet and line, `!important`, the `style` attribute, inheritance, the declarations it beat, and each `var()` resolved to where the token is defined. |
| `reference` | The viewport against a mockup PNG (1×, 2× or 3×): the regions that differ with the element under each, a diff image, and an onion or difference overlay. |
| `annotate` | Numbered callouts anchored to elements, the legend in the answer and the capture in the same call. |

- **Before and after.** `save:"name"` on `diagnose` or `spacing`, fix the code, then the same
  call with `against:"name"`: the answer lists what was `fixed`, what is `new` and a `verdict`.
- **One call.** The drawing actions take `screenshot` (`true` or `"fullPage"`): the capture is
  taken once the overlay is painted and its path comes back in the answer.
- **Locators.** `ref`, `selector`, `role` + `name` or `text` on `inspect`, `measure`, `color`,
  `font`, `highlight` and the actions above; an ambiguous one answers with the candidates.
  `measure` also measures to the parent box or the viewport (`to:{"box":"parent"}`).
- The mockup is a PNG in the uploads folder; Nautaz does not read design files. Text rendering
  differs between a design tool and a browser, so read the regions, not just the ratio.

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
