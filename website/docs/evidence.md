---
title: Evidence and QA reports
description: Record what happened in a space as an evidence timeline and export a portable QA report — one offline HTML page with a replay, a repeatable test case, diagnostics, CTRF and SARIF, redacted for sharing and branded.
---

# Evidence and QA reports

Evidence records what an agent did in a space. Exported, it becomes a portable QA report: one
HTML file that anyone can open offline, without Nautaz.

## Record a session

```bash
nautaz cli evidence '{"space":"SP","action":"start","captureFrames":true}'
# … the agent or the test does its work …
nautaz cli evidence '{"space":"SP","action":"stop"}'
nautaz cli evidence '{"space":"SP","action":"export"}'
```

While active, evidence records every command on the space (with redacted arguments), page
events, console errors and, with `captureFrames`, a frame after each change. With
`captureSnapshots:true` it also keeps, after each change, the visible text of the page and its
controls (role and accessible name, never form values). Typed text, prompt answers, plan
variables, lease tokens and sensitive URL values are never stored.

`export` writes `<artifacts>/evidence/<session>/`:

| File | What it is |
| --- | --- |
| `report.html` | The portable QA report (or `report.zip` above 20 MiB). |
| `ctrf-report.json` | The results in CTRF 0.3.0 for CI dashboards. |
| `report.sarif` | SARIF 2.1.0, when the session has audit findings. |
| `timeline.json`, `index.html`, `frames/` | The raw timeline, a static viewer and the frames. |

## The portable QA report

`report.html` is self-contained: it opens with a double click, loads nothing from the network,
has a strict Content Security Policy and never re-runs the session. It holds:

- **Summary and conditions**: viewport, emulation, network, the steps that passed and failed.
- **Steps and assertions**, with the visual diffs of failed screenshot comparisons.
- **Findings** from audits, with WCAG references.
- **Replay**: the recorded steps, page events and console errors at their recorded times, with
  the frames before and after each moment (previous/next, play at 1–8×, a time scrubber) and
  three tabs per step: **Page** (the text and controls kept by `captureSnapshots`), **Network**
  (the requests the step started) and **Console** (its errors); an empty tab says why. ← and →
  move between steps, and `report.html#paso-7` opens the report on step 7. It only shows the
  evidence; it never touches the tested site.
- **Repeatable case**: the session as a Gherkin feature and a typed plan, up to the first
  failure. Typed text is always a `${secret_…}` placeholder. Write the files with
  [`nautaz gherkin promote`](/docs/gherkin#turn-a-recorded-session-into-a-test). The same case
  as a Playwright `.spec.ts` comes with a Copy button.
- **Diagnostics**: a network waterfall on one time axis (connection, waiting and download phases
  when the browser exposes them), each request and console error linked to its step, and the
  lab metrics of the run. `export` with `compare` set to an earlier session id adds the
  difference between the two runs.
- **Console, network and frames**, with filters by space, severity, type and free text, and
  charts that also have a table view.

Statuses are `pass`, `fail`, `review` (a person decides), `unsupported` and `skipped`. Reports
are in English or Spanish (`locale`).

## Share it safely

The default `share` profile redacts known secrets (typed values, sensitive plan variables, URL
tokens, route headers — raw, URL-encoded and base64), file names and local paths. **Pixels are
not redacted**, so look at the frames before sending a report:

```bash
nautaz cli evidence '{"space":"SP","action":"exportPreview","format":"html","locale":"en"}'
nautaz cli evidence '{"space":"SP","action":"export","format":"html","locale":"en","expect":"<manifestHash>","exclude":["frame-000004"]}'
```

1. `exportPreview` lists every frame and image with an id and a `manifestHash`, and writes
   nothing.
2. Export with the **same options**, plus `expect` (the hash) and `exclude` for frames that
   show something private. If anything changed since the preview, the export refuses with
   `EXPORT_CHANGED` instead of writing something else.
3. Hand over `report.html` (or `report.zip`) and `ctrf-report.json`.

`sections` hides parts of the report (`{"network":false}`, `{"replay":false}`…), and
`profile:"full"` keeps file names and paths for your own use.

## Brands

Reports carry the Nautaz brand in light and dark, or a brand of your own: issuer and recipient
logos, colors, footer and language. Colors without enough contrast are adjusted and reported.

```bash
nautaz cli artifacts '{"action":"setReportBrand","id":"acme","brand":{"name":"Acme QA","issuer":{"name":"Acme Corp","url":"https://acme.example"},"colors":{"primary":"#0055AA"},"footer":"Confidential","locale":"en"}}'
nautaz cli artifacts '{"action":"reportBrands"}'
nautaz cli evidence '{"space":"SP","action":"export","brand":"acme"}'
```

Manage brands in Settings › **Reports** (add, duplicate, delete, set as default, logos with the
system file chooser, a color picker with an eyedropper that takes a color from a page in the
mosaic, and a live contrast check) or with the `artifacts` actions `setReportBrand`,
`setDefaultReportBrand` and `deleteReportBrand`. Without `brand`, the saved default applies,
else the built-in Nautaz brand. Over MCP an agent can list brands and export with a saved one,
not change them.

## Activity and diagnosis without evidence

Even without evidence, every space keeps a short history:

```bash
nautaz cli activity '{"space":"SP","limit":30}'               # commands answered and page events
nautaz cli console '{"space":"SP","level":"error"}'
nautaz cli resources '{"space":"SP","summaryOnly":true}'
nautaz cli memory '{}'                                         # RAM of the app and per space
```

`activity` never carries parameters; it is the log the window's Activity tab shows.
