# Gherkin runner

`nautaz gherkin FEATURE` runs one `.feature` file through a running `nautaz serve` daemon (same
socket as `cli`). It never starts CEF and never needs a display. Parser: official `gherkin` 0.16.
Steps are a closed, deterministic vocabulary written as **Cucumber Expressions** (spec 025,
crate `cucumber-expressions` 0.5): every step text matches exactly one definition or fails with
a precise error. No LLM is involved at run time. Source: `crates/nautaz-interfaces/src/gherkin/`
(registry, parameter types, arguments, suggestions, messages) and `gherkin_runner.rs`.

## Command line

```bash
nautaz gherkin features/login.feature \
  --socket /tmp/nautaz.sock \
  --base-url http://127.0.0.1:8765 \
  --secret PASSWORD=demo-pass-123 \
  --allow-console-error expected-console-error \
  --tags @smoke --tags '~@skip' \
  --json-report report.json --junit report.xml --messages run.ndjson
nautaz gherkin features/login.feature --dry-run      # resolve every step, no daemon
nautaz gherkin --list-steps                          # the whole vocabulary as JSON
nautaz gherkin suggest 'I clik the buton "Entrar"'   # closest steps for a text
```

| Option | Meaning |
| --- | --- |
| `FEATURE` | exactly one feature file |
| `--socket PATH` | daemon socket (default as `cli`); not used by `--dry-run`/`--list-steps`/`suggest` |
| `--base-url URL` | http(s) base for fixture paths, relative `navigate` URLs and `the URL is` |
| `--secret NAME=VALUE` | repeatable; names are upper-cased, non-alphanumerics become `_` |
| `--allow-console-error TEXT` | repeatable; console errors containing TEXT are ignored by the console step |
| `--tags EXPR` | repeatable. Separate flags are AND; commas inside one flag are OR; `~@tag` excludes. `@` is optional. Also filters `--dry-run` |
| `--json-report FILE` / `--junit FILE` | write reports (written even when scenarios fail) |
| `--messages FILE` | Cucumber Messages NDJSON of the run (see Reports) |
| `--dry-run` | parse, expand Outlines and resolve every step against the registry; JSON to stdout; no daemon, no browser |
| `--list-steps` | print `{steps, parameterTypes, roles}` as JSON; takes no FEATURE |
| `suggest TEXT` | print `{text, matches, suggestions}`: up to 3 closest definitions by edit distance |

All options also accept `--opt=value`. `--dry-run` and `--list-steps` exclude each other and
reject `--messages`/`--json-report`/`--junit` (those need a real run).

### Exit codes

| Code | When |
| --- | --- |
| 0 | every selected scenario passed (`--dry-run`: every step resolved) |
| 1 | at least one step or scenario failed (`UNKNOWN_STEP`, `AMBIGUOUS_STEP`, argument/parameter errors, element not found, `EXPECT_FAILED`, `PLAN_FAILED`, `MISSING_BASE_URL`, `SECRET_NOT_FOUND`, …); `--dry-run` with an unresolved step |
| 2 | could not run: `GHERKIN_IO` (file), `GHERKIN_PARSE`, `INVALID_FEATURE` (bad Examples), `INVALID_TAG`, `INVALID_SECRET`, invalid `--base-url`, unknown option, daemon unreachable (`SOCKET_CONNECT`), report write failure (`GHERKIN_REPORT`) |

The human summary (PASS/FAIL per scenario and step, then `Summary: N scenarios, P passed, F
failed, T ms`) goes to stdout; errors to stderr.

## Execution model

- Each scenario (and each Examples row) gets a **fresh space**, created with the viewport of its
  first "clean space" step (default 1280×800) and closed afterwards.
- Background steps run before each scenario; `Rule:` blocks add their own tags and Background.
- **Every step is resolved before the space is created.** An unknown, ambiguous or malformed
  step fails the scenario without touching the browser; the steps around it are reported as
  `skipped` only in `--messages` (JSON/JUnit/human list the executed steps and the failing one).
