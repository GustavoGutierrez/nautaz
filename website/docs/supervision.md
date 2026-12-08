---
title: Supervision and QA profiles
description: See which agent acted on each space, pause or revoke a client, share spaces safely with leases, and keep a test sign-in across restarts with named QA profiles.
---

# Supervision and QA profiles

Several agents can share one Nautaz. You see who did what, you can stop any of them, and
leases keep two agents from fighting over the same space. QA profiles keep a test account
signed in without handing a password to an agent.

## Who is acting

Every request carries the name of the client that sent it: the MCP host's own name (for example
`claude-code` or `codex-mcp-client`) for `nautaz mcp`, `cli` for `nautaz cli`, and `gherkin`
for the runner. A CLI script can name itself:

```bash
NAUTAZ_CLIENT_NAME=nightly-check nautaz cli navigate '{"space":"SP","url":"https://example.com/"}'
```

Where you see it:

- **Panel header**: a chip with the client that last changed the space, shown with its mark and a short name (Claude Code, Codex, Cursor); the tooltip has the exact `clientInfo` and version. «Local client» means a
  client without identity; «You (window)» means you, through Manual control.
- **Activity** tab of the inspector, filtered by client.
- `activity` from the CLI, with `client`, `via` and `connection` on each entry and a `from`
  filter.

::: warning The name is a label, not a permission
Clients name themselves, so the name can be spoofed. It grants nothing. Leases (below) are the
only authority over a space.
:::

## Pause, resume or revoke a client

From Settings › Agents, or from the CLI:

```bash
nautaz cli connections '{}'                                              # list, with ids
nautaz cli connections '{"action":"pause","connection":"mcp-1a2b"}'
nautaz cli connections '{"action":"resume","connection":"mcp-1a2b"}'
nautaz cli connections '{"action":"revoke","connection":"mcp-1a2b"}'
```

| State | Effect |
| --- | --- |
| Paused | Every new change from that client is refused with `CONNECTION_PAUSED` before it reaches the page. Reads, `wait`, `cancel` and `space.release` still work. Only you resume it. |
| Revoked | Every new request is refused with `CONNECTION_REVOKED` until the client reconnects (a new MCP session is a new connection). |

A command that was already running when you paused finishes, or stops with `cancel`. The list
then says what it applied (`afterPause`: `full`, `partial` or `none`, and the steps done for a
plan); Settings shows, for example, «plan running at pause time · partly applied · steps: 3 of
5». Over MCP an agent can only list connections: it never pauses or revokes another agent.

## Leases: one agent per space

When several agents share a daemon, an agent claims a space:

```bash
nautaz cli space.claim '{"space":"SP","owner":"agent-a","ttlMs":60000}'
```

The answer holds the lease token, once. While the lease is active, every command that changes
that space must carry `"lease":"TOKEN"`; the others get `LEASE_REQUIRED`, `LEASE_MISMATCH` or
`LEASE_BUSY`. Reads need no lease. The token never appears in `status`, evidence or logs, and
the lease expires after `ttlMs` (up to 5 minutes). Over MCP, use `workspace` with
`action:"claim"` and `action:"release"`. `cancel` does not release a lease.

## QA profiles

A QA profile is a named browser profile with its own cookies and storage that survives
restarts. You sign in once by hand; later, any space opened on the profile is already signed in.
The agent never sees the password.

1. In the window, open Settings › **QA profiles**, create a profile (for example `qa-shop`) and
   choose **Open space**.
2. In the space menu (**…**), turn on **Manual control**, then sign in to the site yourself.
   **Esc** leaves manual control.
3. Close the space: the session is saved into the profile.
4. From now on, open a space on it:

```bash
nautaz cli space.create '{"profile":"qa-shop"}'
```

Over MCP the agent uses `workspace` `create` with `profile`, and `workspace profiles` to list
them. From the CLI you can also manage profiles directly:

```bash
nautaz cli profiles '{"action":"create","name":"qa-shop"}'
nautaz cli profiles '{}'
nautaz cli profiles '{"action":"delete","name":"qa-shop","confirm":true}'
```

- Names are lowercase letters, digits, `-` and `_` (up to 40 characters); up to 32 profiles.
- One profile is open in one space at a time, also across Nautaz processes (`PROFILE_BUSY`).
- The space works on a copy that is saved back when it closes (also on `shutdown`). Session
  cookies are kept for 30 days after the space closes.
- A space without `profile` stays ephemeral and never sees a profile's data.
- Creating and deleting profiles is yours: agents can list them and open spaces on them, nothing
  else.
- Profiles live in `~/.local/share/nautaz/qa-profiles` (`%LOCALAPPDATA%\nautaz\qa-profiles` on
  Windows), or `NAUTAZ_QA_PROFILES_DIR`.

QA profiles are the way to reuse a sign-in on Windows and macOS, where importing cookies from
an installed browser is not enabled yet ([Sessions](/docs/sessions)).
