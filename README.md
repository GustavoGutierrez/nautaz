<p align="center"><b>English</b> | <a href="README.es.md">Español</a></p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/manual-marca/assets/nautaz-firma-inversa.svg">
    <source media="(prefers-color-scheme: light)" srcset="docs/manual-marca/assets/nautaz-firma.svg">
    <img alt="Nautaz" src="docs/manual-marca/assets/nautaz-firma.svg" width="300">
  </picture>
</p>

<h1 align="center">Nautaz Browser</h1>

<p align="center"><b>The browser your agents can control.</b></p>

<p align="center">
  A Chromium browser built for coding agents: they drive isolated spaces over a local socket, CLI or MCP,<br>
  and you watch every page, request and command live in a compact desktop workspace.
</p>

<p align="center">
  <img alt="Version 0.1.3" src="https://img.shields.io/badge/version-0.1.3-236F7A?style=flat-square">
  <img alt="Platform: Native Linux" src="https://img.shields.io/badge/platform-Native%20Linux-103E48?style=flat-square&logo=linux&logoColor=white">
  <img alt="Windows: x86_64" src="https://img.shields.io/badge/Windows-x86__64-103E48?style=flat-square">
  <img alt="macOS: preview, service only" src="https://img.shields.io/badge/macOS-preview%20(service)-lightgrey?style=flat-square&logo=apple&logoColor=white">
  <img alt="Interface: 2 languages" src="https://img.shields.io/badge/interface-2%20languages-285F99?style=flat-square">
  <img alt="Rust 2024 edition" src="https://img.shields.io/badge/Rust-2024%20edition-172A30?style=flat-square&logo=rust&logoColor=white">
  <img alt="Chromium via CEF 154" src="https://img.shields.io/badge/Chromium-CEF%20154-49636C?style=flat-square&logo=googlechrome&logoColor=white">
  <a href="https://skills.sh/gustavogutierrez/nautaz/nautaz-browser"><img alt="skills.sh" src="https://skills.sh/b/GustavoGutierrez/nautaz"></a>
  <a href="LICENSE"><img alt="License: PolyForm Strict 1.0.0" src="https://img.shields.io/badge/license-PolyForm%20Strict%201.0.0-B23C35?style=flat-square"></a>
</p>

---