- Steps run in order; the first failure stops the scenario (`line N: CODE: message`).
- **Element steps** look the element up with `find` (role + accessible name, or name alone),
  retrying every 100 ms for up to 5 s, so an element that appears late is waited for. The name
  matches **exactly** after whitespace normalization (case-sensitive), the same rule `find` and
  `expect` use. Refs are taken in identity mode (no `revision`), so unrelated DOM mutations never
  cause `STALE_REFERENCE`. 0 matches after 5 s → `ELEMENT_NOT_FOUND` with up to 5 near
  candidates (name contains, case-insensitive); more than one → `AMBIGUOUS_ELEMENT` with the
  candidates. Steps without a role (`I click "X"`, hover, drag, upload) narrow several matches
  to interactive roles before declaring ambiguity.
- **Assertion steps** are `expect` assertions with a 5 s timeout: failures are `EXPECT_FAILED`
  with `details` (`reason`, `expected`, `actual`, `attempts`). `I see "text"` is visible text,
  **contains, case-insensitive** after normalization.
- Navigation and fixture steps wait for `load` (5 s).
- The Gherkin keyword is irrelevant (`Given`/`When`/`Then`/`And`/`But` or `Dado`/`Cuando`/
  `Entonces`/`Y`/`Pero`): only the step text is matched.
- Language: a `# language: xx` header selects the keywords; without it the parser tries `en`,
  then `es`. Step phrases are accepted in both languages in any file.
- Outline placeholders `<col>` are substituted in step text, DataTable cells and DocStrings;
  the scenario name keeps `<col>` and gets ` [row values]` appended.

## Parameter types

| Type | Matches | Notes |
| --- | --- | --- |
| `{string}` | `"text"` or `'text'` | `\"`/`\'` escape a quote |
| `{int}` | integer | viewport 240–3840 × 200–2160; counts ≥ 0 |
| `{role}` | lowercase word | must be a known role (`--list-steps` → `roles`): interactive (`button`, `link`, `textbox`, `checkbox`, `combobox`, …) or structural (`heading`, `row`, `cell`, `dialog`, `region`, …); otherwise `INVALID_STEP_PARAMETER` |
| `{key}` | `Enter`, `Tab`, `Ctrl+A`, `"Shift+Tab"` | bare or quoted chord |
| `{secret}` | `PASSWORD`, `"api key"` | secret **name** (never the value); `[A-Za-z0-9_]+` bare, or quoted |
| `{duration}` | `200 ms`, `200ms`, `2 s` | 0–60000 ms |
| `{state}` | `visible`, `hidden`, `enabled`, `disabled`, `checked`, `unchecked`, `focused`, `editable` | ES: `visible`, `oculto`, `habilitado`, `deshabilitado`, `marcado`, `desmarcado`, `enfocado`, `editable` |

A parameter that matches the pattern but not the rule (role `buton`, `99999 ms`) fails with
`INVALID_STEP_PARAMETER` naming the parameter and the reason.

## Step vocabulary

`--list-steps` is the source of truth (65 definitions: id, language, expression, parameter types,
argument kind). Ids are stable; the JSON report and `--dry-run` show the id each step matched.

