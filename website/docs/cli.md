---
title: CLI, daemon and spaces
description: How nautaz serve, the window and nautaz cli talk over the local socket, how to create, list and close spaces, cancel a running command, and which options and environment variables matter.
---

# CLI, daemon and spaces

Every client — `nautaz cli`, `nautaz mcp`, `nautaz gherkin` — sends JSON commands to one
process that owns the local socket: the window or the daemon. This page covers that plumbing.
For reading and acting on pages, see [Read and act on a page](/docs/pages).

## Start the daemon

```bash
nautaz serve --headless &          # or open the window: `nautaz`
nautaz cli capabilities            # "engine":"cef"; window.present:true when the window owns the socket
```

Clients retry the connection for up to 10 seconds while the daemon starts, so no `sleep` is
needed (`--connect-timeout SECS` or `NAUTAZ_CONNECT_TIMEOUT` changes it; `0` turns it off).

| Invocation | Purpose |
| --- | --- |
| `nautaz` | The window. It also serves the socket; `--no-socket` keeps it to itself. |
| `nautaz serve` | The daemon: spaces survive between client calls. `--headless` forces headless mode. |
| `nautaz cli METHOD ['PARAMS_JSON']` | One request per process; prints one JSON line. |
| `nautaz mcp` | MCP server over stdio ([MCP tools](/docs/agents)). |
| `nautaz gherkin FEATURE` | Gherkin runner ([Gherkin](/docs/gherkin)). |
| `nautaz connect`, `nautaz doctor` | Configure and check agents ([Connect your agent](/docs/connect)). |
| `nautaz artifacts usage\|prune` | Disk usage and retention of screenshots, recordings and evidence. |
| `nautaz update …` | New versions, installed only when you approve them ([updates](/docs/installation#updates)). |
| `nautaz engines …` | Install, check or remove Chromium in the [light package](/docs/installation#light-package). |

`cli`, `mcp` and `gherkin` never start Chromium and never need a display.

## One command, one JSON line

```bash
nautaz cli navigate '{"space":"SP","url":"https://example.com/"}'
```

```jsonc
{"id":"…","ok":true,"result":{"accepted":true,"requestedUrl":"https://example.com/"},"duration_ms":1.2}
{"id":"…","ok":false,"error":{"code":"STALE_REFERENCE","message":"…"},"duration_ms":0.4}
```

Exit codes of `nautaz cli`: **0** when `ok:true`, **1** when `ok:false`, **2** on usage or
transport errors (`SOCKET_CONNECT`, `SOCKET_IO`). The client waits 20 seconds for an answer; the
daemon keeps working after the client gives up, so keep each call short and group steps in a
[plan](/docs/pages#several-steps-in-one-call-plan).

## Spaces

A space is an isolated browser context with its own cookies, storage, renderer and viewport. A
process holds up to 8.

```bash
nautaz cli space.create '{}'                                          # 1280×800
nautaz cli space.create '{"viewport":{"width":390,"height":844}}'     # a phone-sized space
nautaz cli space.list
nautaz cli status '{"space":"SP"}'
nautaz cli viewport '{"space":"SP","viewport":{"width":1024,"height":700}}'
nautaz cli space.close '{"space":"SP"}'
nautaz cli shutdown                                                    # stop the daemon (or close the window)
```

`status` tells where the space is: `phase` (`loading`, `loaded`, `failed`, `crashed`), `url`,
`title`, `navigationId`, navigation events, a pending `dialog`, downloads, recording and memory.
URLs are redacted (`token`, `pin`, `otp`, `pass…` parameters and more).

## Cancel

`cancel` stops a running `wait`, `act`, `expect` or `plan` within about 0.1 s, from any process.
It is answered even while the window or daemon is busy:

```bash
nautaz cli cancel '{"space":"SP","reason":"user stop"}'   # one space
nautaz cli cancel '{}'                                     # every space
```

The interrupted command returns `CANCELLED` or `PLAN_CANCELLED` with `effectsMayHaveApplied`:
look at the page before going on. Cancelling does not release a lease.

## The socket

| Platform | Default endpoint |
| --- | --- |
| Linux | `$XDG_RUNTIME_DIR/nautaz/nautaz.sock` (directory 0700, socket 0600); without `XDG_RUNTIME_DIR`, `/run/user/<uid>/nautaz/nautaz.sock` when that folder is yours and 0700 |
| macOS | `$TMPDIR/nautaz-<user>/nautaz.sock` |
| Windows | `\\.\pipe\nautaz-<user>`, only your user, remote clients rejected |

`--socket PATH` picks another endpoint for `serve`, the window and every client. One process
owns a socket at a time: `SOCKET_BUSY` means another one already does (use it, or pick another
path); `SOCKET_STALE` means the file is left over from a killed process — remove it yourself.
There is no TCP listener.

## Profiles of the daemon

By default each process uses a temporary browser profile that is deleted on a clean shutdown.
`--profile DIR` (or `NAUTAZ_PROFILE`) keeps one between runs; a second process on the same
folder fails with `PROFILE_BUSY`. For a signed-in test account per space, prefer
[QA profiles](/docs/supervision#qa-profiles).

## Useful environment variables

| Variable | Effect |
| --- | --- |
| `NAUTAZ_HEADLESS` | `1` forces headless, `0` forces a display (auto by default: headless without `DISPLAY`). |
| `NAUTAZ_ARTIFACTS` | Base folder for screenshots, PDFs, evidence and recordings (default `~/.local/share/nautaz/artifacts`). |
| `NAUTAZ_SCREENSHOTS_DIR`, `NAUTAZ_RECORDINGS_DIR`, `NAUTAZ_PDF_DIR`, `NAUTAZ_EVIDENCE_DIR`, `NAUTAZ_BASELINES_DIR` | One folder per kind of output (also flags such as `--recordings-dir`, or `artifacts setDirs`). |
| `NAUTAZ_DOWNLOADS`, `NAUTAZ_UPLOADS` | Where downloads land and the only folder `upload` may read. |
| `NAUTAZ_QUOTA_ARTIFACTS_BYTES`, `…_RECORDINGS_BYTES`, `…_EVIDENCE_BYTES` | Disk quotas (`0` = no limit); a write over quota fails with `QUOTA_EXCEEDED`. |
| `NAUTAZ_LOG` | Log filter for stderr (default `warn`; for example `info`). stdout carries only JSON. |
| `NAUTAZ_CONNECT_TIMEOUT` | Client connection retry, in seconds. |
| `NAUTAZ_CLIENT_NAME` | The name `nautaz cli` shows in Activity. |
| `NAUTAZ_SECRET_<NAME>` | Secret values for Gherkin. |

## Output folders and retention

```bash
nautaz cli artifacts '{"action":"dirs"}'
nautaz cli artifacts '{"action":"setDirs","recordings":"/home/me/Videos/nautaz"}'
nautaz artifacts usage
nautaz artifacts prune --max-age-hours 24 --max-bytes 1073741824 --dry-run
```

Folders change at runtime, without a restart. Nothing is pruned automatically; `prune` only
deletes Nautaz's own files (never yours in a folder you chose) and never the visual baselines.
