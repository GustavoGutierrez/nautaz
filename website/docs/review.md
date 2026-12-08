---
title: Responsive review and audits
description: Review one page on mobile, tablet and desktop at once with review groups, audit accessibility and layout per viewport, simulate user preferences and turn findings into repeatable checks.
---

# Responsive review and audits

Open the same page on several devices side by side, audit each one, try it with simulated user
preferences, and keep every defect you find as a check that fails until it is fixed.

## Responsive groups

A group opens 2–4 spaces at once with different viewports. The first one leads:

```bash
nautaz cli group '{"action":"create","presets":["mobile","tablet","desktop"],"url":"https://example.com/"}'
nautaz cli group '{"action":"sync","group":"g1","scroll":true,"navigation":true}'
nautaz cli group '{"action":"navigate","group":"g1","url":"https://example.com/pricing"}'
nautaz cli group '{"action":"status","group":"g1"}'
nautaz cli group '{"action":"dissolve","group":"g1","close":true}'
```

| Preset | Viewport |
| --- | --- |
| `mobile` | 390 × 844, DPR 3, touch |
| `tablet` | 820 × 1180, DPR 2, touch |
| `desktop` | 1440 × 900, DPR 1 |

- Presets are yours to edit (Settings › Viewports, or `group setPreset`); a preset can also be
  an inline `{width, height, dpr, touch}`.
- **Scroll sync** (opt-in) keeps every member on the same section: the element with a unique
  `id` nearest the top and its offset, else the same scroll fraction. **URL sync** repeats a
  navigation in the other members. Nothing bounces back.
- Capacity is checked first: over the 8-space limit, `SPACE_LIMIT` says how many fit and
  nothing opens. A member leased by another agent is skipped, never moved.
- In the window, **Responsive group** opens the three presets in one click; the members sit
  together in the mosaic with a bar to toggle scroll, URL and independent or synced mode.
- Over MCP: `workspace` with `action:"group"` (create, list, status, dissolve, presets) and
  `act` with `action:"group"` (navigate, sync, update).

## Audit accessibility and layout

`audit` is read-only and needs no lease:

```bash
nautaz cli audit '{"space":"SP"}'
nautaz cli audit '{"space":"SP","rules":["contrast.text","img.alt"],"includePasses":true}'
nautaz cli audit '{"space":"SP","scope":{"selector":"form#checkout"},"crossOriginFrames":true}'
```

| Rule | WCAG | Checks |
| --- | --- | --- |
| `name.interactive` | 4.1.2 | Buttons, links and widgets have an accessible name. |
| `img.alt` | 1.1.1 | Informative images have alternative text. |
| `form.label` | 1.3.1, 3.3.2, 4.1.2 | Form fields have a label (a placeholder alone fails). |
| `overflow.document` | 1.4.10 | The document is not wider than the viewport. |
| `overflow.element` | 1.4.10 | Elements that stick out past the viewport edges. |
| `contrast.text` | 1.4.3 | Text over solid colors reaches 4.5:1 (3:1 for large text). |

Each finding is `pass`, `fail`, `review` (applies but cannot be decided automatically, such as
text over a gradient) or `unsupported`, with the rule, a stable locator, the reason, what was
observed and expected, and a **fingerprint** that stays the same across runs. The same defect
in another viewport is another finding, so audit each viewport in its own space (a group does
that for you). `coverage` lists what was not audited, such as cross-origin iframes without
`crossOriginFrames:true`.

::: warning Partial automated checks
An audit catches common, computable defects. It is not a WCAG conformance claim: `review`
findings and everything an automated check cannot see still need a person.
:::

In the window, the inspector's **Accessibility** tab audits the selected space, filters by
status, rule and text, shows the coverage, highlights a finding's element, proposes a check and
opens the evidence. **Compare** reads one component across the group.

## Simulations

Review the page as people with other settings see it:

```bash
nautaz cli emulation '{"space":"SP","colorScheme":"dark","reducedMotion":"reduce"}'
nautaz cli emulation '{"space":"SP","forcedColors":"active","visionDeficiency":"deuteranopia"}'
nautaz cli emulation '{"space":"SP","clear":["visionDeficiency"]}'
```

| Field | Kind |
| --- | --- |
| `colorScheme`, `reducedMotion`, `contrast`, `reducedTransparency` | Site preference: only what the site declares with `@media` changes. |
| `forcedColors` | Rendering: Chromium repaints with the system palette. |
| `visionDeficiency` (`blurredVision`, `reducedContrast`, `achromatopsia`, `deuteranopia`, `protanopia`, `tritanopia`) | Rendering: a paint filter over the whole page. |

`clear` removes one simulation and keeps the rest; `reset:true` removes everything.
`capabilities.emulation.simulations` says which kind each one is.

## Compare one component across spaces

```bash
nautaz cli canopy '{"space":"MOBILE","action":"compare","spaces":["DESKTOP"],"read":"style","selector":".cta","properties":["font-size"]}'
```

The result has the value per space, the `differences`, and which spaces found nothing or
several matches. See [Canopy](/docs/canopy).

## Turn a finding into a check

Every finding with a persistent location carries `check`, a plan step that fails with
`EXPECT_FAILED` while the defect is there and passes once it is fixed:

```bash
nautaz cli plan '{"space":"SP","steps":[{"op":"navigate","url":"http://127.0.0.1:8765/shop"},{"op":"audit","rules":["img.alt"],"scope":{"selector":"img.hero"},"assert":true}]}'
```

`canopy style` and `canopy align` propose checks the same way (`proposedCheck`), for a color, a
font size or an alignment. A removed element fails with `ELEMENT_NOT_FOUND` or `NO_MATCH`, never
as a pass. Over MCP, `observe` `audit` takes `assert:true` and `run` takes the steps as returned.
