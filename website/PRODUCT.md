# Product

<!-- impeccable:product-schema 1 -->

> Inferred from the owner's written brief and the repository (README.md, AGENTS.md,
> skills/nautaz-browser/SKILL.md, specs/README.md, docs/manual-marca/). No live interview was
> possible: the build ran as a delegated subagent. Every line below is either quoted product
> truth from the repository or marked "(inferred)".

## Platform

web

## Stack

VitePress 1.6 static site, served by Cloudflare Workers static assets at nautaz.dev
(pinned by the owner's brief, mirroring the owner's other site).

## Users

- Developers who run coding agents (Claude Code, other MCP hosts, scripts) and need those
  agents to drive a real browser: open pages, read them, act, assert, record evidence.
- Engineers writing end-to-end acceptance tests in Gherkin or JSON plans against real
  Chromium. (inferred: QA-minded developers are a secondary audience, from the Gherkin and
  `expect` features.)

## Product Purpose

Nautaz Browser is "the browser your agents can control": a Rust host that embeds Chromium
through CEF. One binary, `nautaz`, is the desktop window, the headless daemon, the CLI client,
the MCP server and the Gherkin runner. Agents drive isolated spaces over a local socket, CLI
or MCP; the human watches every page, request and command live in a compact desktop
workspace. Success for the landing page: a visitor understands this in one viewport and
downloads the Linux release or opens the repository.

## Positioning

- Real Chromium (CEF 154), no Electron, Tauri, Node, Playwright or separately installed
  Chrome.
- Agents act by stable refs bound to the element (survive unrelated mutations, cross iframes
  and shadow DOM), verify with `expect`, and never need screenshots to navigate.
- The human sees the agents' work live, tile by tile, in a native window.

## Operating Context

Linux desktop or headless server/CI; terminal sessions running coding agents; MCP hosts such
as Claude Code (`claude mcp add nautaz -- nautaz mcp`).

## Capabilities and Constraints

- Linux x86_64: verified with real Chromium (window, headless, packages .deb/tar.gz/AppImage,
  signed updates the user approves).
- Windows x86_64 and macOS Apple Silicon: packages are built in the release workflow but the
  browser engine reports `UNSUPPORTED_PLATFORM` (spec 034). Never imply they work.
- PolyForm Strict License 1.0.0: free for noncommercial use, no redistribution or derivative works; commercial use needs a separate license. Releases are published on GitHub; no price is
  stated anywhere in the repository, so the site states no price.

## Brand Commitments

Brand manual v2.1 (docs/manual-marca/): name "Nautaz Browser" (Browser is a descriptor),
symbol "Paso" with fixed geometry, Manrope, palette Abisal/Canal/Bruma/Sal/Tinta/Arena,
semantic light/dark roles, flat surfaces, Arena only as an accent, the logo is never a
button or status indicator. Tagline "Navega con propósito."; descriptor
"El navegador que tus agentes pueden controlar." / "The browser your agents can control."
Voice: concrete verbs, no "magic", no unmeasured numbers.

## Evidence on Hand

- Real product screenshots: docs/screenshots/*-en.png and *-es.png.
- Demo video by the owner: YouTube PEbXiorAS6w (2:05, uploaded 2026-11-15).
- Measured numbers in docs: `find` ~0.5–1.7 % of a full snapshot, `delta` ~2–6 %, MCP
  `interactiveOnly` action list 20–45 % of the DOM compact snapshot (docs/benchmarks-*.md).
- No testimonials, customers, logos, user counts or press exist. Do not fabricate them.

## Product Principles

1. Prove with the real product (screenshots, commands, video), never with invented claims.
2. Platform honesty: Linux today; Windows/macOS are previews.
3. Safety is a feature: page content is untrusted, secrets redacted, consent opt-in,
   `evaluate` off by default.
4. Agents first, humans watching: every capability has a structured command.

## Accessibility & Inclusion

WCAG 2.2 AA contrast (brand manual requires 4.5:1 text, 3:1 large/UI), visible focus,
targets ≥ 24 px, full `prefers-reduced-motion` support, English and Spanish.
