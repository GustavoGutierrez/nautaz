---
title: Troubleshooting
description: What the most common Nautaz error codes mean and what to do — connection and socket errors, stale refs, obscured targets, timeouts, leases, paused clients, evaluate and state files.
---

# Troubleshooting

Every failure is `{"ok":false,"error":{"code":"…","message":"…"}}`. The `code` is stable; the
message is for people. Never retry blindly, and treat a cancelled or timed-out change as
possibly applied: look at the page first.

## First checks

```bash
nautaz doctor                            # executable, endpoint, MCP, test space
nautaz cli capabilities                  # engine, display, window, folders, quotas
NAUTAZ_LOG=info nautaz serve --headless  # logs to stderr; stdout stays JSON
```

## Connection and startup

| Code | Meaning | What to do |
| --- | --- | --- |
| `SOCKET_CONNECT` | No window or daemon at that socket after 10 s. | Open the window or run `nautaz serve`; check `--socket`; raise `--connect-timeout`. If only your agent fails, run `nautaz doctor`: `ENDPOINT_ENV_DEPENDENT` means the host starts MCP servers with a scrubbed environment; run `nautaz connect` again, which then writes `--socket`. |
| Codex asks to approve every tool | `codex exec` needs approval for MCP tool calls. | Approve them, or set `default_tools_approval_mode` for the `nautaz` server in your Codex configuration. |
| `SOCKET_IO` | The call took more than the 20-second client timeout. | Split the work; the daemon may still be running it. |
| `SOCKET_BUSY` | Another live process owns the socket. | Use that process, or pick another `--socket`. |
| `SOCKET_STALE` | A socket file without a listener (a killed process). | Remove the file yourself, then start again. |
| `SOCKET_INSECURE_DIR`, `SOCKET_PATH_TOO_LONG` | The socket folder is not private, or the path is too long. | Use a 0700 folder with a short path. |
| `DISPLAY_REQUIRED` | Display mode without `DISPLAY`. | Use `--headless` or `serve`. |
| `PROFILE_BUSY` | A persistent profile or a QA profile is already open elsewhere. | Close that space or process, or use another profile. |
| `UNSUPPORTED_PLATFORM` | The window on macOS. | Use `serve` and the CLI or MCP. |
| `ENGINE_NOT_INSTALLED` | The `.deb` and the light `tar.gz` have no browser inside. | Run the command in the error, `nautaz engines install chromium`, without `sudo`. |
| `ENGINE_SANDBOX_UNAVAILABLE` | The system does not let Chromium create its sandbox. | On Ubuntu 24.04 and newer, use the `.deb`. |
| `ENGINE_UNAVAILABLE` | A build without the browser engine. | Install a release package, or build with `--features cef-engine`. |

## Finding and acting on elements

| Code | Meaning | What to do |
| --- | --- | --- |
| `STALE_REFERENCE` | The element is gone, was replaced, or the page navigated. Nothing was sent. | Take a new snapshot and use its refs. |
| `TARGET_OBSCURED` | Something covers the element (`obscuredBy`). Nothing was sent. | Close the overlay or dialog, or reject the cookie banner, then retry. |
| `OUT_OF_VIEWPORT`, `NO_TARGET` | A point outside the viewport, or over nothing actionable. | Act by ref (it scrolls into view) or `scrollTo` first. |
| `NO_FOCUS` | `type` or `fill` with no editable field focused. | Pass the field's `ref`. |
| `ELEMENT_NOT_FOUND`, `AMBIGUOUS_ELEMENT` | A locator matched nothing, or several elements. | Use a `near` name or a candidate ref; tighten the locator. |
| `DIALOG_OPEN` | A JavaScript dialog blocks the page. | Read `status.dialog`, then `dialog` accept or dismiss. |
| `USE_PRESS` | A control character in `type`/`fill` text. | Send `press` `Enter` or `Tab` instead. |
| `RENDERER_CRASHED` | The page's renderer died. | `navigate` or `reload` to recover. |

## Waits, assertions and plans

| Code | Meaning | What to do |
| --- | --- | --- |
| `WAIT_TIMEOUT` | The condition was not met in time. | Look at the real state (`status`, snapshot) before raising the timeout. |
| `EXPECT_FAILED` | An assertion failed (`reason`, `expected`, `actual`, `candidates`). | `ambiguous`: tighten the locator. `noMatch`: pick a candidate. |
| `EXPECT_BASELINE_MISSING` | No baseline for a visual comparison. | Create it once with `updateBaseline:true`. |
| `PLAN_TIMEOUT`, `PLAN_CANCELLED` | The plan ran out of time or was cancelled. | Read `steps` and `stoppedAt`; effects may have applied. |
| `PLAN_VARIABLE_MISSING` | A `${name}` without a value. | Add it to `variables`. |
| `CANCELLED` | Someone sent `cancel`. | Look at the page before going on. |

## Leases and supervision

| Code | Meaning | What to do |
| --- | --- | --- |
| `LEASE_REQUIRED`, `LEASE_MISMATCH` | The space is claimed; no token, or the wrong one. | Send your own lease token. |
| `LEASE_BUSY` | Another owner holds the lease. | Use another space, or wait for it to expire. |
| `CONNECTION_PAUSED` | You paused this client: nothing was applied. | Resume it from Settings › Agents or `connections resume`. |
| `CONNECTION_REVOKED` | You revoked this client. | Reconnect the agent (a new MCP session). |
| `SPACE_LIMIT` | A group would exceed 8 spaces (`fits`, `closeToFit`). | Close spaces or use fewer presets. |

## Policies, sessions and scripts

| Code | Meaning | What to do |
| --- | --- | --- |
| `POLICY_DENY` | Routes, downloads, state or `evaluate` are off for this space. | Allow them with `policy`, if you want them. |
| `EVALUATE_DISABLED` | Nautaz was not started with `--allow-evaluate`. | Use `find`, `text`, `html` or `storage` instead, or restart with the switch. |
| `STATE_SPACE_NOT_FRESH`, `STORAGE_SPACE_NOT_FRESH` | The space already navigated. | Create a new space and load or import before navigating. |
| `STATE_KEY_UNAVAILABLE` | An encrypted state file without its key (no Secret Service, another machine). | Use a plain state file there. |
| `COOKIE_UNSUPPORTED_PLATFORM` | Cookie import on Windows or macOS. | Use a QA profile. |
| `COOKIE_KEYRING_UNAVAILABLE` | The Secret Service is locked or missing. | Unlock your keyring and retry. |
| `UPLOAD_TOO_LARGE`, `PATH_NOT_ALLOWED` | A file over the limit, or outside the uploads folder. | Check `artifacts uploadLimits` and the uploads folder. |
| `QUOTA_EXCEEDED` | An output folder is over its quota. | `nautaz artifacts prune`, or raise the quota. |
| `RECORDING_CODEC_UNAVAILABLE` | H.264 without a usable `ffmpeg`. | Install `ffmpeg`, or record WebM or MP4 VP9. |

## Gherkin

| Exit | Look at |
| --- | --- |
| 1 | The failing step's line and code; `UNKNOWN_STEP` comes with suggestions (`nautaz gherkin suggest`). |
| 2 | The file, an option or `PROJECT_INVALID` naming the field. |
| 3 | The daemon: is it running on that `--socket`? |
| 4 | A slow page: raise `--step-timeout`, or wait for a better condition. |

Every code, with its details, is listed in
[`references/errors.md`](https://github.com/GustavoGutierrez/nautaz/blob/main/skills/nautaz-browser/references/errors.md).
