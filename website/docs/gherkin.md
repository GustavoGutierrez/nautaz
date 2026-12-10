---
title: Gherkin tests
description: Write end-to-end tests as Gherkin feature files in English or Spanish, with tables, embedded plans, project aliases and shared spaces, run them against real Chromium and turn a recorded session into a test.
---

# Gherkin tests

`nautaz gherkin` runs a `.feature` file against the window or daemon that owns the socket. The
steps are a closed vocabulary of typed phrases in English and Spanish (Cucumber Expressions):
every step matches exactly one definition or fails with a precise error. No model is involved
when the test runs, so a run is deterministic.

The files themselves are standard Gherkin, read with the official Cucumber parser: keywords in
any Gherkin language, `Background`, `Scenario Outline`, `Rule`, tables and doc strings. What is
fixed is the step vocabulary: there are no step definitions in code, so a feature written for
another Cucumber project runs only when its steps match Nautaz phrases or the
[project aliases](#project-phrases-aliases) you define.

## A small feature

This feature tests the sign-in page from the [quick start](/docs/quick-start#_0-a-page-to-test):

```gherkin
Feature: Sign in

  Scenario: A visitor signs in with an email
    Given a clean space of 1280 by 800
    And I navigate to "/"
    Then the title is "Demo"
    When I fill "Email" with "agent@example.test"
    And I click the button "Sign in"
    Then the URL contains "/done.html"
    And I see "Signed in"
```

Elements are found by role and accessible name (`the button "Sign in"`, the field `"Email"`),
the way people and screen readers see them, and steps wait up to 5 seconds for an element that
appears late. Spanish works too: start the file with `# language: es` and write `Dado`,
`Cuando`, `Entonces`.

## Run it

```bash
nautaz gherkin signin.feature --dry-run                                  # resolve every step, no browser
nautaz gherkin signin.feature --base-url http://127.0.0.1:8765           # run against the window or daemon
nautaz gherkin signin.feature --base-url http://127.0.0.1:8765 --json-report report.json --junit report.xml
```

```text
Feature: Sign in
  PASS A visitor signs in with an email (893 ms)
    PASS Given a clean space of 1280 by 800 (5 ms)
    PASS And I navigate to "/" (341 ms)
    …
Summary: 1 scenarios, 1 passed, 0 failed, 0 skipped, 893 ms
```

Each scenario (and each Examples row) runs in a fresh space that is closed afterwards. Every
step is resolved before the space is created, so a typo fails the scenario without touching the
browser.

| Exit code | Meaning |
| --- | --- |
| 0 | Every scenario passed (flaky ones included; `--dry-run`: every step resolved). |
| 1 | An assertion failed: element not found, `EXPECT_FAILED`, unknown step… |
| 2 | The run could not start: bad file, option or feature. |
| 3 | Infrastructure: no daemon, engine unavailable, renderer crashed. |
| 4 | Timeout: `WAIT_TIMEOUT`, `PLAN_TIMEOUT`… |
| 5 | Cancelled: `cancel`, or the runner got SIGINT/SIGTERM. |

## The vocabulary

| Kind | Examples |
| --- | --- |
| Setup | `a clean space of {int} by {int}`, `I navigate to {string}`, `the fixture app at {string}` |
| Input | `I fill {string} with {string}`, `I fill {string} with secret {secret}`, `I click the {role} {string}`, `I click {string}`, `I type {string}`, `I press {key}`, `I select {string} in {string}`, `I check {string}`, `I hover {string}`, `I drag {string} to {string}`, `I upload {string} to {string}` |
| Assertions | `I see {string}`, `I do not see {string}`, `I see the {role} {string}`, `the {role} {string} is {state}`, `the field {string} has value {string}`, `I see {int} elements with role {role}`, `the URL is {string}`, `the URL contains {string}`, `the title is {string}`, `there are no unexpected JavaScript errors` |
| Tables and text | `I fill the form:`, `I see the rows:`, `I type:`, `I run the plan:` |
| Evidence | `I capture evidence`, `I wait {duration}` |

```bash
nautaz gherkin --list-steps                           # the whole vocabulary as JSON
nautaz gherkin suggest 'I clik the buton "Sign in"'   # closest steps for a text
```

An unknown step fails with `UNKNOWN_STEP` and up to three suggestions. A parameter that does
not fit (role `buton`, `99999 ms`) fails with `INVALID_STEP_PARAMETER`.

## Tables and embedded plans

```gherkin
When I fill the form:
  | field    | value          |
  | Email    | a@example.test |
And I fill the form:
  | field    | secret   |
  | Password | PASSWORD |
And I run the plan:
  """json
  {"steps": [{"op": "press", "key": "Tab"}, {"op": "type", "text": "${secret_PIN}"}]}
  """
```

`I run the plan:` takes a [plan](/docs/pages#several-steps-in-one-call-plan) as JSON; inside it,
`${secret_NAME}` is resolved from your secrets just before it is sent.

## Secrets and base URLs

```bash
export NAUTAZ_SECRET_PASSWORD=...       # in your own shell or CI secret store
nautaz gherkin login.feature --base-url http://127.0.0.1:8080
nautaz gherkin login.feature --base-url http://127.0.0.1:8080 --secret PASSWORD="$PASSWORD"
```

`--base-url` resolves relative paths such as `"/login"`. A step like
`I fill "Password" with secret PASSWORD` types the value of `NAUTAZ_SECRET_PASSWORD` (or
`--secret PASSWORD=…`), and the value is redacted from every report and log. Features carry
secret **names**, never values.

## Project phrases: aliases

A project can name its own phrases as compositions of existing steps, in a JSON file loaded with
`--steps`. There is no code and no shell:

```json
{
  "schema": "nautaz.steps/v1",
  "steps": [
    {
      "id": "login.as",
      "lang": "en",
      "expression": "I sign in as {string} with secret {secret}",
      "steps": [
        "the fixture app at \"/login\"",
        "I fill \"Email\" with {1}",
        "I fill \"Password\" with secret {2}",
        "I click the button \"Sign in\""
      ]
    }
  ]
}
```

```bash
nautaz gherkin features/login.feature --steps steps.nautaz.json --step-timeout 9000
```

`{N}` is the text of parameter N. `--steps` also works with `--dry-run`, `--list-steps` and
`suggest`.

## Share one space across scenarios

Tag a `Rule` with `@shared-space` and its scenarios run in one space, in file order, so a login
done in the Background carries over. The Background then runs once. `--step-timeout MS`
(1000–60000, default 5000) gives slow pages more time for lookups and assertions.

## Tags and reports

```bash
nautaz gherkin suite.feature --tags @smoke --tags '~@wip'             # AND across flags, ~ excludes
nautaz gherkin suite.feature --json-report r.json --junit r.xml --ctrf ctrf.json --messages run.ndjson
```

Reports are written even when scenarios fail. `--messages` writes Cucumber Messages NDJSON
(schema 35.0.0) that any Cucumber tool can read. For retries, evidence per scenario and CI, see
[CI and QA projects](/docs/ci).

## Turn a recorded session into a test

After a session was recorded and exported as [evidence](/docs/evidence), `promote` writes a
repeatable case, offline:

```bash
nautaz gherkin promote artifacts/evidence/SESSION --base-url http://127.0.0.1:8765 --until 12 --out-dir case
nautaz gherkin case/case.feature --dry-run
nautaz gherkin case/case.feature --base-url http://127.0.0.1:8765
```

It writes `case.feature` and `case.plan.json` and validates both; it never runs them. By default
the case ends at the first failure, so it reproduces the bug; `--until` the last passing step
gives a regression test that passes now. Typed text always becomes a secret placeholder, and
steps that need a look are marked `# REVIEW`, `# UNSUPPORTED` or `# OMITTED`.

### Export to Playwright

If your team already runs `@playwright/test`, promote the same session to a TypeScript test
instead (or `--format all` for both):

```bash
nautaz gherkin promote artifacts/evidence/SESSION --base-url http://127.0.0.1:8765 --until 12 --format playwright --name "Checkout flow" --out-dir tests
NAUTAZ_SECRET_EMAIL=… NAUTAZ_SECRET_PASSWORD=… npx playwright test tests/checkout-flow.spec.ts
```

It writes one `checkout-flow.spec.ts` that imports only `@playwright/test`: locators become
`getByRole`, `getByText` or `locator`, assertions become `expect(…)` matchers, and secrets are
read from the same `NAUTAZ_SECRET_*` variables, listed at the top of the file. A step Playwright
cannot express stays as a `// nautaz:` comment, with `test.fixme` when skipping it would change
what the test checks; the summary lists them. No `playwright.config.ts` is written.

The full vocabulary, parameter types and gotchas are in
[`references/gherkin.md`](https://github.com/GustavoGutierrez/nautaz/blob/main/skills/nautaz-browser/references/gherkin.md).
