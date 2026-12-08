---
title: Assertions and visual checks
description: Check outcomes with expect — text, URL, title, count, state, value, attribute and screenshots against a baseline — as single calls or as steps of a plan.
---

# Assertions and visual checks

`expect` makes one assertion and retries it until it holds or `timeoutMs` runs out (5 s by
default, 30 s at most). Pass or fail is decided outside the page, and a failure tells you why.

```bash
nautaz cli expect '{"space":"SP","assert":{"kind":"text","text":"Order confirmed"}}'
nautaz cli expect '{"space":"SP","assert":{"kind":"url","url":"/checkout/done","match":"contains"},"timeoutMs":10000}'
nautaz cli expect '{"space":"SP","assert":{"kind":"value","locator":{"role":"textbox","name":"City"},"value":"Madrid"}}'
nautaz cli expect '{"space":"SP","assert":{"kind":"count","locator":{"selector":"li.item"},"equals":3}}'
nautaz cli expect '{"space":"SP","assert":{"kind":"state","locator":{"selector":"#spinner"},"state":"visible"},"not":true}'
```

## Kinds

| `kind` | Passes when |
| --- | --- |
| `text` | The page's visible text (or one located element's) contains the text; `match:"exact"` for the whole string. |
| `url` | The current URL matches (`contains`, `exact`, `regex`). |
| `title` | The document title matches. |
| `count` | The number of visible matches fits `equals`, `min` or `max`. |
| `state` | The element is `visible`, `hidden`, `enabled`, `disabled`, `checked`, `unchecked`, `focused` or `editable`. |
| `value` | A form field's value matches. |
| `attribute` | An attribute is present, and matches `value` if given. |
| `screenshot` | The capture matches a saved baseline (below). |

`not:true` inverts any kind except `screenshot`. Locators are the same as in
[`find`](/docs/pages#find-one-element). Add `crossOriginFrames:true` to look inside cross-origin
iframes.

## When it fails

```jsonc
{"code":"EXPECT_FAILED","message":"expected value of {role:textbox,name:City} to equal \"Madrid\"; actual \"Madri\"",
 "reason":"mismatch","expected":{…},"actual":{"value":"Madri"},"attempts":42,"elapsedMs":5003}
```

| `reason` | What to do |
| --- | --- |
| `mismatch` | Compare `expected` with `actual`. |
| `noMatch` | The locator found nothing; up to 5 `candidates` of the same role are listed. |
| `ambiguous` | The locator found several elements; tighten it with the `candidates`. |
| `sizeMismatch`, `environmentMismatch` | A visual capture of another size or device pixel ratio. |

`actual` is redacted for sensitive fields and typed secrets.

## Visual comparison against a baseline

The first run saves the baseline; later runs compare against it:

```bash
nautaz cli expect '{"space":"SP","assert":{"kind":"screenshot","baseline":"home-hero","updateBaseline":true}}'
nautaz cli expect '{"space":"SP","assert":{"kind":"screenshot","baseline":"home-hero","maxDiffRatio":0.001,"mask":[{"x":0,"y":0,"width":300,"height":40}]}}'
```

- Pixels are compared by perceptual (YIQ) distance with a `threshold` (0.1 by default);
  `maxDiffPixels` or `maxDiffRatio` sets how many may differ.
- `mask` hides clocks, counters and animations, by ref or rectangle (up to 16).
- Antialiased edge pixels are ignored by default (`ignoreAntialiasing:false` counts them).
- On failure Nautaz writes `<screenshots>/diffs/<id>-actual.png` and `-diff.png` (red =
  different, yellow = antialiased and ignored, blue = masked) and returns their paths.
- A missing baseline answers `EXPECT_BASELINE_MISSING`. Updating a baseline needs the lease when
  the space is claimed.
- Baselines live in `<screenshots>/baselines` by default. Move them into your repository with
  `--baselines-dir`, `NAUTAZ_BASELINES_DIR` or `artifacts setDirs`; `artifacts prune` never
  deletes them.

## Assertions inside a plan

A plan with `expect` steps is a compact, deterministic test body:

```bash
nautaz cli plan '{"space":"SP","steps":[{"op":"click","ref":"r6"},{"op":"expect","assert":{"kind":"url","url":"/welcome"}},{"op":"expect","assert":{"kind":"text","text":"Welcome"}}]}'
```

A failed step keeps its `details`, and `planError.code` is `EXPECT_FAILED`. Over MCP, `observe`
with `action:"expect"` checks one thing and `run` takes the same steps.

## Waits versus assertions

`wait` waits for a condition and answers `WAIT_TIMEOUT`; `expect` checks an outcome and explains
the failure. Use `wait` to synchronize (after `navigate`, after an action that loads data) and
`expect` to verify what the test is about.

## Next steps

- [Gherkin tests](/docs/gherkin): the same assertions as readable steps.
- [Review findings as checks](/docs/review#turn-a-finding-into-a-check): audits and styles that
  fail until a defect is fixed.
