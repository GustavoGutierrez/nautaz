---
title: Gherkin tests
description: Write end-to-end tests as Gherkin feature files in English or Spanish and run them against real Chromium with nautaz gherkin.
---

# Gherkin tests

`nautaz gherkin` runs a `.feature` file against the window or daemon that owns the socket. The
steps are a closed vocabulary of typed phrases in English and Spanish (Cucumber Expressions):
every step matches exactly one definition or fails with a precise error. No model is involved
when the test runs, so a run is deterministic.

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
the way people and screen readers see them. Spanish works too: start the file with
`# language: es` and write `Dado`, `Cuando`, `Entonces`.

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
Summary: 1 scenarios, 1 passed, 0 failed, 893 ms
```

| Exit code | Meaning |
| --- | --- |
| 0 | Every scenario passed (`--dry-run`: every step resolved). |
| 1 | A step or scenario failed. |
| 2 | The run could not start: bad file, bad option or no daemon. |

## Find the right phrase

```bash
nautaz gherkin --list-steps                           # the whole vocabulary as JSON
nautaz gherkin suggest 'I clik the buton "Sign in"'   # closest steps for a text
```

An unknown step fails with `UNKNOWN_STEP` and up to three suggestions. Projects can add their
own phrases as aliases of existing steps with `--steps steps.nautaz.json`.

## Secrets and base URLs

```bash
nautaz gherkin login.feature --base-url http://127.0.0.1:8080 --secret PASSWORD=...
```

`--base-url` resolves relative paths such as `"/login"`. A step like
`I fill "Password" with secret "PASSWORD"` types the value of `--secret PASSWORD=…` (or the
`NAUTAZ_SECRET_PASSWORD` variable), and the value is redacted from every report and log.

The full vocabulary, tables, DocStrings, tags and reports are documented in
[`references/gherkin.md`](https://github.com/GustavoGutierrez/nautaz/blob/main/skills/nautaz-browser/references/gherkin.md).
