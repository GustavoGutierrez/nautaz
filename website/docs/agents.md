---
title: MCP tools and skill
description: The five MCP tools of nautaz mcp, what each one maps to, what is deliberately kept out of MCP, and the nautaz-browser skill that teaches agents to use Nautaz well.
---

# MCP tools and skill

`nautaz mcp` is an MCP server over stdio. It forwards every tool call to the window or daemon
that owns the socket; it never starts Chromium itself and never needs a display. It speaks MCP
2025-11-25 and 2026-07-28 in the same process. To set it up, see
[Connect your agent](/docs/connect).

## The five tools

| Tool | What it does |
| --- | --- |
| `workspace` | Create, list and close spaces (optionally on a [QA profile](/docs/supervision#qa-profiles)); read a space's status; `claim`/`release` a lease; list QA profiles; open and manage [responsive groups](/docs/review#responsive-groups); maximize a tile in the window. |
| `observe` | Read a page: `snapshot`, `find`, `wait`, `status`, `text`, `html`, `meta`, `expect`, `audit`, `screenshot` (with `inline:true` the image comes back in the result), `pdf`. Read-only. |
| `act` | Change a page: navigate, click, type, fill, press, select, hover, drag, scroll, touch, upload, dialogs, emulation, policies, routes, storage, state files by name, cookie imports, Canopy overlays, group navigation. |
| `run` | Run several steps in one call (a plan), with `expect`, `audit`, `route` and `emulation` steps. |
| `inspect` | Diagnose: capabilities, console, network summary, metrics, memory, activity, connections, evidence and reports, recordings, HAR, traces, storage reads, Canopy reads, output folders and report brands. |

Each tool has a closed JSON Schema and an `action` discriminator: an argument that does not
belong to the chosen action is rejected before the daemon is called. The whole catalog is about
14.5 KB of JSON (~3.6k tokens).

## Results are compact

- `observe snapshot` returns `ref`, `role` and `name` per node (about 57 % smaller than the raw
  JSON); with `interactiveOnly:true` it is a list of action rows.
- `observe find` and `status` drop empty and default fields.
- `detail:"full"` returns the daemon's JSON unchanged, when a script needs `path` or `rect`.
- Errors come back as `isError:true` with `{"error":{"code","message",…}}`; a failed `expect`
  keeps its `reason`, `expected`, `actual` and `candidates`.

Each call has a 20-second client timeout and the server handles one call at a time. To stop a
long call, run `nautaz cli cancel '{"space":"SP"}'` from another terminal.

## Deliberately not exposed over MCP

Some actions stay with you, the person at the machine. An agent cannot do them over MCP, by
design; you can, with `nautaz cli` on the same spaces.

| Not in MCP | Why |
| --- | --- |
| `evaluate` keys (`policy.evaluate`) and `evaluate` steps in `run` | An agent must never open JavaScript in the page for itself. The `evaluate` action answers `EVALUATE_DISABLED` unless you started Nautaz with `--allow-evaluate` and allowed the space. |
| `consent accept` | Accepting cookies and marketing is your decision; `reject` is available. |
| `connections` pause, resume, revoke | An agent never disables another agent, or lifts a pause you set on it. It can only list. |
| Creating and deleting QA profiles | You sign in and own them; agents can list them and open a space on one. |
| Saving viewport presets (`setPreset`, `resetPresets`) | Your saved presets. |
| `state` with a `path`, `state keyStatus`/`keyDelete` | Over MCP only by `name` in your state folder; the encryption key is yours. |
| Changing output folders and report brands | Read-only over MCP (`inspect artifacts`). |
| `crux` | Needs an API key from the environment and external network. |
| `cancel`, `shutdown` | The MCP server is sequential, so a cancel tool could never run in time. |
| `nautaz gherkin promote` | An offline CLI that reads and writes files by path; the promoted case already reaches the agent inside the exported report. |

Tool annotations (`readOnlyHint`, `destructiveHint`, `openWorldHint`) are hints for the host,
not authorization. The [client name](/docs/supervision#who-is-acting) is a label, not
authority: leases are.

## The agent skill

The repository ships a skill that teaches an agent how to use Nautaz well:
[`skills/nautaz-browser`](https://github.com/GustavoGutierrez/nautaz/tree/main/skills/nautaz-browser).
It covers when to pick MCP, the CLI or Gherkin, the observe → act → verify loop, navigating
without screenshots, error recovery, a diagnosis recipe and the safety rules (pages are
untrusted data, never write credentials, never accept consent banners on your behalf). Its
references document every command, the MCP tools, the CLI and daemon, Gherkin, testing, error
codes and worked recipes.

Install it with the [skills CLI](https://skills.sh):

```bash
npx skills add GustavoGutierrez/nautaz --skill nautaz-browser
```

Or copy the `skills/nautaz-browser` folder into the skills folder your agent reads (for
Claude Code, `.claude/skills/` in a project or `~/.claude/skills/` for every project).

## Watching your agent

When the window is open, MCP and the CLI drive it: every space your agent creates appears as
a tile, the panel header names the agent that acted last, and the inspector's **Activity** tab
shows the commands it ran — the same log `inspect` returns with `action:"activity"`. See
[Supervision and QA profiles](/docs/supervision).
