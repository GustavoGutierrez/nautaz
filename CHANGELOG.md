# Changelog

All notable changes to Nautaz Browser are documented in this file. The Spanish version is
[CHANGELOG.es.md](CHANGELOG.es.md); both keep the same entries in the same order.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project adheres to
[Semantic Versioning](https://semver.org/spec/v2.0.0.html). While Nautaz is 0.x, new features or
visible changes raise the middle number and fixes raise the last one
(`.agents/skills/nautaz-versioning/SKILL.md`). Each entry is the body of its GitHub release
(`scripts/release_notes.py`).

## [Unreleased]

## [0.12.0] - 2026-12-28

**If you use the `.deb` on Linux, read this before you update.** From this version the `.deb` does
not include a browser. After updating, run this once, without `sudo`, or press "Install Chromium"
in the window:

```bash
nautaz engines install chromium
```

Until then Nautaz starts, but opening a page answers `ENGINE_NOT_INSTALLED` with that command.
Your settings, profiles, evidence and paths (`/usr/bin/nautaz`, `/opt/nautaz`) stay as they were.
On a server, add the command to your setup, once for each user that runs Nautaz. The full
`tar.gz`, the AppImage, Windows and macOS still include Chromium.

### Added

- The Firefox browser as a second engine for tests without a window, on Linux x86_64 with the
  `.deb` or the light `tar.gz` (specs 047 and 056): `nautaz engines install firefox` or "Settings › Web engines".
  It is downloaded from Mozilla, unmodified (93 MB), checked file by file against the signature of
  Nautaz, and tested with a real page before it is used. Ask for it with `--engine firefox`,
  `space.create {engine}`, or make it the default of `serve`. It supports 12 commands (navigate,
  click, type, find, expect, screenshot…), never receives credentials or cookies, and its panel in
  the window shows the last capture, not the live page. Chromium stays the recommended engine.
- `nautaz engines install chromium firefox` installs several engines with one question.

### Changed

- The `.deb` for Linux is now the light Nautaz, without a browser (spec 055): 18.6 MB instead of
  207 MB. Each user installs Chromium, Firefox or both, without root, in their own folder. The
  libraries the browsers need are recommended packages: a normal `apt install` brings them, and with
  `--no-install-recommends` the installation of the engine names the ones that are missing.
- On Ubuntu 24.04 the browsers installed this way keep their full sandbox, thanks to the AppArmor
  profile of the `.deb`. With the light `tar.gz`, which has no profile, Nautaz refuses to install
  Chromium there and says to use the `.deb`; Firefox works with a reduced sandbox and says so.
- With the `.deb`, run `nautaz update install` without `sudo`. It downloads and tests everything,
  engines included, and asks for permission only to replace the package.
- `nautaz engines install` refuses to run as root: engines belong to the user who runs them.
- `nautaz update install` updates every installed engine, and downloads only the parts that change.
- When an engine is missing, the error says how to install that one (`suggestedCommand`), not
  always Chromium.

### Fixed

- `nautaz engines install <engine>` downloads a damaged part again; before, it asked for the file by
  hand.
- On a system without graphics drivers the window ends with a clear message and the packages to
  install, not with an internal error.
- With a very busy disk, `nautaz serve` could end without removing its socket, and the next start
  failed with `SOCKET_STALE` (since 0.11.0).

Firefox is a trademark of the Mozilla Foundation in the U.S. and other countries; Nautaz is not
affiliated with Mozilla.

## [0.11.0] - 2026-12-27

Nautaz no longer needs a browser engine to start: Chromium becomes a separate, optional and recommended package (specs 055, 056 and 057), and Nautaz tells you when there is a new version and installs it once you approve (spec 059).

### Added

- Light package for Linux x86_64 (specs 055 and 057): an 18.6 MB download with the window, the
  service, the CLI and MCP, and no browser engine. Without one you can still configure agents,
  manage projects, read earlier reports and manage engines; whatever needs a page answers
  `ENGINE_NOT_INSTALLED`. The full packages stay as they were.
- Chromium as its own signed package (specs 055 and 056): `nautaz engines
  list|install|verify|rollback|remove|default` and "Settings › Web engines". Every file is checked
  and a real page is opened before the engine is used. Updating Nautaz downloads about 43 MB, not
  the whole of Chromium again.
- Updates with your approval (spec 059): a card in the window, and `nautaz update
  check|install|rollback` on a server without a screen. Works for the `.deb`, the AppImage and the
  installations made with `nautaz update setup`. Agents can see that there is a new version, but
  neither MCP nor the socket can approve it. Turn the daily check off in "Settings › Updates" or
  with `nautaz update auto-check off`.
- "Home", "Projects" and "Reports" in the window (spec 057), with `nautaz projects` and `nautaz
  reports` in the CLI: register projects, run them, cancel a run and read earlier results, also
  without an engine installed.
- One engine per space (specs 047 and 056): `serve --engine`, `NAUTAZ_ENGINE`, `gherkin --engine`
  and `engine` in MCP `workspace create`. A missing engine is an error, never replaced by another.
  Chromium is the only engine available in this version.
- `capabilities`, reports and visual baselines say which engine and version they were made with.

### Changed

- Nautaz contacts nautaz.dev when it starts and once a day to look for a new version. The request
  carries no identifier and no version number (privacy policy, section 8).
- `gherkin` checks that the engine is there before it starts and ends with exit code 3 if not.
- `click` answers once the page has confirmed that it got the click (`received`), and with
  `INPUT_NOT_RECEIVED` if it does not in 2 s. It is never sent twice (spec 058).
- Paused and revoked agents stay so after Nautaz restarts, until you resume them (spec 058).

### Fixed

- The first click after a page loads could be lost, above all on a busy computer, and
  `focus.after` could come back empty (spec 058).
- The window could close by itself when Chromium sampled the stack of a running command.
- `PROFILE_BUSY` and `SOCKET_BUSY` could appear for a moment after closing Nautaz
  (`SOCKET_BUSY` still can on macOS).
- The service could take long to exit with a busy disk, and the window answers `capabilities` at
  once while another command is waiting.

### Notes

- 0.10.0 and earlier cannot update themselves: install 0.11.0 by hand once.
- On Windows and macOS, Nautaz tells you about a new version and opens the download page.

## [0.10.0] - 2026-12-11

Performance insights, source-mapped errors and heap snapshots (spec 051), a credential vault with sign-in by name (spec 052), handing control to a person with named spaces (spec 053), and an agent activity glow over each controlled space in the window (spec 054).

### Added

- `metrics` attribution (spec 051): the LCP element and its phases (TTFB, load delay, load time,
  render delay), the elements behind the CLS with their score, and INP with its target and phases
  once there has been an interaction.
- `insights` command (spec 051): eight measured findings (`lcpBreakdown`, `renderBlocking`,
  `documentLatency`, `imageDelivery`, `clsCulprits`, `longTaskAttribution`, `thirdParties`,
  `cacheHeaders`) with a hint and an estimated saving only when the data give one; `crux:true`
  adds field data, and `save`/`against` give `fixed`/`improved`/`regressed`/`unchanged`. Not a
  Lighthouse score. Also over MCP `inspect`, as a plan step, in the evidence, in the report's
  "Diagnostics" section and in the window's "Performance" tab.
- JavaScript errors with stack traces (spec 051): uncaught exceptions and unhandled rejections in
  `console` and the evidence, resolved through source maps (same origin or a local folder with
  `console {sourceMaps:{dir}}`) to the original file, line and a ±3-line snippet; unresolved
  frames say why (`notFound`, `crossOrigin`, `tooLarge`, `invalid`).
- `heap` command (spec 051): `snapshot`, `list` and `compare` of JavaScript heap snapshots with a
  summary (top constructors, detached DOM nodes) and growth between two snapshots. Off by default:
  needs `policy heap:"allow"` (never settable over MCP) and a lease; new `heap` artifact folder
  with its own quota.
- Credential vault (spec 052): `nautaz credentials add|edit|remove|list` and the "Credentials"
  section of Settings, for test and staging accounts only, encrypted with AES-256-GCM and a key
  derived from the Secret Service state key. `login {credential}` and `fill {credential, field}`
  type the value inside the engine, only on the credential's origins
  (`CREDENTIAL_ORIGIN_MISMATCH`), with optional TOTP (RFC 6238) and verification
  (`LOGIN_NOT_VERIFIED`). Needs `policy credentials:"allow"`, set only by the user. Also as plan
  and Gherkin steps and over MCP; the window shows a "Session: <name>" chip.
- Hand control to a person (spec 053): `handoff` request/take/return/cancel and
  `wait {kind:"handoff"}`. While a person is asked, acting commands answer `HANDOFF_PENDING`; only
  the window or the local CLI give control back, never MCP. The window shows a strip with the
  reason and "Take control" / "Give back to the agent", and an optional system notification.
  Plan step (`PLAN_HANDOFF`) and Gherkin step "a person {string}".
- Named spaces (spec 053): `space.create {name, reuse}` and `spaceName` on every command.
- Agent activity glow (spec 054): an animated perimeter halo and dot matrix over each space an
  agent is changing, drawn by the window's GPU only (screenshots and recordings stay identical),
  with contrast that adapts to light pages. Configurable at runtime in "Settings › Agent activity"
  or `desktop.json` (`agent_activity_glow`), respects reduced motion.

### Changed

- The MCP catalog grows to 15 351 bytes (cap 15 360) for `insights`, `heap`, `login`,
  `credentials` and `handoff`.
- Report `share` profile also removes source snippets and heap snapshot file names.
- Agent activity glow (spec 054): more visible defaults (halo `intensity` 1, `blur_radius` 48,
  `spread` 160; dots `size` 1.4, `opacity` 0.4) and, on light pages, dots at their own
  `dot_matrix.opacity_on_light` (0.4 by default, also in Settings) that no longer fade toward the
  highlight under the halo, so the grid shows quietly on white pages too.

## [0.9.0] - 2026-12-09

Playwright export and step viewer (spec 050): a promoted case becomes a `@playwright/test` file that runs with `npx playwright test` without edits, and the portable report walks a run step by step with the page before and after, its content, and the network and console of each step.

### Added

- `nautaz gherkin promote --format gherkin|playwright|all` (spec 050): writes `<name>.spec.ts`
  with one `test()` that imports only `@playwright/test`. Locators map to `getByRole` (with the
  same exact-name rule as Nautaz), `getByText` and `locator`; actions, `expect` assertions, waits,
  `route` and emulation map to their Playwright calls. Secrets become
  `process.env.NAUTAZ_SECRET_<NAME>` (listed in the file header, never a literal value), and the
  files of `upload` and `fulfill.bodyFile` are joined to `NAUTAZ_UPLOADS`. Steps with no
  equivalent are written as `// nautaz:` comments with the reason, plus `test.fixme` when they
  break the flow, and are listed in the `promote` summary. The output is deterministic. Tested
  with `@playwright/test` 1.65.2.
- `evidence start {captureSnapshots:true}` (spec 050): after each mutating step the evidence keeps
  the visible text and the accessibility rows of the page (role, name, states, never form
  values), redacted like the rest of the evidence. Limits `maxSnapshots` (≤ 200) and
  `maxSnapshotBytes`, with counted drops.
- Report step viewer (spec 050): the "Replay" section shows the frame before and after the
  selected step, and "Page", "Network" and "Console" tabs for that step; each tab says why it is
  empty. ←/→ move between steps and every step has a `#paso-N` link. The report keeps a single
  hashed script and opens from `file://`.
- The "Repeatable case" section of the report shows the generated `.spec.ts` with a Copy button
  when it fits under `maxHtmlBytes`.

### Changed

- The `share` profile of the report also removes uploaded file names everywhere in the report
  (steps, events, assertions and the case), not only in the file fields.

### Fixed

- Desktop window: with a responsive group in sync, `scrollBy`, `touch` and `click` on a member
  could fail with `PROBE_FAILED: probe channel closed without payload`, because the group sync
  probe took the reply meant for the command. Every probe now has its own reply slot (8 of 60
  commands failed before, 0 after).

## [0.8.0] - 2026-12-09

Canopy for agents (spec 049): `diagnose`, `spacing`, `cascade`, `annotate` and `reference` to implement UI and fix UI bugs, before/after verdicts, a screenshot in the same answer, locators by role or text, clearer overlays with one format for the drawn distances, and the same actions over MCP and in the window.

### Added

- Canopy for agents (spec 049): five `canopy` actions for implementing UI and fixing UI bugs.
  `diagnose` explains why an element looks wrong (`clipped` by which ancestor and how many px,
  `overlapped` by which element and why, `truncated`, `overflowsParent`, `smallTarget`, `hidden`…)
  with a hint per issue; `spacing` measures the gaps and alignment of siblings and flags the odd
  ones; `cascade` reports the winning declaration of a property with its selector, stylesheet and
  line, the declarations it beat and the `var()` chain; `annotate` draws numbered callouts and
  returns their legend; `reference` compares the viewport with a mockup PNG from the uploads
  folder (1×/2×/3×), returns the differing regions with their elements and can lay the mockup or
  the differences over the page.
- `save`/`against` on `diagnose` and `spacing`: a before/after verdict (`fixed`, `improved`,
  `unchanged`, `regressed`) for the same read after a fix.
- `screenshot` (`true`, `"viewport"`, `"fullPage"`) on `inspect`, `measure`, `find`, `highlight`,
  `draw`, `diagnose`, `spacing`, `annotate` and `reference`: the capture is taken after the
  overlay is painted and returned in the same answer.
- Locators by `role` (+`name`) or `text` on `inspect`, `color`, `font`, `cssGrid`, `highlight`,
  `draw` and `measure` `from`/`to`; `measure` `to:{"box":"parent"|"viewport"}`.
- Window: the Canopy chip and menu show the reference layer and the annotations.
- MCP: the five actions through `inspect` (reads) and `act` (overlay changes).

### Changed

- Canopy overlays: pixel-snapped strokes with a contrast halo, labels kept inside the page and
  clear of each other and of the annotated elements.
- Canopy: every drawn distance (`measure`, `spacing`, rulers) uses one format, CSS px with at
  most one decimal and the unit (`24px`, `4.5px`, `+6px`); `segments[].label` of `spacing` now
  carries `px`. The numbers of the responses do not change.
- Canopy errors an agent can act on (`NO_MATCH`, `ELEMENT_NOT_FOUND`, `AMBIGUOUS_ELEMENT`,
  `STALE_REFERENCE`, `INVALID_SELECTOR`, `OUT_OF_VIEWPORT`) carry a `hint`.
- `canopy measure` accepts `role`/`name`/`text` in `from`/`to` (it used to reject them).
- The MCP `tools/list` cap rises from 14 750 to 14 850 bytes (14 803 measured).

## [0.7.0] - 2026-12-08

Guided agent connection from the command line and the window (spec 042, slice A), supervision of who acts and named QA profiles (spec 042, slice B), browser profiles on Windows and macOS behind a verified-only gate (spec 042, slice C), responsive review groups, accessibility and layout audits per viewport with their inspector tabs, review simulations and findings turned into checks (spec 043), a portable QA report to share with a replay, sessions promoted to repeatable tests a CI example, QA project profiles run as parallel viewport matrices and diagnostics with a network waterfall and run comparison (spec 044) and a new Settings window.

### Added

- `nautaz connect` configures an MCP client to launch `nautaz mcp`: `list`, preview (plan and
  fingerprint, writes nothing), `--apply [--expect FINGERPRINT]`, `--revert`, `--manual` and
  `--json`. Clients: Claude Code (project `.mcp.json`, or user scope through `claude mcp
  add-json`), Codex (user scope through `codex mcp add`), Cursor (`~/.cursor/mcp.json` or the
  project's `.cursor/mcp.json`) and a generic manual option. Only the `nautaz` entry is
  touched: the rest of the file stays byte for byte, a second apply is `unchanged`, an entry
  Nautaz did not write is a `CONFLICT` left untouched, invalid JSON and a file changed since
  the preview are refused, and `--revert` removes only the entry Nautaz wrote. Writes are
  atomic. Checked with Claude Code 2.1.339 and Codex 0.174.0.
- `nautaz doctor [--json]` checks the executable, the endpoint (window or `serve`), the MCP
  handshake and, in an isolated temporary space, a local fixture with a marker (the space is
  always closed). Per client it reports `configured`, `serverVerified` and `agentConnected`;
  the last one needs a real call from the host. Each failed stage says what to do.
- `nautaz mcp` records the host's `clientInfo` (name and version only) so `doctor` can tell
  that the agent really connected.
- «Connect my agent» in the window: a three-step assistant (choose agent, configure, verify)
  from the empty workspace and Settings › Agents, which also summarises each client. It runs
  the same `nautaz connect`/`nautaz doctor` code off the UI thread, shows the exact change as
  a diff of the `nautaz` entry only (other servers are just counted, never shown), applies
  with the preview's fingerprint, offers the manual alternative to copy and a revert of its
  own change, picks the project folder with the system chooser, runs the doctor stages with
  progress and marks «agent connected» only after the host's first call. Closing writes
  nothing.
- `audit` (spec 043, slice B): per-viewport accessibility and layout findings for
  missing accessible names, image `alt`, form labels, horizontal overflow and computable text
  contrast, each `pass`/`fail`/`review`/`unsupported` with rule, stable locator, reason,
  coverage and a fingerprint that is the same across runs. `canopy compare` reads one component
  in two to four spaces side by side, and `canopy align` with a tolerance turns a misalignment
  into a finding and a repeatable `assert` check. Also in MCP (`observe audit`, `canopy
  compare`). Partial automated checks, not WCAG conformance.
- Inspector tabs «Accessibility» and «Compare» (spec 043): run the audit of the selected space,
  filter by status, rule and text, see the coverage and the WCAG-EM notice, highlight a row's
  element with Canopy, «Propose a check» (copy or run it) and «Open evidence»; compare one
  component across the review group with each space's value and the not-found/ambiguous
  states. Settings › «Viewports» shows a proportional preview of each preset.
- Review simulations (spec 043): `emulation` `forcedColors`, `contrast`, `reducedTransparency`
  and `visionDeficiency`, `clear` to remove one and keep the rest, and
  `capabilities.emulation.simulations` saying whether each one only changes a site preference
  or also how Chromium paints; the Accessibility tab lists them with «Remove».
- Findings as checks (spec 043): every finding with a persistent location carries `check`, a
  typed `audit` plan step with `assert:true` that fails with `EXPECT_FAILED` while the defect
  is there; `canopy style` proposes a check and accepts `expect`. Group scroll sync also follows
  the main scroll container of SPA shells.
- Portable QA report (spec 044, slice A): `evidence export` also writes `report.html`, one
  self-contained page that opens offline (summary, conditions, steps, assertions with their
  visual diffs, findings, console, network, frames, charts with a table view, filters by space,
  severity and type), plus `ctrf-report.json` (CTRF 0.3.0). Above `maxHtmlBytes` (20 MiB by
  default) it becomes `report.zip`. `exportPreview` lists what will be exported without writing
  anything, and `export` with `expect` refuses with `EXPORT_CHANGED` when the result would
  differ from the preview. The `share` profile (default) redacts known secrets (typed values,
  sensitive plan variables, URL tokens, route headers, raw, URL-encoded and base64), file
  names and local paths; frames can be left out with `exclude`, because pixels are never
  redacted. English or Spanish (`locale`), Nautaz brand in light and dark, strict CSP, no
  network.
- Report brands: saved named brands with issuer and recipient logos, colors, footer and
  language (`artifacts` `reportBrands`, `setReportBrand`, `setDefaultReportBrand`,
  `deleteReportBrand`, `resetReportBrand`, `previewReportBrand`). Export with `brand` (an id or
  an inline brand), else the saved default, else the built-in Nautaz brand. Colors without
  enough contrast are adjusted and reported. MCP reads brands and exports by brand id. In the
  window, Settings has a new «Reports» section: the brand list (add, duplicate, delete with a
  confirmation, use as default, back to Nautaz), an editor with logos by path and a thumbnail
  («Browse…» opens the system file chooser filtered to images: the desktop portal, else zenity
  or kdialog), an opaque color picker with an eyedropper that takes a color from a page in the mosaic, the
  live contrast check («Will look like #…» for adjusted colors) and a preview card.
- Review groups (spec 043, slice A): `group` opens 2–4 spaces at once with saved viewport
  presets (mobile 390×844 DPR 3 touch, tablet 820×1180 DPR 2 touch, desktop 1440×900 DPR 1;
  editable, kept in `viewports.json`), with a leader and opt-in scroll sync (same section and
  offset by element `id`, else the same fraction) and URL sync, without bounces. Over the
  space limit the error says how many fit and nothing is created; leases are respected per
  member and results are per member. In the window: «Responsive group» opens the three
  presets in one click, the members sit together in the mosaic with a badge and a leader
  marker, a bar toggles scroll, URL and independent/synced mode, and Settings has a new
  «Viewports» section. Over MCP: `workspace` `group` (create, list, status, dissolve,
  presets) and `act` `group` (navigate with one lease per member, sync, update); the saved
  presets stay with the user.
- Supervision (spec 042, slice B): `nautaz mcp`, `nautaz cli` and `nautaz gherkin` tag each
  request with their client (the MCP host's `clientInfo` name, one session per `nautaz mcp`
  process; the CLI can name itself with `NAUTAZ_CLIENT_NAME`). `activity` entries say who
  (`client`, `via`, `connection`) and filter by it (`from`); the window shows a chip naming the
  last client that changed each space («Cliente local» without identity, «Tú (ventana)» for
  you) and the inspector's Activity tab filters by it. `connections` lists the clients and
  pauses (`CONNECTION_PAUSED`, nothing applied; reads still work), resumes or revokes
  (`CONNECTION_REVOKED` until it reconnects) one, also from the new Settings section
  «Agents». The name is self-reported and spoofable: it grants nothing, leases stay the only
  authority. Over MCP, `inspect connections` only lists: an agent never pauses or revokes
  another agent.
- The window shows each agent by its mark and product name instead of the raw `clientInfo`
  id: «Claude Code» with the Claude mark, «Codex» with the OpenAI mark, «Cursor», the MCP mark
  for other hosts, a terminal for the CLI and Gherkin and the Nautaz mark for you and group
  sync. It is used in the «who acts» chip, Settings › Agents, the Activity filter and the
  «Connect my agent» cards and summary; the name always goes with the mark and the tooltip
  keeps the raw `clientInfo` and version. Marks are the vendors' official files, used only to
  identify the client (sources in `crates/nautaz-desktop/assets/agents/NOTICE.md`).
- Named QA profiles (spec 042, slice B): `profiles` creates, lists and deletes (with
  `confirm`) profiles with their own cookies and storage that survive restarts, and
  `space.create {profile}` opens a space on one. Sign in once from the window (Settings «QA
  profiles» → Open space, then «Manual control» in the space menu to click and type in the
  page), close the space and the session is saved. One profile is open in one space at a time,
  also across Nautaz processes (`PROFILE_BUSY`); spaces without a profile never see its data.
  Session cookies are kept for 30 days after the space closes. Over MCP, `workspace profiles`
  lists them and `workspace create {profile}` opens a space on one; creating and deleting
  stay with the user.
- Popups opened by a space on a QA profile share its profile (cookies and storage, no second
  claim) and close with it; a space whose renderer crashed keeps its profile and recovers with
  the sign-in on the next `navigate` (spec 042, slice B).
- When a client is paused or revoked while one of its commands runs, the command still finishes
  and `connections list` reports what it applied (`afterPause`: `full`/`partial`/`none`, and the
  steps done for a plan); Settings › Agents says, for example, «plan running at pause time ·
  partly applied · steps: 3 of 5».
- Browser profiles on Windows and macOS (spec 042, slice C): the importer knows their folders
  (`%LOCALAPPDATA%`, `~/Library/Application Support`) and keys (DPAPI over `Local State` with
  AES-256-GCM; the Keychain «Safe Storage» item). Windows app-bound cookies (`v20`) are never
  opened and are counted as `skipped.appBound`. Until a manual test on real systems passes,
  `cookies import` there answers `COOKIE_UNSUPPORTED_PLATFORM` with the reason and the
  alternative (a QA profile); `NAUTAZ_COOKIE_IMPORT_PREVIEW=1` enables it as a preview.
  `capabilities.cookies` says whether import runs and whether it is verified. The window's
  session section explains it and offers «Open QA profiles», and «Disconnect» says it never
  touches the source browser or profile. QA profiles live in `%LOCALAPPDATA%\nautaz\qa-profiles`
  on Windows.
- Replay and repeatable case in the portable report (spec 044, slice B): the report steps
  through the recorded steps, page events and console errors at their recorded times with the
  frame of each moment (previous/next, play at 1–8×, a time scrubber); it only shows the
  evidence, never touches the tested site and never runs anything. A «Repeatable case» section
  turns the session into Gherkin (in the report's language) and a typed plan up to the first
  failure, with what needs a review, what has no step and what was left out; typed text is
  always a `${secret_…}` placeholder. `nautaz gherkin promote <timeline|evidence folder>`
  writes `case.feature` and `case.plan.json` (`--until`, `--finding`, `--locale`,
  `--base-url`) and validates both, offline; it never runs them.
- Review tools over MCP (specs 043 and 044, slice B), no new tool: the simulations and
  `clear` through `act` `emulation` and as `run` steps, `observe` `audit` with `assert:true`,
  `audit` steps in `run` (a finding's `check` runs as returned), `canopy style` with `expect`
  through `inspect` and as a `run` step, and the report `sections` `replay` and `case`, now
  checked before the daemon. `nautaz gherkin promote` stays in the CLI: it is not a daemon
  command, it reads and writes files by path, and the case already reaches the agent inside
  the exported report.
- Gherkin runner for CI (spec 044, slice B): every failed scenario is classified as an
  assertion, a timeout, a cancellation or an infrastructure failure, in the exit code (1, 4, 5,
  3), in JUnit (`<failure type>`, `<error type>`, `<skipped>`) and in the new CTRF output
  (`--ctrf FILE`). `--retries N` (up to 3) re-runs a scenario that failed an assertion or timed
  out and marks a later pass as flaky with Maven Surefire `flakyFailure`/`rerunFailure`;
  `--evidence [--report-locale]` exports a portable report per scenario. SIGINT/SIGTERM cancels
  the running space and still writes every report. `examples/ci/` has a fixture app, a green
  and a deliberately red suite, `run-qa.sh` (staging URL, readiness wait, headless daemon,
  reports always kept) and a manual GitHub Actions workflow (`qa-example.yml`).
- QA project profile (spec 044, slice C): a `nautaz.project/v1` file versioned with the
  features (base URL, suites with tags, viewports, artifact folder, step timeout, concurrency,
  bounded retries, evidence policy `always`/`onFailure`/`never`, report language).
  `nautaz gherkin --project FILE` checks it before touching the daemon (exit 2,
  `PROJECT_INVALID` naming the field; `--dry-run` resolves every suite), runs suites ×
  viewports in up to four parallel cells, each feature in its own clean spaces, and gives
  every run its own folder with `summary.json`, one CTRF file and a suite `report.html` that
  links each scenario's evidence report. A retried scenario keeps its failed attempt's report
  in JSON, CTRF and the report. `--artifacts-dir` points the output at a CI folder;
  `run-qa.sh --project FILE` and `qa-example.yml` have a project job.
- «Diagnostics» in the portable report (spec 044, slice C): a network waterfall on one time
  axis with connection, waiting and download phases from Resource Timing (a start→end bar and
  the reason when the browser hides them, e.g. cross-origin without `Timing-Allow-Origin`),
  each request and console error linked to the step that was running, a steps ↔ requests ↔
  console table, the run's lab metrics (median, range and samples of every `metrics` and
  `trace` call) and, with `evidence export {compare}`, the difference against an earlier run
  with partial metrics marked and their reason. A free-text filter joins the space, severity
  and type filters. `metrics` now returns the Resource Timing phases and `timeOrigin`.
- SARIF 2.1.0 (spec 044, slice C): an export with `audit` findings also writes `report.sarif`
  (rules with their WCAG references, `kind`/`level`, logical location and the stable
  fingerprint), also inside the ZIP.

### Changed

- `nautaz gherkin` exit codes (spec 044, slice B): a daemon that cannot be reached is now 3
  (infrastructure) instead of 2, a timeout is 4 instead of 1 and a cancellation 5 instead of
  1. 0, 1 (assertion) and 2 (usage, files, parse) keep their meaning; the summary line adds
  `skipped`.
- MCP tool catalog compacted from 14 739 to 13 750 bytes before adding the review groups, QA
  profiles, connections and the review tools (14 705 bytes now, same 14 750 cap): tighter descriptions, the
  Canopy action list split between `inspect` (reads) and `act` (overlay changes), and default
  hints left out. `workspace` is marked open world (`group create` loads pages). Same tools,
  same arguments; the old `inspect` `profile` alias still works but is no longer listed.
- Preferences is now the **Settings** modal: a searchable navigation on the left with grouped
  sections (Appearance, Window, Viewports, Sessions, Recordings and screenshots, Data and files, Keyboard
  shortcuts, About Nautaz) and the settings on the right. Esc or a click outside closes it.
- Skill `nautaz-browser` (security review findings W007, W011, W013): the examples no longer
  carry literal passwords or PINs; a hard rule says agents never write credentials into a tool
  call themselves and prefer the user's session or Gherkin secrets set by the user; the
  untrusted-page-content rule is stronger; `state keyDelete` is described but has no runnable
  example, and agents never run or suggest it.

### Fixed

- `nautaz mcp` found no Nautaz when an agent host started it with a scrubbed environment:
  Codex launches MCP servers without `XDG_RUNTIME_DIR` or `USER`, so the default socket became
  `/tmp/nautaz-user/nautaz.sock` instead of the window's `/run/user/<uid>/nautaz/nautaz.sock`.
  On Linux the default endpoint now falls back to `/run/user/<uid>` (owned by you, mode 0700)
  and names the `/tmp` fallback after your account instead of `$USER`. `nautaz doctor` and the
  assistant's Verify step report the endpoint such a host would use and warn when it differs,
  and `nautaz connect` pins `--socket` in that case.
- The portable report's network section and the new waterfall are filled again: since 044-A the
  export filtered resource records by the session's wall-clock start while the records use the
  process's monotonic clock, so most requests were left out.

## [0.6.1] - 2026-12-07

Two fixes to the design QA tools of 0.6.0, found in a real QA of an Angular Material app
(spec 041).

### Fixed

- `canopy style` with `state` read the first frame of a CSS transition (the normal color, or
  an intermediate one) instead of the forced state's value. The transitions the forced state
  starts are now finished before the read, and the ones back after it is cleared, so nothing is
  left fading (`state.transitions:"finished"`).
- `canopy font` `matching` could select an unloaded face of a family split by `unicode-range`
  (Google Fonts declares one face per subset per weight). The face is now the one that covers
  the element's text, as Chromium resolves it; each face reports `unicodeRange` and
  `selectedFaces` lists every face the text uses.

## [0.6.0] - 2026-12-07

Reuse a single-page app's browser session: `cookies import` also brings `localStorage` and
`sessionStorage` (spec 040, Linux). Design QA without JavaScript: computed styles with forced
states, font face matching, alignment checks and pointer commands by locator (spec 041).

### Added

- `cookies import` takes `include` (`cookies`, `localStorage`, `sessionStorage`; default
  `["cookies"]`). Many single-page apps keep the login in `localStorage`, so with cookies alone
  they land on the login page. The stores are read from a private copy of the profile's
  LevelDB (the source browser may stay open and is never modified) and written into a new space
  before any page of the origin runs.
- `origins` narrows web storage to exact origins (`http://localhost:4200`), always under the
  mandatory `domains`. `maxStorageBytes` caps one import (default 50 MiB). An origin over
  Chromium's 10 MiB per area, or past the cap, is skipped whole, never truncated.
- Results carry counts only (`localStorage:{origins, items, bytes, skipped}`). Values never
  appear in results, `status`, errors, activity, evidence, HAR or logs, and `storage get` keeps
  redacting sensitive keys. Sensitive sites follow the cookie rules (`SENSITIVE_SKIPPED`,
  `allowSensitive`).
- sessionStorage merges the keys of every tab of an origin in the source. A key whose tabs
  disagree is skipped as `conflicting`.
- `cookies clear` `session:ID` also removes the storage keys that import wrote
  (`storageRemoved`), and `status.cookieSessions` shows the storage counts.
- New errors: `STORAGE_SPACE_NOT_FRESH`, `STORAGE_SOURCE_UNREADABLE` (a corrupt store; nothing
  is imported, cookies included) and `STORAGE_IMPORT_FAILED`.
- `capabilities.cookies` advertises `include` and the web storage rules. MCP `act` cookies
  accepts `include` and `origins`. The skill has a recipe for single-page app sessions.
- `canopy style` (spec 041): read-only computed CSS of every element a `ref`, `selector`, `text`
  or `role`+`name` matches, from an allowlist of layout and visual properties (default set when
  omitted; shorthands with equal sides folded, e.g. `"border-radius":"4px"`), with `pseudo`
  (`::before`, `::placeholder`…) and `state` (`hover`, `focus`, `active`, `focus-visible`,
  `focus-within`, `visited`). The state is forced with DevTools only for the read and always
  cleared; the mouse and focus do not move. No lease; `content` and URL-bearing properties are
  never read.
- `canopy font` reports `matching`: the `@font-face` faces of the family (`src` redacted), the
  face CSS font matching selects, `variable`, `synthesized:{bold,italic}` (Chromium's rules) and
  a `mismatch`/`note` such as "declared weight 600 has no face; the nearest available face is
  700". It also returns the declared stretch, `variationSettings` and `font-synthesis`;
  `rendered` is documented as the platform font name (a variable font reports its default
  instance).
- `canopy align`: compares one coordinate (`x`/`y`, `start`/`center`/`end`) of two element
  sets, one against many or pairwise, with `delta` per pair and a summary (`tolerance`).
- `click`, `hover`, `scrollTo`, `drag` endpoints, `act` click and the plan steps accept a
  `locator` (`role`+`name`, `name`, `text`, `selector`), resolved to the single visible match
  (`ELEMENT_NOT_FOUND`/`AMBIGUOUS_ELEMENT` otherwise). MCP `act` too.
- `find` with an exact name that matches nothing returns `near` candidates (names that contain
  it), e.g. a button named `add Create new universe` because of an icon ligature. Exact
  matching stays the default.
- The skill has a design QA decision gate and recipes for design QA and SPA deep links.

### Changed

- `expect` `url` with an unknown field (`"contains":"/x"`) lists the fields of that assertion
  and the `match` modes.

### Fixed

- The «Copy» buttons of the inspector's Details panel no longer overlap.

## [0.5.0] - 2026-12-07

The browser engine runs on Windows, and on macOS as a service (spec 034).

### Added

- Windows x86_64: the browser engine (Chromium) is enabled: the desktop window, `serve` and
  `--service` (spec 034, in validation). Packages are still unsigned.
- macOS Apple Silicon: the browser engine runs as a service (`serve`, `--service`); the helper
  apps start the macOS sandbox. The desktop window is not enabled on macOS yet.
- The Windows and macOS release jobs smoke-test the packaged engine with real Chromium.
- Manual pre-releases (`v<version>-rc.<n>`) from `develop` for testers, without `latest.json`.
- Manual test guide for Windows and macOS (`docs/probar-windows-macos.md`).

### Changed

- Windows: settings in `%APPDATA%\nautaz` and artifacts in `%LOCALAPPDATA%\nautaz\artifacts`.
- `latest.json`: Windows is `stable` (`engine:"supported"`); macOS stays `preview` with
  `engine:"service"`. The website and the release notes say the same.

### Fixed

- Windows: typed text (`type`, `fill`, printable keys) reaches the page; CEF builds `WM_CHAR` from
  the key code there.

## [0.4.1] - 2026-12-07

A fix for viewport changes under DPR emulation, found while testing nautaz.dev with Nautaz.

### Fixed

- `viewport` (and `layout maximize fitViewport`) on a space with an emulated `dpr` now resizes the
  page: the DPR override used to pin the old width and height, so the page kept its previous layout.
- Release builds no longer warn about an unused import in the state-key code.

### Added

- nautaz.dev: navigation menu on phones and a "Back to top" button.

## [0.4.0] - 2026-12-07

Nautaz goes public: a new license, a website with documentation, an agent skill on skills.sh and a
download index published with every release. The browser itself is unchanged since 0.3.0.

### Changed

- **License:** Nautaz Browser is now licensed under the PolyForm Strict License 1.0.0: free to
  download and use for noncommercial purposes, no redistribution or derivative works; commercial use
  needs a separate license from the author. The agent skill in `skills/nautaz-browser/` is licensed
  under Apache-2.0 so it can be installed and shared.

### Added

- **Agent skill on skills.sh:** `npx skills add GustavoGutierrez/nautaz --skill nautaz-browser`
  installs the `nautaz-browser` skill into Claude Code, Codex, Cursor, Gemini CLI and other agents.
  Project-internal skills are hidden from the installer, and `skills/nautaz-browser.zip` is provided
  for clients that upload skills as a file.
- Early documentation at nautaz.dev/docs (English and Spanish): introduction, installation, quick
  start, MCP and the skill, Gherkin, and safety and limits.
- `latest.json` on every release: a public, unsigned index of the packages of the version (system,
  architecture, format, URL, size, SHA-256, recommended package and preview status), at
  `releases/latest/download/latest.json`. Updates of an installed copy still go through the
  signed `nautaz.update/v1` manifest.
- Release notes in English and Spanish for every version (this file and `CHANGELOG.es.md`), used as
  the body of the GitHub release.
- nautaz.dev landing page (English and Spanish) with a download section that suggests the package
  for the visitor's system, light and dark modes and the demo video.

## [0.3.0] - 2026-12-06

Follow-ups to the agent testing tools of 0.2.0: assertions and accessibility snapshots reach
cross-origin iframes, Gherkin gets project aliases and shared spaces, network rules work in plans,
MCP and service workers, and state files can be encrypted, named and managed from the window.

### Added

- **`expect`** (spec 029): `crossOriginFrames:true` resolves locators and page text inside
  cross-origin iframes, with actionable `f<n>:r<m>` refs and `frameId` in `actual` and
  `candidates`. The visual diff detects antialiased pixels by default (`ignoreAntialiasing:false`
  turns it off; `actual.antialiasedPixels`). The baselines folder is configurable
  (`--baselines-dir`, `NAUTAZ_BASELINES_DIR`, `artifacts setDirs`), and retention prunes `diffs/`
  but never the baselines.
- **Accessibility snapshot** (specs 030 and 036): `snapshot mode:"ax"` is 25–35 % faster and maps
  the nodes in one evaluation; cross-origin iframes, nested ones included, get their real AX tree
  through per-target DevTools sessions with the same refs as `dom`, and `scopeRef` works inside
  them. `interactiveOnly` snapshots are compact action rows over MCP (20–45 % of the compact DOM
  snapshot). Delta baselines are kept per parameter set (up to four per space). `AX_UNAVAILABLE` is
  reported on a real DevTools failure. `dom` stays the default mode.
- **Gherkin** (spec 031): declarative project step aliases with `--steps FILE`
  (`nautaz.steps/v1`), `@shared-space` on a `Rule` (one space and one `Background` for its
  scenarios), `--step-timeout` from 1000 to 60000 ms, `${secret_NAME}` inside `plan.run`
  DocStrings (redacted everywhere), `suggest` fills the typed parameters from the unknown step, and
  `contenteditable` hosts are textboxes.
- **Network and environment** (spec 032): `route` and `emulation` plan steps; MCP `workspace`
  `claim`/`release` and reject-only `consent`; `fulfill.bodyFile` served from the uploads folder
  (≤ 1 MiB); `har` and `traces` artifact folders with quotas and `artifacts prune --category`;
  service worker `fetch` requests are routed too; own icon for the "Simulated network" badge.
- **State files** (specs 033 and 039): `state save {encrypt:true}` writes `nautaz.state/v2`
  (AES-256-GCM with a per-user key in the Secret Service); `state` by `name` in a `state` folder
  (`--state-dir`, `NAUTAZ_STATE_DIR`, never pruned), also over MCP `act`; `state keyStatus` and
  `keyDelete` (never over MCP); a window chip and "Browser session" row for a loaded state file; state,
  HAR and traces folders in the "Recordings and screenshots" preferences.
- **`evaluate`** (spec 033): `world:"main"` runs in the page's main world behind a third switch
  (`--allow-evaluate-main-world` plus `policy evaluate:"main"`); `route` `continue:{}` passes a
  request through for the "evaluate without third parties" recipe.

### Fixed

- `state load` no longer leaves the seed URL in the space, its navigation events or the back
  history (`canGoBack:false`).
- The plan steps recorded by evidence are no longer duplicated in the re-execution plan.
- The `ffmpeg` probe retries while the executable is still busy (`ETXTBSY`).

### Notes

- Encrypting state files on Windows and macOS moves to spec 034, with the rest of those platforms.

## [0.2.0] - 2026-12-06

Tools to write and run deterministic tests with agents: assertions with visual diff, an
accessibility snapshot with `find` and deltas, Gherkin with Cucumber Expressions, network
interception and emulation, storage and portable session state, plus browser cookie import and
recordings that show what the agent did. First Windows and macOS packages, as an unsigned preview.

### Added

- **Cookies from an installed browser** (specs 017 and 018): `cookies` (`sources`, `default`,
  `setDefault`, `import`, `list`, `clear`) copies the cookies of explicit domains from a Chrome,
  Brave, Chromium, Edge or Vivaldi profile on Linux into one space. Values never appear in any
  output; sensitive sites are skipped unless `allowSensitive`, and device-bound cookies
  (`cf_clearance`, `__cf_bm`) are never imported. The window gets a "Browser session" menu per panel, a
  session chip and a default profile in Preferences.
- **Recordings** (spec 019): the agent's cursor and action marks (clicks, drags, wheel, touch, key
  and typing captions with sensitive text as `•••`) are drawn into the video by default;
  `format:"mp4"` (native VP9) and `codec:"h264"` (system `ffmpeg`); sessions of up to 2 h with idle
  pauses trimmed; `artifacts` command with per-kind output folders and a default recording format;
  "Recordings and screenshots" section in Preferences.
- **Upload limits**: configurable per file and in total (defaults 4 and 8 GiB), with a Preferences
  section.
- **MCP 2026-07-28** (spec 021): `nautaz mcp` serves 2025-11-25 and 2026-07-28 side by side, with
  compact `snapshot` and `status` results by default (`detail:"full"` for the full JSON), a 42 %
  smaller tool catalog and screenshots as MCP images with `inline:true`.
- **`expect`** (spec 023): one deterministic assertion per call (text, URL, title, count, state,
  value, attribute, screenshot, `not`), retried until `timeoutMs`, with `EXPECT_FAILED` details and
  candidates; visual comparison against named baselines with masks; plan steps and MCP.
- **Accessibility snapshot** (spec 024): `snapshot mode:"ax"` with the same refs as `dom`,
  `interactiveOnly`, `scopeRef`, `delta`/`since` snapshots and the read-only `find` command.
- **Gherkin with Cucumber Expressions** (spec 025): a static registry of 65 English and Spanish
  steps with typed parameters, DataTables and DocStrings, `--dry-run`, `--list-steps`, `suggest`
  and Cucumber Messages NDJSON output.
- **Network and environment** (spec 026): opt-in `route` (abort, fulfill, continue), network, CPU,
  geolocation and permission emulation per space, `har` and `trace`, all reachable over MCP; a
  "Simulated network" badge in the window.
- **Storage, state and `evaluate`** (spec 027): `storage` for localStorage, sessionStorage and
  IndexedDB of the loaded origins; portable `nautaz.state/v1` state files; `evaluate` in an
  isolated world behind two switches, neither reachable over MCP.
- **Windows x86_64 and macOS Apple Silicon packages** (spec 028): per-user NSIS installer and
  portable zip for Windows, `.dmg` for macOS, built in the release CI. Unsigned preview: the browser
  engine answers `UNSUPPORTED_PLATFORM` on both until spec 034.

### Fixed

- MCP `serverInfo.version` reports the product version.
- Clicking a ref waits for the scrolled frame before sending the click.
- `ffmpeg` detection is retried after a probe timeout.
- Artifact folders refuse the macOS `/private` aliases of system folders.
- `serve` reports `UNSUPPORTED_PLATFORM` outside Linux, like the window.
- Dependencies updated for RustSec advisories (`curve25519-dalek`, `url`, `pin-project-lite`).

## [0.1.5] - 2026-11-20

First published release: Nautaz Browser for Linux x86_64.

### Added

- Real Chromium (CEF 154) in isolated spaces, driven by agents through the `nautaz` CLI, a local
  socket daemon (`serve`), MCP over stdio and a native Gherkin runner; `plan` for multi-step
  scripts and priority `cancel`.
- Control and observation: refs bound to element identity, DOM snapshots, `wait`, `act`, clicks,
  typing, touch gestures, scrolling, dialogs and popups, downloads and uploads, cross-origin
  iframes, `text`/`html`/`meta`, screenshots, PDF export, WebM recordings, evidence timelines,
  console, resources, metrics, CrUX, emulation and explicit consent handling.
- Native headless mode on Linux (no `DISPLAY` or Xvfb), service mode, crash isolation per space and
  artifact quotas and retention.
- Desktop window: a tiled workspace that serves the same socket, with an inspector (console,
  network, activity, SEO and performance), Canopy design tools, per-space memory, monitor choice,
  light and dark themes and English and Spanish; agent commands no longer block the window.
- Packages for Ubuntu 20.04 and newer: `.deb`, `tar.gz` and AppImage with SHA-256 files, a
  CycloneDX SBOM and a license report; signed offline updates with side-by-side install and
  rollback (`nautaz update`, F46).
