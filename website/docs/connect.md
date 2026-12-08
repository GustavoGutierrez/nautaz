---
title: Connect your agent
description: Configure Claude Code, Codex, Cursor or any MCP client to launch nautaz mcp with nautaz connect or the «Connect my agent» assistant, and check the connection with nautaz doctor.
---

# Connect your agent

Your agent reaches Nautaz through `nautaz mcp`, an MCP server over stdio. `nautaz connect`
writes that entry into your agent's configuration, and `nautaz doctor` proves that it works.
Start the window (`nautaz`) or the daemon (`nautaz serve --headless &`) first: `nautaz mcp`
forwards every call to whichever one owns the socket.

## Quick path

```bash
nautaz connect list                       # detected clients, scopes and current state
nautaz connect claude-code --scope project --project .   # preview: plan + fingerprint, writes nothing
nautaz connect claude-code --scope project --project . --apply --expect <fingerprint>
nautaz doctor                             # executable, endpoint, MCP, isolated test space
```

Restart your agent so it reads the new configuration, then ask it to open a page. `nautaz
doctor` marks the client **agent connected** once the host has really called `nautaz mcp`.

## Clients

| Client | Scopes | Where the entry goes |
| --- | --- | --- |
| `claude-code` | `project`, `user` | Project: `.mcp.json` in the project folder. User: through `claude mcp add-json -s user`. |
| `codex` | `user` | Through `codex mcp add`. Project scope is `SCOPE_UNSUPPORTED`, with the manual alternative. |
| `cursor` | `user`, `project` | `~/.cursor/mcp.json` or `<project>/.cursor/mcp.json`. |
| `generic` | manual | Prints the command, arguments and JSON to paste into any MCP client. |

```bash
nautaz connect codex --apply                     # user scope
nautaz connect cursor --scope user --apply       # ~/.cursor/mcp.json
nautaz connect generic --manual                  # what to paste elsewhere
nautaz connect cursor --scope user --revert      # remove only the entry Nautaz wrote
```

Add `--json` to get one JSON object instead of text. Exit codes: 0 ok, 1 failed, 2 usage.

## What `connect` will and will not touch

- Only the `nautaz` entry is written. Every other server in the file stays byte for byte.
- The preview prints a plan and a **fingerprint**; `--apply --expect <fingerprint>` refuses with
  `CONFIG_CHANGED` if the file changed since you looked.
- A second `--apply` is `unchanged`.
- A `nautaz` entry that Nautaz did not write is a `CONFLICT` and stays as it is; invalid JSON is
  `CONFIG_INVALID`.
- `--revert` removes only the entry Nautaz wrote, and refuses one you edited by hand
  (`REVERT_CONFLICT`).
- Writes are atomic. Checked with Claude Code 2.1.339 and Codex 0.174.0.

## From the window: «Connect my agent»

Without a terminal, the window does the same in three steps. Open it from the empty workspace
or from Settings › Agents:

1. **Choose** the agent.
2. **Configure**: pick the scope (and the project folder, with the system folder chooser),
   review the change as a diff of the `nautaz` entry only (other servers are just counted), then
   **Apply**, **Copy** the manual alternative, or **Revert** a change it made.
3. **Verify**: the `doctor` stages run against the window's socket and show three levels —
   configured, server checked, agent connected.

It calls the same code as `nautaz connect`, so the entries and fingerprints are identical.
Closing the assistant writes nothing.

## Check the connection: `nautaz doctor`

```bash
nautaz doctor --json
nautaz doctor --client claude-code
nautaz doctor --no-isolated            # skip the test space
```

| Stage | Checks |
| --- | --- |
| `executable` | The `nautaz` binary the clients will launch. |
| `endpoint` | A running window or `serve` on the socket. |
| `mcp` | Starts `nautaz mcp`, completes the handshake, lists the five tools. |
| `isolated` | Opens a temporary space, loads a local test page, reads a marker and always closes the space. |

Per client it reports `configured`, `serverVerified` and `agentConnected`. Every failed stage
comes with a `code`, a `message` and the `action` to take. Exit 0 when every checked stage
passes, 1 otherwise.

## Manual configuration

Any client that takes `mcpServers` can launch Nautaz directly:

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

Add `"--socket", "/path/to/nautaz.sock"` to `args` when the window or daemon uses another
socket. With Claude Code you can also run `claude mcp add nautaz -- nautaz mcp`.

## Next step

[MCP tools and skill](/docs/agents): what your agent can do once it is connected.
