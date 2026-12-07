---
title: Introduction
description: What Nautaz Browser is, how its window and daemon fit together, who it is for, and which platforms run it today.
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
| `nautaz` | The desktop window: every space as a tile, with an inspector (console, network, activity, SEO, performance). Agents drive the window you are watching. |
| `nautaz serve` | A daemon with no window, for servers, CI and containers. On Linux it runs headless natively, with no `DISPLAY`, Wayland or Xvfb. |

Clients talk to whichever one owns the socket: `nautaz cli` (one command per call),
`nautaz mcp` (an MCP server for agent hosts) and `nautaz gherkin` (feature files). There is no
TCP listener.

## Who it is for

- Coding agents that need a real browser to check, test or operate web applications.
- Developers who want to watch what their agents do, live, and keep the evidence: screenshots,
  PDFs, recordings, HAR files and timelines.
- Teams writing deterministic end-to-end tests in Gherkin or as JSON plans.

## Platform status

| Platform | Status |
| --- | --- |
| Linux x86_64 | Supported. Verified with real Chromium: window, headless and packages. Built for Ubuntu 20.04 and newer. |
| Windows x86_64 | Preview, not usable yet. The installer and zip install, but the browser engine does not start (`UNSUPPORTED_PLATFORM`): no window, spaces or pages. `cli`, `mcp` and `gherkin` are clients of a Nautaz running on the same machine, so on their own they have nothing to connect to. |
| macOS Apple Silicon | Preview, not usable yet. The `.dmg` installs, but the browser engine does not start (`UNSUPPORTED_PLATFORM`). |

The real runtime, signing and notarization for Windows and macOS are planned work (spec 034).

## Next steps

- [Install Nautaz](/docs/installation) on Linux.
- [Quick start](/docs/quick-start): open a space and drive a page from the CLI.
- [Connect an agent](/docs/agents) over MCP.