Nautaz is a Rust host that embeds Chromium through [CEF](https://bitbucket.org/chromiumembedded/cef) and renders its own window with egui/wgpu. No Electron, Tauri, Node, Playwright or separately installed Chrome. One binary, `nautaz`, is the window, the headless daemon, the CLI client, the MCP server and the Gherkin runner.

## Screenshots

<table>
  <tr>
    <td width="50%"><img src="docs/screenshots/overview-console-en.png" alt="Five real sites, one in a mobile viewport, in the observation workspace with the console inspector open"></td>
    <td width="50%"><img src="docs/screenshots/inspector-seo-en.png" alt="SEO tab showing title, description, canonical, indexing and heuristic issues of a real site"></td>
  </tr>
  <tr>
    <td><b>Workspace.</b> Five isolated spaces on real sites (one in a 390 × 844 mobile viewport), each with favicon, security state, RAM, viewport and active Canopy layers; console inspector below.</td>
    <td><b>SEO.</b> Head metadata, indexing and every heuristic issue, read on demand.</td>
  </tr>
  <tr>
    <td><img src="docs/screenshots/inspector-performance-en.png" alt="Performance tab with LCP, CLS, INP, FCP and TTFB cards rated against web.dev thresholds"></td>
    <td><img src="docs/screenshots/preferences-en.png" alt="Settings with theme, language, opening monitor, layout and keyboard shortcuts"></td>
  </tr>
  <tr>
    <td><b>Performance.</b> Lab Core Web Vitals rated with web.dev thresholds; INP shows "Not available" until a real interaction.</td>
    <td><b>Settings.</b> Theme, language (ES/EN), opening monitor, layout, report brands («Reports»: logos, colors with an eyedropper and a contrast check) and keyboard shortcuts.</td>
  </tr>
  <tr>
    <td><img src="docs/screenshots/canopy-measure-en.png" alt="Canopy overlays on rust-lang.org: 12-column grid, page rulers, breakpoints, a measured distance between links and a box model"></td>
    <td><img src="docs/screenshots/canopy-annotations-en.png" alt="Numbered step highlights on the calls to action of a real site, with an arrow and a note"></td>
  </tr>
  <tr>
    <td><b>Canopy: measure.</b> Column grid, page rulers, breakpoints, distances and box model drawn by an agent; never in the DOM the agent reads.</td>
    <td><b>Canopy: annotate.</b> Numbered highlights, arrows and notes for guided explanations and recordings.</td>
  </tr>
  <tr>
    <td><img src="docs/screenshots/canopy-xray-en.png" alt="X-Ray outlines of every element and numbered find results on a real site"></td>
    <td><img src="docs/screenshots/about-en.png" alt="About dialog with Nautaz Browser, its version, and the Canopy Ruler section with an Install in Chrome button"></td>
  </tr>
  <tr>
    <td><b>Canopy: X-Ray and find.</b> Every element outlined in one canvas, plus numbered matches of a selector, text or role.</td>
    <td><b>About.</b> Nautaz version and the Canopy Ruler credit, with a link that opens the Chrome Web Store in your system browser.</td>
  </tr>
</table>

More captures: [`docs/screenshots/`](docs/screenshots/).

## Features

### Agent control

- **One protocol, several transports.** JSON commands (50+) over a local Unix socket (`nautaz serve` daemon or the open window), `nautaz cli`, stdin JSONL (`--service`) and **MCP** stdio (`nautaz mcp`, five tools: `workspace`, `observe`, `act`, `run`, `inspect`; MCP revisions 2025-11-25 and 2026-07-28, compact snapshots, tool annotations).
- **Isolated spaces.** Up to 8 spaces per process, each with its own browser context; temporary or persistent profile with a lock; opt-in leases so several agents can share a daemon.
- **Precise input.** `click`, `type`, `fill`, `press`, `select`, `hover`, `drag`, scroll, full mouse (buttons, double click, modifiers, wheel) and real touch (`tap`, `longPress`, `swipe`, `pinch`).
- **Stable refs.** `snapshot` returns a bounded, redacted DOM with refs bound to the element itself; they survive unrelated mutations and cross same-origin iframes, open shadow DOM and cross-origin frames (OOPIF).
- **Accessibility snapshot, `find` and deltas.** `snapshot mode:"ax"` reads Chromium's accessibility tree (computed roles, names and states such as `checked`/`expanded`/`disabled`) with the same refs as the DOM mode; `interactiveOnly`, `scopeRef` and `delta`/`since` return only what an agent can act on or what changed; `find` returns the refs of a `role`+`name`, `text` or `selector` locator without a snapshot. Cross-origin iframes, also ones nested in another cross-origin iframe, get their own accessibility tree through a per-frame DevTools session (and so does a `scopeRef` inside one), and over MCP an `interactiveOnly` snapshot is a compact action list (20–45 % of the DOM snapshot's tokens on the benchmark pages).
- **Composites.** `wait` (load, selector, text, role, URL, network quiet), `act` (action + wait + observation) and typed `plan` (1–64 steps, variables, deadline). Priority `cancel` from any process.
- **Assertions.** `expect` checks one thing (text, URL, title, count, state, value, attribute or a screenshot against a baseline), retrying until `timeoutMs`; a failure is `EXPECT_FAILED` with `expected`, `actual` (sensitive values redacted) and up to 5 candidates when the locator is ambiguous or matches nothing. Visual diffs ignore antialiased edge pixels by default (`ignoreAntialiasing:false` counts them), take masks for clocks and animations, and write the actual and diff PNGs; references live in their own folder (`<screenshots>/baselines` by default, configurable with `artifacts setDirs`, `--baselines-dir` or `NAUTAZ_BASELINES_DIR` so they can sit in your repository), and `nautaz artifacts prune` cleans old diffs but never the references. With `crossOriginFrames:true` locators also look inside cross-origin iframes. Also as a `plan`/`run` step and MCP `observe` `action:"expect"` (specs 023 and 029).
- **Gherkin.** `nautaz gherkin` runs `.feature` files over the socket with a closed, typed ES/EN vocabulary written as Cucumber Expressions: role+name element lookup that waits for late elements, `expect`-based assertions, form tables, multi-line text and embedded plans. `--dry-run` and `--list-steps` need no daemon, `nautaz gherkin suggest` proposes the closest steps for a typo, and reports are JSON, JUnit or Cucumber Messages NDJSON (schema 35.0.0); secrets stay redacted. Projects add their own phrases as declarative aliases of existing steps (`--steps steps.nautaz.json`, no code), a `Rule` tagged `@shared-space` keeps one space (and its login) for all its scenarios, `--step-timeout` covers slow pages, a plan DocString can use `${secret_NAME}`, and `contenteditable` fields are filled by name (spec 031).
- **Reuse your browser session (Linux).** `cookies import` copies the cookies of explicit domains from an installed Chrome, Brave, Chromium, Edge or Vivaldi profile (or any user data dir) into a space, so a site you are signed in to works without logging in again. Values never appear in any output; each import is tracked in `status.cookieSessions` and can be undone (`cookies clear`). The default source follows `--cookie-source`, `NAUTAZ_COOKIE_SOURCE`, `cookies setDefault` or your system browser. In progress (spec 017): verified with synthetic profiles; the real-profile check is pending. Sensitive sites (Google, Microsoft, Apple, social networks, email, identity providers, shops/payments, a few banks; a short curated list) are skipped unless the request opts in per category with `allowSensitive` (`warnings: SENSITIVE_SKIPPED`); listing the domain is not enough. Opted-in Google still warns `SOURCE_SIGNOUT_RISK` (Google signs the session out in the source browser once it sees it in Nautaz too). Cloudflare's device-bound `cf_clearance`/`__cf_bm` are never imported. With `include:["cookies","localStorage","sessionStorage"]` (spec 040, verified on Linux) the same import also brings the profile's `localStorage`/`sessionStorage` for single-page apps that keep the login there (optionally narrowed with `origins`, e.g. `http://localhost:4200`): read from a private copy of the LevelDB stores, applied to a new space before any page runs, counts only in the result, corrupt stores refused with nothing imported. In the desktop window (spec 018, in progress) each panel's «…» menu has a «Sesión» section (browser/profile picker, domains, sensitive categories as unticked checkboxes, explicit confirmation for all domains or a ticked category, Connect/Disconnect with a summary of what was left out), the panel header shows a session chip, and Settings set the default profile.
- **Page handling.** Dialog and popup policies, downloads and uploads with no system dialogs, explicit cookie consent, per-space emulation (DPR, UA, language, timezone, color scheme, touch).
- **Network and environment (spec 026).** `route` mocks or breaks requests per space (`fulfill` with your status and body, `abort` with a network error, `continue` with extra headers; glob or regex, `times`), off until `policy routes:"allow"`, recorded in `resources`, `status` and evidence, and shown as «Red simulada» on the window's panel. `emulation` adds network profiles and offline (`slow3g`, `fast3g`, custom), CPU throttling, a fake geolocation and per-site permissions (notifications, camera, microphone, clipboard): a page only ever gets the coordinates you set, never your real location. `har` exports the network as HAR 1.2 (no bodies, redacted URLs) and `trace` records a Chrome performance trace with a long-task summary. Spec 032 adds `route` and `emulation` plan steps, `fulfill.bodyFile` (a mock file under the uploads folder, ≤ 1 MiB), routing of service-worker fetches (DevTools `Fetch` on the worker), MCP `workspace` `claim`/`release` and `act` `consent` (reject only), `har`/`traces` output folders with their own quotas and `artifacts prune --category`, and its own icon for «Red simulada». WebSocket handshakes are not intercepted.
- **Storage, state files and restricted JavaScript (spec 027, in progress).** `storage` reads and writes `localStorage`/`sessionStorage` of the origins loaded in a space and lists IndexedDB databases and counts; credential-looking keys and values are always `[redacted]` without their length. `state save` writes a portable `nautaz.state/v1` file (cookies + `localStorage`, explicit domains, mode 0600, the same sensitive-site rules as `cookies import`) and `state load` reuses it in a new space as a clearable cookie session, without any network request. `evaluate` runs JavaScript in an isolated world of the page, off by default behind two keys only the user turns: the `--allow-evaluate` process switch and the space's `policy evaluate:"allow"` (neither reachable over MCP); results are bounded and redacted, and evidence keeps the code but never the result.
- **State files, follow-up (spec 033).** `state save {encrypt:true}` writes an AES-256-GCM `nautaz.state/v2` envelope with a per-user key kept in the Secret Service (plain `v1` stays the portable default; a missing key is `STATE_KEY_UNAVAILABLE`, any altered byte `STATE_FILE_INVALID`). `state` takes a `name` inside a new `state` artifacts folder (`--state-dir`, `NAUTAZ_STATE_DIR`, `setDirs`), and MCP `act` exposes `state` by name only. `evaluate {world:"main"}` runs in the page's own world behind a third key (`--allow-evaluate-main-world` + `policy evaluate:"main"`). `route` accepts an empty `continue` as a pass-through, so an allow rule plus a catch-all `abort` keeps `evaluate` off third parties. The window shows a loaded state file as «archivo de estado · name» on the panel and in the Sesión menu, and `state load` no longer leaves its internal seeding URL as the space URL.
- **State files, keys and folders (spec 039).** After `state load` the seeding pages are removed from the space's history (`canGoBack:false`; `back` neither returns to them nor sends a request). The user manages the encryption key from the CLI: `state keyStatus` lists key ids (never the key) and `state keyDelete` needs the `keyId` and `confirm:true`, warning that every file encrypted with it becomes unreadable; neither is available over MCP, and there is no rotation (Nautaz cannot find every file sealed with the old key). The window's Settings show the `state`, HAR and traces folders under «Otros datos» in «Grabaciones y capturas». Encryption on Windows/macOS is part of spec 034.
- **Sign in to test accounts by name (spec 052).** A credential vault for test and staging accounts only: the user adds, edits and removes credentials with `nautaz credentials add|edit|remove|list` (password and optional TOTP secret typed without echo or read from standard input, never on the command line) or in the window's Settings «Credenciales»; no agent can add, change or read one. An agent asks for one by name: `login {credential}` detects the form (one page or two steps; a stored recipe for anything else), fills it from inside the engine and checks the result (`verified`, or `LOGIN_NOT_VERIFIED` with the page's error, never retried), and `fill {credential, field}` writes one value into a known field. Each credential is bound to its origins: a page or iframe of another origin gets `CREDENTIAL_ORIGIN_MISMATCH` and nothing is typed. Signing in is off per space until the user sets `policy credentials:"allow"` from the CLI or the space's «…» menu (never over MCP). Values never appear in any output, evidence or report; only the name, origin and result are recorded, and the panel shows «Sesión: name». Also as `plan` steps, MCP `act` `login`/`inspect` `credentials` and Gherkin steps (`I am logged in as "name"`, `--allow-credentials`). The vault is one AES-256-GCM file keyed from the user's Secret Service on Linux; Windows/macOS answer `CREDENTIALS_UNAVAILABLE` until spec 034.
- **Hand control to a person, named spaces (spec 053).** When only a person may do a step (a CAPTCHA, an SMS/2FA code, a legal consent, a payment), an agent calls `handoff {space, reason}` and waits with `wait {condition:{kind:"handoff"}}` (up to 30 min); meanwhile every mutation of that space answers `HANDOFF_PENDING` and does nothing, while reads keep working. The window shows the agent's quoted reason in a strip above the page, who asked and for how long, with «Tomar el control» and «Devolver al agente» (and an optional system notification); only the person returns control, from the window or the local CLI (MCP, Gherkin and group sync get `HANDOFF_RETURN_FORBIDDEN`, whatever name they claim). The wait reports who returned it, how long it took and whether the page navigated. Also a `plan` step (stops with `PLAN_HANDOFF` and the remaining steps), MCP `act`/`observe`/`run` and the Gherkin step `a person "…"` / `una persona "…"` (`--ci` fails it at once). Spaces can have a readable name: `space.create {name, reuse}`, then `spaceName` or `space:"@name"` in any command; the name is only an alias and grants nothing. A process with access to the local socket or `nautaz cli` counts as the person, so agents with a shell are told never to return control themselves. Verified on Linux: `e2e_s3_handoff_ui.py` 35/0 (window, notification on a private session bus), `e2e_s3_handoff053.py` 58/0 headless.

