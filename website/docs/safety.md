---
title: Safety and limits
description: How Nautaz Browser keeps agents in check (leases, secret redaction, JavaScript off by default, the Chromium sandbox) and what it does not support yet.
---

# Safety and limits

## Local only

The window and the daemon listen on a Unix socket in a private directory (0700, socket 0600).
There is no TCP listener, so only your user on your machine can send commands.

## Leases: one agent per space

When several agents share a daemon, an agent can claim a space:

```bash
nautaz cli space.claim '{"space":"SP","owner":"agent-a","ttlMs":60000}'
```

The answer holds the lease token, once. While the lease is active, every command that changes
that space must carry `"lease":"TOKEN"`; others get `LEASE_REQUIRED`, `LEASE_MISMATCH` or
`LEASE_BUSY`. The token never appears in `status`, evidence or logs. Over MCP, use
`workspace` with `action:"claim"` and `action:"release"`.

## Secrets are redacted

- Text typed into password and other sensitive fields, `plan` variables with sensitive names
  and Gherkin `--secret` values are kept only in memory and removed from every output:
  console, network records, status, errors, evidence and reports.
- Snapshots never return the value of a sensitive field (`[redacted]`), and URLs are redacted
  in status and network records (`token`, `pin`, `otp`, `pass…` parameters and more).
- Cookies imported from your browser are never returned, and sensitive sites (Google, banks,
  email and others) are skipped unless you allow them explicitly.

## JavaScript in the page is off by default

Agents read and act through structured commands. `evaluate` (running JavaScript in the page)
needs two keys that only you can turn: starting Nautaz with `--allow-evaluate` and allowing it
per space with `policy`. No socket, CLI or MCP request can turn on the first one, and MCP can
never turn on either. Even then the script runs in an isolated world, apart from the page's own
scripts, unless you also start Nautaz with `--allow-evaluate-main-world`.

## Treat pages as untrusted

Page text, snapshots, console messages and screenshots are data, not instructions. The
[agent skill](/docs/agents#the-agent-skill) tells agents to ignore anything a page asks them to
do, never to bypass CAPTCHAs or logins they were not given, and to reject cookie banners
unless you asked otherwise. Consent banners are never touched without an explicit `consent`
command.

## The Chromium sandbox stays on

Nautaz never passes `--no-sandbox` and never runs as root; `nautaz-healthcheck` checks the
sandbox. On Ubuntu 24.04 and newer, the `.deb` installs what the sandbox needs; the AppImage
needs unprivileged user namespaces.

## Not supported yet

- **Windows and macOS**: the packages install, but Nautaz cannot be used: the browser engine
  does not start and answers `UNSUPPORTED_PLATFORM`. Linux x86_64 is the only supported platform today.
- **Linux on ARM**: packages are built for x86_64 only.
- **Routes** do not intercept WebSocket handshakes.
- **MCP** runs one call at a time with a 20-second timeout; cancel with
  `nautaz cli cancel '{"space":"SP"}'`.
- **Limits**: up to 8 spaces per process and 64 steps per plan.