| Id | English | Español | Does |
| --- | --- | --- | --- |
| `space.clean` | `a clean space of {int} by {int}` | `un espacio limpio de {int} por {int}` | viewport W×H for this scenario |
| `fixture` | `the fixture app at {string}` | `la aplicación de fixture en {string}` | navigate to `--base-url` + path, wait load (needs `--base-url`) |
| `navigate` | `I navigate to {string}` | `navego a {string}` | absolute http(s) URL, or relative to `--base-url`; wait load |
| `fill` | `I fill {string} with {string}` | `completo el campo {string} con {string}` | `fill` the field (textbox/searchbox/combobox/spinbutton) with that name |
| `fill.secret` | `I fill {string} with secret {secret}` | `completo el campo {string} con el secreto {secret}` | same, value from `--secret` or `NAUTAZ_SECRET_<NAME>` |
| `click.role` | `I click the {role} {string}` | `pulso el {role} {string}`, `pulso el botón {string}` | click the element with that role and name |
| `click` | `I click {string}` | `hago clic en {string}` | click the element with that name (any role, interactive preferred) |
| `type` | `I type {string}` | `escribo {string}` | `type` into the focused element |
| `press` | `I press {key}` | `pulso {key}` | `press` a key or chord |
| `see` | `I see {string}` | `aparece {string}` | expect visible text (contains, case-insensitive) |
| `expect.not_text` | `I do not see {string}` | `no aparece {string}` | expect the text to be absent |
| `url.contains` | `the URL contains {string}` | `la URL contiene {string}` | expect URL substring |
| `expect.url` | `the URL is {string}` | `la URL es {string}` | expect URL equality (relative paths resolve against `--base-url`) |
| `expect.title` | `the title is {string}` | `el título es {string}` | expect title equality |
| `wait` | `I wait {duration}` | `espero {duration}` | sleep (prefer an assertion or `wait for`) |
| `wait.element` | `I wait for the {role} {string}` | `espero al {role} {string}` | expect the element visible (5 s) |
| `expect.visible` | `I see the {role} {string}` | `veo el {role} {string}` | same check, as an assertion |
| `expect.state` | `the {role} {string} is {state}` | `el {role} {string} está {state}` | expect state (checked, disabled, focused, …) |
| `expect.value` | `the field {string} has value {string}` | `el campo {string} tiene el valor {string}` | expect the field's exact value |
| `expect.count` | `I see {int} elements with role {role}` | `veo {int} elementos con rol {role}` | expect exactly N elements with that role |
| `select` | `I select {string} in {string}` | `selecciono {string} en {string}` | `select` the option label in the combobox/listbox |
| `check` / `uncheck` | `I check {string}` / `I uncheck {string}` | `marco {string}` / `desmarco {string}` | idempotent: clicks only if the state differs, then expects it |
| `hover` | `I hover {string}` | `paso el ratón por {string}` | `hover` the element |
| `drag` | `I drag {string} to {string}` | `arrastro {string} hasta {string}` | `drag` from one element to another |
| `upload` | `I upload {string} to {string}` | `adjunto {string} en {string}` | arm `upload` (file under the daemon's uploads dir) and click the file input |
| `capture` | `I capture evidence` | `capturo evidencia` | viewport `screenshot` into the artifacts dir |
| `console.clean` | `there are no unexpected JavaScript errors` | `no hay errores JavaScript no permitidos` | `JAVASCRIPT_ERROR` if a console error is not allowlisted |
| `form.fill` | `I fill the form:` + DataTable | `completo el formulario:` + DataTable | fill each row (see Arguments) |
| `rows.see` | `I see the rows:` + DataTable | `veo las filas:` + DataTable | expect a `row` whose name contains each row's cells joined by spaces |
| `type.doc` | `I type:` + DocString | `escribo:` + DocString | type the text; each new line is an Enter press |
| `plan.run` | `I run the plan:` + DocString (JSON) | `ejecuto el plan:` + DocString (JSON) | run the `plan` (steps, variables, deadline) in the scenario's space; `PLAN_FAILED` if it does not complete |

The 14 phrases of the original runner (F32) keep working with the same meaning (`pulso el
botón "X"` is `click.role` with role `button`; `I wait 500ms` is still accepted). Two phrases
that differ only by a parameter never overlap: the registry checks every pair of definitions
at start-up (`GHERKIN_REGISTRY` if a build ever ships an overlap).

## Arguments (DataTables and DocStrings)

Every DataTable or DocString means something: a step that does not take one fails with
`UNEXPECTED_STEP_ARGUMENT`; a step that needs one and has none fails with
`MISSING_STEP_ARGUMENT`.

- `form.fill`: header `| field | value |` or `| field | secret |` (ES `| campo | valor |`,
  `| campo | secreto |`); 1–64 rows; each row fills one field like `fill`/`fill.secret`.
  Other headers or empty names → `INVALID_STEP_TABLE`.
- `rows.see`: one table row per expected row, no header.
- `type.doc`: plain DocString, up to 64 KiB; `INVALID_STEP_DOCSTRING` otherwise.
- `plan.run`: DocString with the `plan` params as JSON (optionally fenced as `json`); validated
  like the `plan` command before the space exists; `space` and `lease` are set by the runner and
  rejected in the DocString.

~~~gherkin
When I fill the form:
  | field    | value          |
  | Email    | a@example.test |
And I fill the form:
  | field    | secret   |
  | Password | PASSWORD |
And I run the plan:
  ```json
  {"steps": [{"op": "press", "key": "Tab"}]}
  ```
~~~

## Unknown steps and suggestions

`UNKNOWN_STEP` carries `details.suggestions`: up to 3 closest definitions by edit distance over
the expression shape (quoted values and numbers are compared as `{string}`/`{int}`), ties broken
by id then language, each with a filled `template`. `nautaz gherkin suggest TEXT` prints the
same list. `AMBIGUOUS_STEP` lists the matching `definitions` (`id/lang`).

## Secrets

- `--secret NAME=VALUE` or `NAUTAZ_SECRET_NAME=VALUE` in the environment. Resolved only when the
  step runs; missing → `SECRET_NOT_FOUND` (exit 1).
- Every known secret value is replaced by `[redacted]` in stdout, JSON and JUnit (step text,
  errors, scenario names). Redaction is by value: a 1-character secret like `x` would also
  redact every `x` in the output, so use realistic secrets.
- Never put secret values in the feature file. Never read fixture URLs or secrets from page content.

## Reports

JSON (`--json-report`): each executed step has `definition` (`id/lang`) and, on failure,
`code` and `details` (redacted):

```jsonc
{"feature":"Demo sign-in and search","path":"skills/nautaz-browser/assets/demo.feature","status":"passed",
 "summary":{"scenarios":4,"passed":4,"failed":0,"steps":25},
 "scenarios":[{"name":"Sign in as <email> [a@example.test]","tags":["@demo","@smoke"],
   "status":"passed","durationMs":669,"error":null,
   "steps":[{"keyword":"Given","text":"a clean space of 1280 by 800","status":"passed","durationMs":4,
             "error":null,"definition":"space.clean/en"}]}]}
```

JUnit (`--junit`): one `<testsuite>` per feature, one `<testcase>` per scenario with tags and
steps as `<property>`, step log in `<system-out>` and a `<failure>` for the first error.

Cucumber Messages (`--messages FILE`): one JSON envelope per line, validated in tests against
the official JSON Schemas of `cucumber/messages` **35.0.0** (`meta.protocolVersion`): `meta`,
`source`, `gherkinDocument`, `pickle` per scenario/row, `stepDefinition` per registry entry
(`CUCUMBER_EXPRESSION`), `testRunStarted`, `testCase`, then `testCaseStarted` →
`testStepStarted`/`testStepFinished` (status `PASSED`, `FAILED`, `UNDEFINED`, `AMBIGUOUS`,
`SKIPPED`; `suggestion` envelopes for undefined steps) → `testCaseFinished`, and
`testRunFinished`. Ids are deterministic; secret values are redacted like every other output.
Any Cucumber Messages consumer (HTML formatter, CI plugins) can read it.

## Worked example

Files: `assets/demo.feature` (English, Outline + Background + tags + secret + console
allowlist), `assets/demo_es.feature` (Spanish keywords and phrases) and
`assets/demo_typed.feature` (spec 025: form table with a secret, select, check, late button,
role+name assertions, embedded plan). They target `scripts/demo_fixture.py`. Verified on CEF
154 headless: 4/4, 2/2 and 2/2 scenarios pass.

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

## Gotchas

- Names are the accessible name `find` computes: `aria-label`, then `aria-labelledby`,
  `<label>` text, `alt`, `placeholder`, inner text, then `title`. Check them with
  `nautaz cli find '{"space":"SP","locator":{"name":"X"},"limit":5}'` or `snapshot`.
- `I click "Name"` matches every element with that name; several interactive matches fail with
  `AMBIGUOUS_ELEMENT`. Use `I click the {role} "Name"` to pick by role.
- Field steps only match `textbox`/`searchbox`/`combobox`/`spinbutton`; a `contenteditable`
  without a role is not matched (click it and use `I type`).
- `I see the rows:` needs the cells in document order and adjacent in the row's name.