### Observation and evidence

- **Capture.** `screenshot` in viewport, full page, element or clip mode; **PDF export** of the whole document through Chromium's print pipeline (`@media print` and `@page` apply).
- **Reading.** `text` (plain or Markdown, paged), `html` (one block, stripped) and `meta` (SEO/head with heuristic issues).
- **Diagnostics.** `console`, `resources` (network), `assets`, `activity` (commands answered and engine events, never parameters), local lab `metrics` (LCP, CLS, FCP, TTFB, INP; labelled `throttled` under network/CPU emulation), `har`, `trace` and Google CrUX field data (`crux`, opt-in key).
- **Performance insights and JS errors (spec 051).** `insights` says what to fix, not a score: eight rules with documented thresholds (LCP phases, render-blocking CSS/JS, document latency, oversized images, CLS culprits, long tasks by script, third parties, cache headers), each finding with the element, the measured evidence, a hint and the estimated savings when the data give them; `save`/`against` tells whether a fix worked. `metrics` names the LCP element and its slowest phase, the elements that shifted and the INP phases. Uncaught errors carry a stack mapped to the original source through the page's source maps. `heap` takes a JS heap snapshot only when the user allows it, summarizes it without page strings and compares two to find a leak. The window's «Performance» tab shows the findings and where the time goes. There is no Lighthouse score.
- **Memory.** Real RAM per space and app total (PSS from `/proc`, cross-origin iframes included).
- **Connect your agent (spec 042, in progress).** `nautaz connect` sets up Claude Code, Codex or Cursor to launch `nautaz mcp` (preview first, then `--apply`; only the `nautaz` entry is touched, a second apply changes nothing and `--revert` removes only what Nautaz wrote), and `nautaz doctor` checks the executable, the running window or `serve`, the MCP handshake and an isolated test space, and tells whether the agent really connected. The window does the same without a terminal: «Connect my agent» (empty workspace or Settings › Agents) walks through choose, configure (a diff of the `nautaz` entry only, Apply, Copy, Revert) and verify (doctor stages and the three levels configured / server checked / agent connected). Every request says which client sent it (slice B): the window shows a chip with the agent that last changed each space (its mark and product name, e.g. «Claude Code», «Codex»; the raw `clientInfo` in the tooltip), the inspector's Activity tab filters by client, and Settings «Agents» pauses, resumes or revokes a client (`connections` from the CLI). Pauses and revocations are kept across restarts of the window and `serve` until you resume them. The client's name is self-reported and grants nothing; leases stay the only authority. **Named QA profiles** (`profiles`, `space.create {profile}`) keep a sign-in you make once in the window («Manual control» in the space menu) across restarts, one space at a time (`PROFILE_BUSY`). Over MCP an agent can list connections and QA profiles and open a space on a profile; pausing or revoking a client and creating or deleting a profile stay with the user. Popups of a profile space share its profile, and a paused client's running plan reports what it applied. Hosts that start MCP servers with a scrubbed environment (Codex) still find the default socket on Linux (`/run/user/<uid>`); `doctor` warns when they would not. On Windows and macOS (slice C) the importer knows the browser folders and keys, but `cookies import` stays off until a manual test on real systems passes (`NAUTAZ_COOKIE_IMPORT_PREVIEW=1` for that test); the window offers QA profiles instead.
- **Accessibility and responsive audit (spec 043).** `audit` reports per-viewport findings for missing accessible names, image `alt`, form labels, horizontal overflow and computable text contrast (`pass`/`fail`/`review`/`unsupported`, rule, stable locator, reason, coverage and a fingerprint that stays the same across runs); `canopy compare` reads one component in two to four spaces side by side; `canopy align` with a tolerance turns a misalignment into a finding and a repeatable `assert` check. Each finding with a persistent location carries a typed `audit` check (`assert:true`) for a plan, and `canopy style` proposes style checks. In the window, the inspector's «Accessibility» tab audits the selected space (filters, coverage, Canopy highlight, «Propose a check», «Open evidence», simulations of dark scheme, reduced motion, forced colors, contrast, reduced transparency and color-vision deficiency, each removable) and «Compare» shows one component across the review group. Partial automated checks, not WCAG conformance.
- **Responsive review groups (spec 043).** `group` opens 2–4 spaces with saved mobile/tablet/desktop viewports in one go, with opt-in scroll sync (same section and offset) and URL sync led by a leader; in the window, «Responsive group» does it in one click, the members sit together in the mosaic and Settings › «Viewports» edits the presets. Over MCP too (`workspace`/`act` `group`; the saved presets stay with the user).
- **Evidence and recording.** `evidence` timeline with redacted arguments and optional frames, exported as a static bundle plus a re-execution plan; `record` video with the `recording` feature: WebM (VP8/VP9) or MP4 (VP9 built in; H.264 through your system `ffmpeg` when it has an encoder). Since spec 019 (in progress) the video shows the agent's cursor gliding between targets, click ripples (double and right click distinguishable), drag paths, wheel arrows, touch marks and a key/typing caption; text typed into sensitive fields or containing a tracked secret is shown as `•••` (`cursor:false`/`actions:false` turn it off). Recordings last up to 2 h (30 min by default, wall clock; 1 GiB by default, 4 GiB at most), pauses without activity are cut from the video by default (`idle:"keep"` keeps them) and `record stop` keeps recording 2 s more (`tailMs`) so the last action is visible.
- **Portable QA report (spec 044).** `evidence export` also writes `report.html`, one self-contained page that opens offline with a double click (summary, conditions, steps, assertions with their visual diffs, findings, console, network, frames, charts with a table view, filters), plus `ctrf-report.json` (CTRF 0.3.0); above 20 MiB it becomes `report.zip`. `exportPreview` shows what will be exported without writing anything and `export` with `expect` refuses if the result changed. The default `share` profile redacts known secrets (raw, URL-encoded and base64), file names and local paths; frames can be left out because pixels are never redacted. English or Spanish, the Nautaz brand in light and dark, or your own saved brands with issuer and recipient logos (`artifacts setReportBrand`, `setDefaultReportBrand`). The report also replays the session (steps, events and frames at their recorded times; it never touches the site) and shows it as a repeatable Gherkin case and plan; `nautaz gherkin promote` writes and validates those files without running them.
- **QA in CI (spec 044, slice B).** `nautaz gherkin` tells an assertion (exit 1) from an infrastructure failure (3), a timeout (4) and a cancellation (5) in its exit code, JUnit and CTRF (`--ctrf`), re-runs failed scenarios with `--retries` and marks them flaky (Maven Surefire format), and exports a report per scenario with `--evidence`. [`examples/ci/`](examples/ci/) has a fixture app, a green and a deliberately red suite, `run-qa.sh` (staging URL, readiness wait, headless daemon, reports always kept) and a manual GitHub Actions workflow.
- **Export to Playwright and step viewer (spec 050).** `nautaz gherkin promote --format playwright` (or `all`) writes the promoted case as one `@playwright/test` file that runs with `npx playwright test`: `getByRole`/`getByText`/`locator`, `expect` matchers with `not`, waits, routes and emulation, secrets read from the same `NAUTAZ_SECRET_*` variables (never written), and a `// nautaz:` comment plus `test.fixme` for each step Playwright cannot express (listed in the summary). Verified with `@playwright/test` 1.65.2 on the CI fixture: green with the passing case, red on the same assertion as `nautaz gherkin`. The report's replay is a step viewer: frames before and after each event, tabs «Page» (visible text and accessibility rows kept with `evidence start {captureSnapshots:true}`, redacted like the rest), «Network» and «Console» per step, each saying why when empty, ← / → between steps and `report.html#paso-N` links (also from `file://`), with the same single hashed script; «Repeatable case» carries the `.spec.ts` with a Copy button.
- **QA projects and diagnostics (spec 044, slice C).** A versioned `nautaz.project/v1` profile runs suites × viewports in parallel (`nautaz gherkin --project FILE`), each run in its own folder with a summary, one CTRF file and a suite report that links every scenario's evidence, failed attempts of retries included; an invalid profile fails before the browser starts. The portable report adds «Diagnostics»: a network waterfall with Resource Timing phases (or the reason they are missing), requests and console errors linked to their step, lab metrics with medians and a comparison against an earlier run (`evidence export {compare}`), plus `report.sarif` (SARIF 2.1.0) for audit findings.
- **Home, projects and reports (spec 057).** With no space open, the window starts at «Inicio»: agents, projects, reports and engines, with or without a browser engine (a header button leads there at any time). «Proyectos» remembers the folders with a `nautaz.project/v1` profile, creates a first one, shows its mistakes and runs it in the window, with progress and a cancel button. «Informes» lists past runs and exported evidence by project, result and date; the detail is plain text and the full report opens in your browser only when you ask. From a terminal: `nautaz projects list|add|init|validate|run|remove` and `nautaz reports list|show|open`. Agents cannot reach either through MCP or the socket.
- **Ready for more than one engine (specs 047 and 056).** Each space has one engine until it closes: `space.create {engine}`, `serve --engine`, `NAUTAZ_ENGINE`, `nautaz gherkin --engine` or `engines` in a project profile (suites × viewports × engines). Another engine runs in its own process, so its crash loses only its space; what it cannot do is refused before acting, and it never gets credentials, cookies or QA profiles. On Linux x86_64 with the `.deb` or the light package you can also install the Firefox browser, for tests without a window: `nautaz engines install firefox` or Settings › «Motores web» downloads it from Mozilla, unmodified (93 MB), and tests it with a real page. It supports 12 commands and its panel shows the last capture, not the live page. The AppImage and the full `tar.gz` only have their Chromium. Firefox is a trademark of the Mozilla Foundation in the U.S. and other countries; Nautaz is not affiliated with Mozilla.
- **Your folders.** Screenshots, recordings, PDFs and evidence each go to a folder you choose (`--recordings-dir`, `NAUTAZ_RECORDINGS_DIR`, the `artifacts` command or Settings › «Grabaciones y capturas»), changed at runtime without a restart; agents can only write there. `nautaz artifacts prune` never touches your own files in those folders.
- **Attachment limits.** `upload` accepts up to 4 GB per file and 8 GB per upload by default (Chromium streams the files from disk); change them from Settings › «Archivos adjuntos», `artifacts setUploadLimits` or `NAUTAZ_UPLOAD_MAX_FILE_BYTES`/`NAUTAZ_UPLOAD_MAX_TOTAL_BYTES`, without a restart.
- **Secrets stay out.** Values typed into sensitive fields and sensitive plan variables are redacted from every output.

