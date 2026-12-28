---
title: CI and QA projects
description: Run Nautaz browser tests in CI — headless daemon, exit codes that separate assertions from infrastructure, JUnit, CTRF and SARIF reports, bounded retries, evidence per scenario and nautaz.project/v1 profiles.
---

# CI and QA projects

In CI, Nautaz runs as a headless daemon and `nautaz gherkin` drives it. The exit code tells a
real failure from a broken environment, and every report is written even when tests fail.

## Quick path

```bash
SOCK="$(mktemp -d)/nautaz.sock"          # a private (0700) folder
env -u DISPLAY -u WAYLAND_DISPLAY nautaz serve --headless --socket "$SOCK" &
nautaz gherkin features/smoke.feature --socket "$SOCK" --base-url "$STAGING_URL" \
  --junit junit.xml --ctrf ctrf-report.json --json-report report.json \
  --retries 1 --evidence
status=$?
nautaz cli shutdown --socket "$SOCK"
exit $status
```

Secrets come from the CI secret store as `NAUTAZ_SECRET_<NAME>`; never print them.

## Exit codes

| Code | Class | Examples |
| --- | --- | --- |
| 0 | Pass | Every scenario passed, flaky ones included. |
| 1 | Assertion | `EXPECT_FAILED`, element not found, unknown step. |
| 2 | Usage | Bad file, option, feature or profile (`PROJECT_INVALID`). |
| 3 | Infrastructure | No daemon (`SOCKET_CONNECT`), engine unavailable, renderer crashed, space limit. |
| 4 | Timeout | `WAIT_TIMEOUT`, `ACT_TIMEOUT`, `PLAN_TIMEOUT`. |
| 5 | Cancelled | `cancel`, or SIGINT/SIGTERM to the runner (it cancels the running space and still writes the reports). |

With several classes in one run, the code is the first of cancelled > infrastructure > timeout >
assertion. A cancel or an infrastructure failure stops the run; the remaining scenarios are
reported as skipped.

## Reports

| Option | Output |
| --- | --- |
| `--junit FILE` | JUnit XML; failures carry their class (`<failure type>`, `<error type>`, `<skipped>`). |
| `--ctrf FILE` | CTRF 0.3.0, one test per scenario. |
| `--json-report FILE` | Nautaz's own JSON. |
| `--messages FILE` | Cucumber Messages NDJSON. |
| `--evidence` | A portable [`report.html`](/docs/evidence#the-portable-qa-report) per scenario, attached in JSON and CTRF; `--report-locale en\|es`. |

An exported evidence session with [audit](/docs/review#audit-accessibility-and-layout) findings
also writes `report.sarif` (SARIF 2.1.0), which code-scanning tools understand.

## Retries and flaky tests

`--retries N` (0–3) re-runs a scenario that failed an assertion or timed out — never after a
cancel or an infrastructure failure. A scenario that passes later is **flaky**: the run still
exits 0, and JUnit marks it with Maven Surefire's `flakyFailure`/`rerunFailure`, so CI
dashboards show it. The failed attempts stay in every report.

## A copyable example: `examples/ci/`

The repository's [`examples/ci/`](https://github.com/GustavoGutierrez/nautaz/tree/main/examples/ci)
has a fixture app with `/healthz`, a green suite, a suite that fails on purpose and a flaky one,
plus `run-qa.sh`:

```bash
NAUTAZ_BIN=nautaz STAGING_URL=https://staging.example.com NAUTAZ_SECRET_PASSWORD="$PASSWORD" \
  QA_RETRIES=1 examples/ci/run-qa.sh smoke
```

It starts the fixture (or uses `STAGING_URL`), waits for `READY_PATH` to answer 2xx, runs
`nautaz serve --headless` from a private socket folder, runs the suite with JUnit, CTRF, JSON
and evidence reports under `QA_OUT`, and always shuts the daemon down. The workflow
`.github/workflows/qa-example.yml` installs the released `.deb` and its
browser, runs it and uploads `QA_OUT`
with `if: always()`.

## Run a promoted case in Playwright

If CI already runs `@playwright/test`, promote a recorded session to a TypeScript test and
commit it next to the others:

```bash
nautaz gherkin promote artifacts/evidence/SESSION --base-url "$STAGING_URL" \
  --until 12 --format playwright --name "Checkout flow" --out-dir tests
NAUTAZ_SECRET_EMAIL="$EMAIL" NAUTAZ_SECRET_PASSWORD="$PASSWORD" NAUTAZ_UPLOADS="$PWD/fixtures" \
  npx playwright test tests/checkout-flow.spec.ts
```

- Secrets come from the same `NAUTAZ_SECRET_*` variables as `nautaz gherkin --secret`; the
  file lists them at the top and stops at load when one is missing.
- Uploaded files and `route` bodies are read from `NAUTAZ_UPLOADS`, the folder that holds them.
- A step Playwright cannot express stays as a `// nautaz:` comment (with `test.fixme` when
  skipping it changes the test). See [Export to Playwright](/docs/gherkin#export-to-playwright).
- The exported report shows the same `.spec.ts` in «Repeatable case», with a Copy button.

## QA projects: suites × viewports

A `nautaz.project/v1` profile keeps the whole setup in the repository, next to the features:

```json
{
  "schema": "nautaz.project/v1",
  "name": "shop",
  "baseUrl": "http://127.0.0.1:8765",
  "suites": [
    {"id": "smoke", "features": ["features/smoke.feature"]},
    {"id": "release", "features": ["features/release.feature"], "tags": ["not @wip"]}
  ],
  "viewports": ["mobile", "desktop", {"id": "wide", "width": 1920, "height": 1080}],
  "artifactsDir": "qa-out",
  "stepTimeoutMs": 5000,
  "concurrency": 2,
  "retries": 1,
  "evidence": "onFailure",
  "reportLocale": "en"
}
```

```bash
nautaz gherkin --project qa/nautaz.project.json --dry-run          # no daemon: profile + steps
nautaz gherkin --project qa/nautaz.project.json --socket "$SOCK" \
  --base-url "$STAGING_URL" --artifacts-dir "$OUT"
```

- The profile is checked before any daemon call; a bad field exits 2 with `PROJECT_INVALID`
  naming it. Paths are relative to the profile, never absolute or with `..`.
- Every suite runs once per viewport, in cells named `<suite>-<viewport>`; up to `concurrency`
  (1–4) cells run at once, each feature in its own clean spaces.
- Each run gets its own folder `<artifactsDir>/<name>/<runId>/` with `summary.json`, one
  `ctrf-report.json` for the whole run, a suite `report.html` that links each scenario's
  evidence, and one folder per cell.
- `evidence`: `always`, `onFailure` (failed and flaky scenarios) or `never`. A retried scenario
  keeps the report of its failed attempt.
- The exit code is the worst cell's.

`examples/ci/nautaz.project.json` and `run-qa.sh --project FILE` are a working example.
