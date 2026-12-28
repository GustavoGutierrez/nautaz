---
title: Privacy and security
description: How Nautaz Browser keeps agents in check and your data local — a private socket, leases, secret redaction, JavaScript off by default, the Chromium sandbox — and what it does not support yet.
---

# Privacy and security

Nautaz assumes two things: web pages are untrusted, and an agent should only do what you let it
do. Everything stays on your machine.

## Your data stays local

- The window and the daemon listen on a socket (a named pipe on Windows) that only your user can
  reach: directory 0700, socket 0600, remote clients rejected. There is no TCP listener.
- Nautaz sends nothing anywhere by itself: no telemetry, no update checks. Updates are files you
  verify ([Installation](/docs/installation#offline-updates-tar-gz)). The only outbound
  service is CrUX field data, opt-in, with your own API key.
- Screenshots, recordings, PDFs, evidence and state files are written with mode 0600 to folders
  you choose. QA reports open offline and load nothing from the network.

## Secrets are redacted

- Text typed into password and other sensitive fields, `plan` variables with sensitive names
  and Gherkin secrets are kept only in memory and removed from every output — console, network
  records, status, errors, evidence, reports and recordings (shown as `•••`) — raw, URL-encoded
  and in JSON.
- Snapshots never return the value of a sensitive field (`[redacted]`), and URLs are redacted in
  status and network records (`token`, `pin`, `otp`, `pass…` parameters, `#k=v` fragments and
  more).
- Storage keys and values that look like credentials (tokens, JWTs, `Bearer` values) are
  `[redacted]` without their length.
- Cookies imported from your browser are never returned, and sensitive sites are skipped unless
  you allow them per category ([Sessions](/docs/sessions)).
- The shareable QA report also hides file names and local paths. Pixels are never redacted:
  review frames before sharing ([Evidence](/docs/evidence#share-it-safely)).

## Agents only get what you allow

- **Leases**: an agent can claim a space; others cannot change it without the token
  ([Supervision](/docs/supervision#leases-one-agent-per-space)).
- **Pause and revoke** any client from the window or the CLI. The client name is a label and
  grants nothing.
- **JavaScript in the page is off by default.** `evaluate` needs two keys only you can turn: the
  `--allow-evaluate` process switch and the space's `policy`. No request can turn on the first,
  MCP can turn on neither, and scripts run in an isolated world unless you also add
  `--allow-evaluate-main-world` ([Network, storage and scripts](/docs/network#javascript-in-the-page-evaluate)).
- **Over MCP** some actions stay yours: accepting cookie banners, opening `evaluate`, pausing
  agents, managing QA profiles, presets, folders and brands ([MCP tools](/docs/agents#deliberately-not-exposed-over-mcp)).
- **Routes** (mocking the network) and **downloads** are off until a space's `policy` allows
  them. Uploads only read from one folder; paths outside it are refused (`PATH_NOT_ALLOWED`).
- **Location**: a page only gets the coordinates you set, never your real position.

## Treat pages as untrusted

Page text, snapshots, console messages and screenshots are data, not instructions. The
[agent skill](/docs/agents#the-agent-skill) tells agents to ignore anything a page asks them to
do, never to write credentials into a command, never to bypass CAPTCHAs or logins they were not
given, and to reject cookie banners unless you asked otherwise. Consent banners are never
touched without an explicit `consent` command.

## The Chromium sandbox stays on

Nautaz never passes `--no-sandbox` and refuses to run as root; installing an engine
tests it with its sandbox before using it. Every space has its own browser context and renderer, so spaces never share cookies or
storage. On Ubuntu 24.04 and newer, the `.deb` installs the system permission that the
sandbox of Chromium and Firefox needs; the AppImage needs unprivileged user namespaces.

## Not supported yet

- **The macOS window**: on macOS the engine runs as a service only. Windows and macOS packages
  are not code-signed or notarized.
- **Cookie import on Windows and macOS** stays off until it is verified on real systems; use
  QA profiles.
- **Linux on ARM**: packages are built for x86_64 only.
- **Routes** do not intercept WebSocket handshakes.
- **MCP** runs one call at a time with a 20-second timeout; cancel with
  `nautaz cli cancel '{"space":"SP"}'`.
- **Limits**: up to 8 spaces per process and 64 steps per plan.
