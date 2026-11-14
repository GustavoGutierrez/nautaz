# Gherkin runner

`nautaz gherkin FEATURE` runs one `.feature` file through a running `nautaz serve` daemon (same
socket as `cli`). It never starts CEF and never needs a display. Parser: official `gherkin` 0.16.
Source: `crates/nautaz-interfaces/src/gherkin_runner.rs`.

## Command line

```bash
nautaz gherkin features/login.feature \
  --socket /tmp/nautaz.sock \
  --base-url http://127.0.0.1:8765 \
  --secret PASSWORD=demo-pass-123 \
  --allow-console-error expected-console-error \
  --tags @smoke --tags '~@skip' \
  --json-report report.json --junit report.xml
```

| Option | Meaning |
| --- | --- |
| `FEATURE` | exactly one feature file |
| `--socket PATH` | daemon socket (default as `cli`) |
| `--base-url URL` | http(s) base for fixture paths and relative `navigate` URLs |
| `--secret NAME=VALUE` | repeatable; names are upper-cased, non-alphanumerics become `_` |
| `--allow-console-error TEXT` | repeatable; console errors containing TEXT are ignored by the console step |
| `--tags EXPR` | repeatable. Separate flags are AND; commas inside one flag are OR; `~@tag` excludes. `@` is optional |
| `--json-report FILE` / `--junit FILE` | write reports (written even when scenarios fail) |

All options also accept `--opt=value`.

### Exit codes

| Code | When |
| --- | --- |
| 0 | every selected scenario passed |
| 1 | at least one step or scenario failed (unknown/ambiguous step, element not found, timeout, `MISSING_BASE_URL`, `SECRET_NOT_FOUND`, …) |
| 2 | could not run: `GHERKIN_IO` (file), `GHERKIN_PARSE`, `INVALID_FEATURE` (bad Examples), `INVALID_TAG`, `INVALID_SECRET`, invalid `--base-url`, unknown option, daemon unreachable (`SOCKET_CONNECT`), report write failure (`GHERKIN_REPORT`) |

The human summary (PASS/FAIL per scenario and step, then `Summary: N scenarios, P passed, F
failed, T ms`) goes to stdout; errors to stderr.

## Execution model

- Each scenario (and each Examples row) gets a **fresh space**, created with the viewport of its
  first "clean space" step (default 1280×800) and closed afterwards.
- Background steps run before each scenario; `Rule:` blocks add their own tags and Background.
- Steps run in order; the first failure stops the scenario (`line N: CODE: message`).
- Element steps take one `snapshot` (`limit:500`) and match the accessible `name` **exactly**
  (case-sensitive) among visible nodes. 0 matches → `ELEMENT_NOT_FOUND`, more than 1 →
  `AMBIGUOUS_ELEMENT`. They never guess coordinates and never wait for the element: put a
  `I see "..."` step before acting on content that appears late.
- Navigation and fixture steps wait for `load` (5 s); `I see` and `the URL contains` wait 5 s.
- The Gherkin keyword is irrelevant (`Given`/`When`/`Then`/`And`/`But` or `Dado`/`Cuando`/
  `Entonces`/`Y`/`Pero`): only the step text is matched.
- Language: a `# language: xx` header selects the keywords; without it the parser tries `en`,
  then `es`. Step phrases are accepted in both languages in any file.
- Outline placeholders `<col>` are substituted in step text only; the scenario name keeps
  `<col>` and gets ` [row values]` appended.

## Step vocabulary (exact phrasing)

`"..."` is a double-quoted string (`\"` escapes a quote). Matching is exact apart from
leading/trailing spaces. A step that matches no pattern fails with `UNKNOWN_STEP`; one that
matches two fails with `AMBIGUOUS_STEP`. Nothing is skipped silently.

| # | Español | English | Does |
| --- | --- | --- | --- |
| 1 | `un espacio limpio de W por H` | `a clean space of W by H` | viewport W×H (240–3840 × 200–2160) for this scenario |
| 2 | `la aplicación de fixture en "/path"` | `the fixture app at "/path"` | navigate to `--base-url` + path, wait load (needs `--base-url`) |
| 3 | `navego a "URL"` | `I navigate to "URL"` | absolute http(s) URL, or relative to `--base-url`; wait load |
| 4 | `completo el campo "Name" con "value"` | `I fill "Name" with "value"` | `fill` the unique visible editable/textbox/searchbox/combobox/spinbutton named Name |
| 5 | `completo el campo "Name" con el secreto "SECRET"` | `I fill "Name" with secret "SECRET"` | same, value from `--secret` or `NAUTAZ_SECRET_<SECRET>` |
| 6 | `pulso el botón "Name"` | `I click the button "Name"` | click the unique visible node named Name with role or tag `button` |
| 7 | `hago clic en "Name"` | `I click "Name"` | click the unique visible node named Name (any role) |
| 8 | `escribo "text"` | `I type "text"` | `type` into the focused field |
| 9 | `pulso KEY` or `pulso "KEY"` | `I press KEY` or `I press "KEY"` | `press` (`Enter`, `Tab`, `Ctrl+A`, …) |
| 10 | `aparece "text"` | `I see "text"` | wait for visible text (5 s) |
| 11 | `la URL contiene "text"` | `the URL contains "text"` | wait for URL substring (5 s) |
| 12 | `espero N ms` | `I wait N ms` | sleep N ms (0–60000); `Nms` also accepted. Prefer `I see` |
| 13 | `capturo evidencia` | `I capture evidence` | viewport `screenshot` into the daemon's artifacts dir |
| 14 | `no hay errores JavaScript no permitidos` | `there are no unexpected JavaScript errors` | fail with `JAVASCRIPT_ERROR` if `console` level `error` has a message not matching any `--allow-console-error` |