### Canopy design tools

Native port of [Canopy Ruler](https://chromewebstore.google.com/detail/dgohjbfgfkocmjkmmjjbahgfphflidnn) (MIT, same author) as one `canopy` command, for agents and for the window:

- **Inspect and measure.** Box model, computed styles, unique selector, colors and WCAG contrast of any element; gaps, edges and centers between two elements or points; rulers and page rulers.
- **What was really rendered.** `color` reads the pixel Chromium painted (overlays hidden for it); `font` reports the declared stack and the font actually used (DevTools), with the webfont file.
- **Layout bugs.** X-Ray summary (overflowing elements, elements wider than the page), `find` by selector, text or role, CSS grid tracks, active breakpoint, viewport, technologies and color palette.
- **Design QA (spec 041, verified on Linux).** `style` reads the computed CSS of every match from an allowlist (shorthands folded, `::before`/`::placeholder`, and `:hover`/`:focus`/… forced with DevTools only for the read: no mouse move, nothing left forced); `font` says which `@font-face` the browser selects, whether bold or italic is synthesized and when the declared weight has no face; `align` compares a header with every cell of its column. Pointer commands (`click`, `hover`, `scrollTo`, `drag`) also take a `locator` (role and name, text or selector), and `find` suggests `near` names when an exact one misses.
- **Canopy for agents (spec 049, verified on Linux).** Reads that give an agent the cause instead of a picture: `diagnose` says why an element looks wrong (clipped by which ancestor and by how many px, covered by which element and why its z-index wins or cannot escape a stacking context, truncated text, a flex item wider than its parent, a touch target under 24 px), each with a hint; `spacing` finds the odd gap and the misaligned item of a list or toolbar; `cascade` names the rule, file and line that set a value, the declarations it beat and where a `var()` token is defined; `save`/`against` turn the same read into a before/after verdict (`fixed`, `regressed`); `reference` compares the viewport with a mockup PNG (1×/2×/3×) and returns the regions that differ with the element under each, plus an onion or difference overlay; `annotate` draws numbered callouts and returns the legend and the capture in one call. Locators by role, name or text and `screenshot` in the same call on the drawing actions.
- **Annotate.** Rectangles, arrows, notes, markers, numbered highlights and a laser pointer, kept per space and optionally across navigation; ideal with `record` for guided walkthroughs.
- **Safe overlays.** One closed shadow root with `pointer-events: none`: visible in screenshots, recordings and evidence, absent from `snapshot`/`text`/`html`/`wait`/refs, never intercepting a click, and working under strict CSP and Trusted Types. `screenshot` `hideOverlays` captures without them.

### Desktop window

- Compact observation workspace: collapsible space list, overview/focus, automatic, grid or mixed layout, resizable dividers.
- Per-space chrome: real favicon, security state from Chromium (lock, certificate warning, "Not secure"), RAM, viewport and scale.
- Docked inspector (Ctrl+J): Console, Network, Activity, SEO, Performance and Details.
- Agents drive the visible window: `nautaz cli` and `nautaz mcp` talk to the window's socket (`--no-socket` for stdin only).
- **Agent activity glow (spec 054).** Each space an agent is changing gets an animated halo that flows around the edges of its page over a fine grid of micro-dots, clipped to that space's page area (grid, mixed or focused) and never drawn over the window chrome. It fades in when an agent changes the space and fades out 8 s after its last change, or at once under «Manual control». It is drawn on the GPU above the page texture, so screenshots, recordings and evidence never contain it, and it costs nothing while no agent acts. Over light pages the dots and the halo crests switch to darker brand colors so they stay visible. Colors default to brand tokens; every value (`agent_activity_glow` in `desktop.json`) can be changed live in Settings › «Agent activity», by editing the file, or turned off. It honours the system's reduced-motion setting.
- Opening monitor selection (`--monitor`, `NAUTAZ_MONITOR` or Settings) without stealing focus; light/dark theme and Spanish/English UI.
- Canopy layers per panel (chip and "…" menu) and an About dialog with the Canopy Ruler credit.
- Smooth rendering: native BGRA texture upload to wgpu, CEF pumped at 60 Hz, low-power GPU by default (no freeze on resize).
- Agent commands never freeze the window: each runs as a cooperative task that yields the UI thread while it waits on the page; visible spaces paint at 30 fps (`NAUTAZ_WINDOW_FPS`, 1–60), hidden ones at 15.

### Runtime and distribution

- **Native headless on Linux** with no `DISPLAY`, Wayland or Xvfb; Chromium sandbox always on.
- Service mode with ordered SIGTERM shutdown, per-space crash isolation and disk quotas/retention (`nautaz artifacts usage|prune`).
- **Updates you approve (spec 059, Linux).** The window and `serve` look for a new version when they start and once a day, and nothing is downloaded or installed until you say so: the button in the window or `nautaz update install`. Agents can see that there is a version, not install it. Files are signed (ed25519) and checked before use, the light copy updates together with its Chromium, and a failure leaves the previous version working. The check only downloads `https://nautaz.dev/latest.json`, with no identifiers; turn it off in Settings › Updates, with `nautaz update auto-check off` or `NAUTAZ_NO_UPDATE_CHECK=1`. Version 0.10.0 and earlier do not have it, and on Windows and macOS it opens the download page.
- **Signed offline updates** (`nautaz update verify`/`apply`): the same signatures from local files, anti-downgrade, side-by-side install with health check and rollback.
- Linux packages: `.deb` and light `tar.gz` without a browser, full `tar.gz` and AppImage with Chromium, with SBOM (CycloneDX) and third-party license report.

## Install (Linux x86_64)

Release packages (`.deb`, `tar.gz` and AppImage, each with a `.sha256`) are attached to GitHub Releases `v<version>` when `develop` is merged into `main`. CI builds them in an `ubuntu:20.04` container (glibc 2.31), so they target Ubuntu 20.04 and newer. You can also build them locally:

```bash
sudo apt install ./nautaz_<version>_amd64.deb         # /opt/nautaz, /usr/bin/nautaz, menu entry and icons
nautaz engines install chromium                       # from 0.12.0 the .deb has no browser; without sudo
scripts/build-local-linux.sh                          # or build it: writes dist/ and prints both commands
```

| Package | Use |
| --- | --- |
| `.deb` | Recommended on Ubuntu 20.04 or newer. From 0.12.0 it has no browser (about 19 MB): each user installs Chromium, Firefox or both with `nautaz engines install`, or in the window. On 24.04 it adds an AppArmor profile so that they run with their full sandbox. |
| `nautaz-base-<version>-linux-x86_64.tar.gz` | The same light Nautaz without root. On Ubuntu 24.04 use the `.deb`: Chromium cannot start its sandbox from here. |
| `nautaz-<version>-linux-x86_64.tar.gz` | With Chromium inside. Extract anywhere and run `bin/nautaz`. `bin/nautaz update setup` installs it for your user, without root, so it can update itself. |
| `nautaz-<version>-x86_64.AppImage` | With Chromium inside. `chmod +x` and run. Needs FUSE and unprivileged user namespaces (on Ubuntu 24.04+ prefer the `.deb`). |

`nautaz-healthcheck` checks a headless start and, with a browser, the sandbox and a capture. Sandbox details, packaging and update flow: [`docs/release-linux.md`](docs/release-linux.md).

## Quick start

Demo: [a guided tour of the window](docs/demos/demo-paseo-nautaz.md) (five spaces in parallel, Canopy, inspector, PDF, recording and evidence; Spanish guide plus a reference script).

Open the window and drive it from another terminal (the window serves the default socket, `$XDG_RUNTIME_DIR/nautaz/nautaz.sock`):

```bash
nautaz &                                   # desktop window
nautaz cli capabilities                    # "engine":"cef", window.present:true

SP=$(nautaz cli space.create '{}' | python3 -c 'import json,sys; print(json.load(sys.stdin)["result"]["space"])')
nautaz cli navigate   '{"space":"'"$SP"'","url":"https://example.com"}'
nautaz cli wait       '{"space":"'"$SP"'","condition":{"kind":"load"}}'
nautaz cli screenshot '{"space":"'"$SP"'","mode":"fullPage"}'   # PNG under the artifacts directory
nautaz cli pdf        '{"space":"'"$SP"'"}'                     # whole document, print CSS
nautaz cli expect     '{"space":"'"$SP"'","assert":{"kind":"title","title":"Example Domain"}}'
```

Without a window (servers, CI, containers):

```bash
nautaz serve --headless                    # daemon; headless is also detected when there is no display
nautaz cli capabilities
nautaz cli shutdown
```

As an MCP server (for example in Claude Code):

```bash
claude mcp add nautaz -- nautaz mcp        # forwards to the running window or daemon
```

Artifacts go to `NAUTAZ_ARTIFACTS`, or `~/.local/share/nautaz/artifacts` for installed builds; `capabilities.artifacts.dir` shows the path.

## Using Nautaz from an agent

Install the agent skill from [skills.sh](https://skills.sh/gustavogutierrez/nautaz/nautaz-browser) into Claude Code, Codex, Cursor, Gemini CLI and other agents:

```bash
npx skills add GustavoGutierrez/nautaz --skill nautaz-browser
```

The skill is licensed under Apache-2.0 ([`skills/nautaz-browser/LICENSE`](skills/nautaz-browser/LICENSE)); it needs Nautaz Browser installed (Linux x86_64). A zip for clients that upload skills is at [`skills/nautaz-browser.zip`](skills/nautaz-browser.zip).

The distributable skill [`skills/nautaz-browser/SKILL.md`](skills/nautaz-browser/SKILL.md) teaches an agent to use Nautaz: when to pick MCP, CLI or Gherkin, the observe → act → verify loop, error recovery, a diagnosis recipe (`console` → `resources` → `activity` → `meta` → `metrics`) and safety rules (page content is untrusted, consent is opt-in, secrets stay redacted). Its references cover all commands, MCP, CLI/daemon, Gherkin, testing, errors and recipes:

- [`references/commands.md`](skills/nautaz-browser/references/commands.md): every method with parameters, limits and examples
- [`references/mcp.md`](skills/nautaz-browser/references/mcp.md): MCP tools and client configuration
- [`references/cli-and-daemon.md`](skills/nautaz-browser/references/cli-and-daemon.md): sockets, headless, environment variables, profiles

## Platform status

| Platform | Status |
| --- | --- |
| Linux x86_64 | Verified with real Chromium: window, headless, packages (Ubuntu 22.04/24.04 containers; built for 20.04+, 20.04 smoke in CI) and signed updates. |
| Windows x86_64 | Supported since 0.5.0 (spec 034): window, `serve`, `--service`, `cli` and `mcp` with real Chromium; the release CI smoke-tests the packaged engine. Per-user installer and portable zip, unsigned. Manual checks: [`docs/probar-windows-macos.md`](docs/probar-windows-macos.md). |
| macOS Apple Silicon | Preview: the engine runs as a service (`serve`, `--service`) for `cli` and `mcp`, smoke-tested in the release CI; the desktop window still answers `UNSUPPORTED_PLATFORM`. `.dmg` with ad hoc signature, not notarized. |

Nautaz never passes `--no-sandbox` and never runs as root.

## Build from source

Requires stable Rust (edition 2024) and the native toolchain CEF needs. CEF is pinned to `=154.5.0` and downloaded by the build (`CEF_PATH` reuses a local copy); always build with `--locked`.

| Command | Result |
| --- | --- |
| `cargo build --locked --features window` | The window with no browser engine inside, the executable of the light base package (Linux x86_64). It opens without an engine: «Conectar mi agente», the settings and `serve` work, and what needs a page is disabled with its reason. Settings › «Motores web» reviews, installs, verifies, rolls back and removes Chromium from a signed local package, and offers a restart to start using it. |
| `cargo build --locked` | No browser engine and no window: `nautaz serve` starts and answers what needs no page (agent connections, QA profiles, output folders, `doctor`); opening a space returns `ENGINE_NOT_INSTALLED`. No simulated pages. On Linux x86_64, `nautaz engines install chromium` downloads Chromium and `--from <file.signed.json>` installs it from local files ([guide in Spanish](docs/release-linux.md)). |
| `cargo build --locked --features cef-engine` | Real engine: daemon, CLI, MCP, headless. |
| `cargo build --locked --features desktop` | Engine plus the desktop window. |
| `cargo build --locked --features desktop,recording` | Plus WebM/MP4 recording (static libvpx; H.264 uses the system `ffmpeg` at runtime, never bundled). This is the packaged set. |
| `cargo check --locked --features cef-check,desktop` | Types only; never evidence of runtime behavior. |

```bash
export LD_LIBRARY_PATH=$PWD/target/debug   # libcef.so lives next to the binary
./target/debug/nautaz                      # window (desktop build)
./target/debug/nautaz serve --headless     # daemon
```

## Testing

```bash
cargo test --locked                # neutral suite: protocol, runtime, interfaces, theme, update
cargo test --workspace --locked    # also nautaz-cef and nautaz-desktop (heavy)
```

End-to-end scripts in [`examples/`](examples/) run against real Chromium with `--service` (no window), for example `smoke.py`, `e2e_s1.py`, `e2e_s2.py`, `e2e_s3_linux.py` (headless), `e2e_s3_pdf.py`, `e2e_s3_expect.py` (headless), `e2e_s3_gherkin025.py` and `e2e_s3_gherkin031.py` (headless), `e2e_s3_canopy.py`, `e2e_s3_design_qa.py` (headless), `e2e_s3_cookies.py`, `e2e_s3_storage_import.py` (headless), `e2e_s3_recording019.py` (headless), `e2e_s3_network.py` (headless), `e2e_s3_session_ui.py` (window) and `e2e_s3_redesign.py`. The full list, required features and latest results are in [`AGENTS.md`](AGENTS.md).

## Documentation

| Document | Content |
| --- | --- |
| [`AGENTS.md`](AGENTS.md) | Code map, commands and verified state (Spanish) |
| [`specs/README.md`](specs/README.md) | Spec index: [004 Linux baseline](specs/done/004-plataformas-rendimiento-release.md) is complete; [048](specs/backlog/048-seguimiento-linux-release-y-benchmark.md) tracks desktop validation, signed update publication, and extended benchmarks |
| [`docs/release-linux.md`](docs/release-linux.md) | Build, packages, sandbox, SBOM, licenses, signed updates, branch and release flow |
| [`docs/release-windows-macos.md`](docs/release-windows-macos.md) | Windows (DLL + CEF bootstrap, NSIS, zip, cross build with cargo-xwin) and macOS (`.app`, `.dmg`) packages |
| [`docs/operacion-y-evidencia.md`](docs/operacion-y-evidencia.md) | Real operation, persistent driver, fixed defects and limits |
| [`docs/arquitectura/`](docs/arquitectura/) | Architecture diagnosis, target design and ADRs |
| [`docs/benchmarks-s2.md`](docs/benchmarks-s2.md), [`docs/benchmarks-s3-perf.md`](docs/benchmarks-s3-perf.md), [`docs/benchmarks-desktop-render.md`](docs/benchmarks-desktop-render.md) | Token cost, latency/CPU/RSS and window rendering measurements |
| [`docs/historial-readme.md`](docs/historial-readme.md) | Previous README with the per-slice verification log and protocol examples |
| [`website/`](website/) | Landing page for nautaz.dev (VitePress, EN/ES, Cloudflare Workers); build and local deploy in [`.agents/skills/nautaz-website/SKILL.md`](.agents/skills/nautaz-website/SKILL.md) |

Project documentation is written in Spanish; code and identifiers are in English.

## Brand

Nautaz follows the [brand manual v2.1](docs/manual-marca/nautaz-manual-marca.md): the **Paso** symbol (two shores and an open channel), Manrope typography and the Abisal, Canal, Sal and Arena palette. Visited pages always keep their own colors. Rules for contributors and agents: [`.agents/skills/nautaz-brand/SKILL.md`](.agents/skills/nautaz-brand/SKILL.md).

## License

Nautaz Browser is source-available under the [PolyForm Strict License 1.0.0](LICENSE): Copyright (c) 2026 Ing. Gustavo Gutiérrez. You may download and use it for noncommercial purposes; you may not distribute it or make changes or new works based on it. Commercial use needs a separate commercial license: open an issue in this repository to request one. The Nautaz name, symbol and logos are not licensed. See [`LICENSE`](LICENSE).

Third-party components keep their own licenses: credits in [`ATTRIBUTION.md`](ATTRIBUTION.md) and legal notices in [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md). Manrope is distributed under the [SIL OFL 1.1](docs/manual-marca/assets/OFL-Manrope.txt). Contributions are by invitation only: see [`CONTRIBUTING.md`](CONTRIBUTING.md).

Platforms: Linux x86_64 and Windows x86_64; macOS Apple Silicon as a preview that runs the engine as a service (spec 034).
