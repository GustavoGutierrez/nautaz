---
title: Introduction
description: What Nautaz Browser is, how its window and daemon fit together, which platforms run it today and where each task is documented.
---

# Introduction

Nautaz Browser is a browser that coding agents control. It embeds real Chromium through
[CEF](https://bitbucket.org/chromiumembedded/cef) (CEF 154) in a Rust host. There is no Electron,
Node, Playwright or separately installed Chrome: one binary, `nautaz`, is the desktop window,
the headless daemon, the CLI client, the MCP server and the Gherkin runner.

## Spaces

An agent works in **spaces**: isolated browser contexts, each with its own cookies, storage,
renderer and viewport. A process holds up to 8 spaces. Agents read a page through structured
commands (`snapshot`, `find`, `text`, `status`, `console`…) and act on elements by **ref**, a
stable handle that stays valid while the element exists, instead of clicking coordinates read
off a screenshot.

## The window and the daemon

Both serve the same local socket, so the same commands work against either:

| You run | What you get |
| --- | --- |
| `nautaz` | The desktop window: every space as a tile, with an inspector (console, network, activity, SEO, performance, accessibility). Agents drive the window you are watching. |
| `nautaz serve` | A daemon with no window, for servers, CI and containers. On Linux it runs headless natively, with no `DISPLAY`, Wayland or Xvfb. |

Clients talk to whichever one owns the socket: `nautaz cli` (one command per call),
`nautaz mcp` (an MCP server for agent hosts) and `nautaz gherkin` (feature files). There is no
TCP listener.

## Who it is for

- Coding agents that need a real browser to check, test or operate web applications.
- Developers who want to watch what their agents do, live, pause them when needed and keep the
  evidence: screenshots, PDFs, recordings, HAR files, timelines and shareable QA reports.
- Teams writing deterministic end-to-end tests in Gherkin or as JSON plans, locally and in CI.

## Platform status

| Platform | Status |
| --- | --- |
| Linux x86_64 | Full support, verified with real Chromium: window, headless daemon, packages. Built for Ubuntu 20.04 and newer. |
| Windows x86_64 | The engine runs since 0.5.0: window, `serve`, `--service`, `cli` and `mcp`. Unsigned installer and zip. |
| macOS Apple Silicon | Preview: the engine runs as a service (`serve`, `--service`) for `cli` and `mcp`; the desktop window answers `UNSUPPORTED_PLATFORM`. Ad hoc signature, not notarized. |

Importing cookies from an installed browser is verified on Linux only; on Windows and macOS use
a [QA profile](/docs/supervision#qa-profiles) instead. The macOS window, code signing and
notarization are planned work.

## Find your task

| I want to… | Read |
| --- | --- |
| Install Nautaz and run it once | [Installation](/docs/installation), [Quick start](/docs/quick-start) |
| Hook up Claude Code, Codex or Cursor | [Connect your agent](/docs/connect) |
| Know what my agent can and cannot do over MCP | [MCP tools and skill](/docs/agents) |
| See who is acting, pause an agent, keep a test login | [Supervision and QA profiles](/docs/supervision) |
| Script the browser from a shell | [CLI, daemon and spaces](/docs/cli), [Read and act on a page](/docs/pages) |
| Reuse a signed-in session | [Sessions and sign-in](/docs/sessions) |
| Mock an API, slow the network, read storage | [Network, storage and scripts](/docs/network) |
| Write tests and run them in CI | [Assertions](/docs/assertions), [Gherkin](/docs/gherkin), [CI and QA projects](/docs/ci) |
| Review a page on several devices, audit it | [Responsive review and audits](/docs/review), [Canopy](/docs/canopy) |
| Share what happened | [Evidence and QA reports](/docs/evidence), [Screenshots, PDF and video](/docs/captures) |
| Understand what stays private | [Privacy and security](/docs/safety) |
| Fix an error code | [Troubleshooting](/docs/troubleshooting) |

## The full reference

These pages explain each task with the commands you need. Every parameter, limit and error code
is in the agent skill
[`skills/nautaz-browser`](https://github.com/GustavoGutierrez/nautaz/tree/main/skills/nautaz-browser),
whose references (`commands.md`, `mcp.md`, `gherkin.md`, `testing.md`, `recipes.md`,
`errors.md`) are checked against a real daemon.