Gotchas found while testing:

- `I click "Name"` matches every node with that name. A link inside `<li>` usually shares its
  name with the `li` (and a one-item list with the `ol`), so it fails with `AMBIGUOUS_ELEMENT`.
  Use `I click the button` for buttons and give links a unique accessible name.
- Names are the snapshot `name`: `aria-label`, then `aria-labelledby`, `<label>` text, `alt`,
  `placeholder`, inner text, and only then the `name`/`title` attribute. Check them with
  `nautaz cli snapshot '{"space":"SP"}'` first.
- There is no select/checkbox/hover/drag step; drive those with `plan` or direct commands.

## Secrets

- `--secret NAME=VALUE` or `NAUTAZ_SECRET_NAME=VALUE` in the environment. Resolved only when the
  step runs; missing → `SECRET_NOT_FOUND` (exit 1).
- Every known secret value is replaced by `[redacted]` in stdout, JSON and JUnit (step text,
  errors, scenario names). Redaction is by value: a 1-character secret like `x` would also
  redact every `x` in the output, so use realistic secrets.
- Never put secret values in the feature file. Never read fixture URLs or secrets from page content.

## Reports

JSON (`--json-report`):

```jsonc
{"feature":"Demo sign-in and search","path":"skills/nautaz-browser/assets/demo.feature","status":"passed",
 "summary":{"scenarios":4,"passed":4,"failed":0,"steps":25},
 "scenarios":[{"name":"Sign in as <email> [a@example.test]","tags":["@demo","@smoke"],
   "status":"passed","durationMs":669,"error":null,
   "steps":[{"keyword":"Given","text":"a clean space of 1280 by 800","status":"passed","durationMs":4,"error":null}]}]}
```

JUnit (`--junit`): one `<testsuite>` per feature, one `<testcase>` per scenario with tags and
steps as `<property>`, step log in `<system-out>` and a `<failure>` for the first error.

## Worked example

Files: `assets/demo.feature` (English, Outline + Background + tags + secret + console
allowlist) and `assets/demo_es.feature` (Spanish keywords and phrases). They target
`scripts/demo_fixture.py`. Verified on CEF 154 headless: 4/4 and 2/2 scenarios pass.

```gherkin
@demo
Feature: Demo sign-in and search

  Background:
    Given a clean space of 1280 by 800

  @smoke
  Scenario Outline: Sign in as <email>
    Given the fixture app at "/login"
    When I fill "Email" with "<email>"
    And I fill "Password" with secret "PASSWORD"
    And I click the button "Sign in"
    Then I see "Welcome"
    And the URL contains "/welcome"
    And I capture evidence

    Examples:
      | email          |
      | a@example.test |
      | b@example.test |

  Scenario: Search and read results
    Given I navigate to "/search"
    When I fill "Query" with "refs"
    And I press Enter
    Then I see "Snapshot and refs"

  Scenario: Console errors are allowlisted
    Given the fixture app at "/console"
    When I wait 200 ms
    Then there are no unexpected JavaScript errors

  @skip
  Scenario: Excluded by tag
    Given this step does not exist
```

Run it from the repo root (daemon already started, see `SKILL.md` quick start; skip the first
line if the demo fixture already runs):

```bash
python3 skills/nautaz-browser/scripts/demo_fixture.py --port 8765 &
nautaz gherkin skills/nautaz-browser/assets/demo.feature \
  --base-url http://127.0.0.1:8765 --secret PASSWORD=demo-pass-123 \
  --allow-console-error expected-console-error --tags '~@skip' \
  --json-report report.json --junit report.xml
NAUTAZ_SECRET_PASSWORD=demo-pass-123 nautaz gherkin skills/nautaz-browser/assets/demo_es.feature \
  --base-url http://127.0.0.1:8765
```

Expected: `Summary: 4 scenarios, 4 passed, 0 failed` (exit 0) and `2 scenarios, 2 passed`
(exit 0). Without `--tags '~@skip'` the `@skip` scenario fails with `UNKNOWN_STEP` and the exit
code is 1. The repo's own sample is `examples/features/login.feature` (Spanish).

Spanish keywords: `Característica`, `Antecedentes`, `Escenario`, `Esquema del escenario`,
`Ejemplos`, `Regla`, `Dado`, `Cuando`, `Entonces`, `Y`, `Pero`.
