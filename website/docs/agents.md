---
title: "Agents: MCP and skill"
description: Connect Nautaz Browser to an agent host as an MCP server with nautaz mcp, learn its five tools, and give agents the nautaz-browser skill.
---

# Agents: MCP and skill

## MCP server

`nautaz mcp` is an MCP server over stdio. It forwards every tool call to the window or daemon
that owns the socket, so start one of them first (`nautaz`, or `nautaz serve --headless`). It
never starts Chromium itself and never needs a display. It speaks MCP 2025-11-25 and 2026-07-28
in the same process.

### Add it to Claude Code

```bash
claude mcp add nautaz -- nautaz mcp
claude mcp list
```

With `-s project`, Claude Code writes the server into the project's `.mcp.json`.

### Any client that takes `mcpServers`

```json
{
  "mcpServers": {
    "nautaz": {
      "command": "nautaz",
      "args": ["mcp"]
    }
  }
}
```

Add `"--socket", "/path/to/nautaz.sock"` to `args` when the window or daemon uses a socket
other than the default one.

### The five tools

| Tool | What it does |
| --- | --- |
| `workspace` | Create, list and close spaces; read a space's status; `claim`/`release` a lease; maximize a tile in the window. |
| `observe` | Read a page: `snapshot`, `find`, `wait`, `status`, `text`, `html`, `meta`, `expect`, `screenshot` (with `inline:true` the image comes back in the result), `pdf`. Read-only. |
| `act` | Change a page: navigate, click, type, fill, press, select, hover, drag, scroll, touch, upload, dialogs, emulation, routes, storage. |
| `run` | Run several steps in one call (a plan), with `expect` steps to verify. |
| `inspect` | Diagnose: console, network resources, metrics, activity, memory, evidence, recordings, HAR and traces. |

Results are compact by default: snapshots list `ref`, `role` and `name` per node, and
`detail:"full"` returns the raw JSON. Each call has a 20-second client timeout; to stop a long
call, run `nautaz cli cancel '{"space":"SP"}'` from another terminal.

## The agent skill

The repository ships a skill that teaches an agent how to use Nautaz well:
[`skills/nautaz-browser`](https://github.com/GustavoGutierrez/nautaz/tree/main/skills/nautaz-browser).
It covers when to pick MCP, the CLI or Gherkin, the observe → act → verify loop, navigating
without screenshots, error recovery, a diagnosis recipe and the safety rules. Its references
document every command, the MCP tools, the CLI and daemon, Gherkin, testing, error codes and
recipes.

To use it, copy or link the `skills/nautaz-browser` folder into the skills folder your agent
reads (for Claude Code, `.claude/skills/` in a project or `~/.claude/skills/` for every
project).

## Watching your agent

When the window is open, MCP and the CLI drive it: every space your agent creates appears as
a tile, and the inspector shows its console, network requests and the commands it ran. The
**Activity** tab is the same log that `inspect` returns with `action:"activity"`.
