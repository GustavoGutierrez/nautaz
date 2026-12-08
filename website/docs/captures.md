---
title: Screenshots, PDF and video
description: Capture a space as a PNG (viewport, full page, element or clip), print the whole document to PDF with its print styles, and record a video with the agent's cursor and actions.
---

# Screenshots, PDF and video

Captures go to folders you choose (`artifacts setDirs`, Settings › Recordings and screenshots),
by default under `~/.local/share/nautaz/artifacts`. Agents should navigate with snapshots and
`find`; captures answer visual questions and leave a record.

## Screenshots

```bash
nautaz cli screenshot '{"space":"SP"}'                                   # the viewport
nautaz cli screenshot '{"space":"SP","mode":"fullPage"}'
nautaz cli screenshot '{"space":"SP","mode":"element","ref":"r12"}'
nautaz cli screenshot '{"space":"SP","mode":"clip","clip":{"x":0,"y":0,"width":320,"height":200},"cursor":true}'
```

The result has the `path` of the PNG. `fullPage` stitches scrolled tiles, so sticky headers may
repeat and lazy content may be missing. `cursor:true` draws the agent cursor; `hideOverlays`
hides Canopy marks. Captures are PNG only, up to 8192 px per side.

To capture the result of an action, read `status.frameGeneration` before acting and pass
`minGeneration` (the value + 1): an older frame answers `STALE_FRAME`. Over MCP,
`observe screenshot` with `inline:true` also returns the image itself.

## PDF

```bash
nautaz cli pdf '{"space":"SP"}'                                                  # A4, print styles
nautaz cli pdf '{"space":"SP","paper":"Letter","landscape":true,"margins":"none"}'
nautaz cli pdf '{"space":"SP","media":"screen","pageRanges":"1-2","headerFooter":true}'
```

`pdf` prints the whole document through Chromium's print pipeline, so the page's
`@media print` and `@page` rules apply; `media:"screen"` prints it as it looks on screen. The
result has the `path`, `pages`, `bytes` and `sha256`. Printing fires the page's
`beforeprint`/`afterprint` handlers, so it needs the lease when the space is claimed.

## Video

```bash
nautaz cli record '{"space":"SP","action":"start"}'
# … the agent works …
nautaz cli record '{"space":"SP","action":"stop"}'
nautaz cli record '{"space":"SP","action":"start","format":"mp4"}'
nautaz cli record '{"space":"SP","action":"start","codec":"h264"}'          # needs your system ffmpeg
```

- The video shows the agent's **cursor** gliding to each target, click ripples, drag paths,
  scroll arrows, touch marks and a caption for keys and typing. Text typed into a sensitive
  field or containing a secret is shown as `•••`. `cursor:false` and `actions:false` turn them
  off.
- Formats: WebM (VP8 by default, or VP9) and MP4 (VP9 built in, or H.264 through your system
  `ffmpeg`, `RECORDING_CODEC_UNAVAILABLE` without it).
- Recordings last 30 minutes by default and up to 2 hours (wall clock), 1 GiB by default.
  Pauses without activity are cut down (`idle:"keep"` keeps them), and `stop` records 2 more
  seconds so the last action is visible (`tailMs`).
- `stop` returns the `path`, the duration, counters and the `sha256`. Up to 2 recordings at a
  time, up to 1920 × 1080.
- The Linux packages include recording; the Windows build does not yet (`RECORDING_UNAVAILABLE`).

Combine `record` with Canopy [highlights and notes](/docs/canopy#grids-rulers-and-annotations)
for a guided walkthrough. Over MCP, recording is `inspect` with `action:"record"`.

## Disk usage

```bash
nautaz artifacts usage
nautaz artifacts prune --max-age-hours 24 --dry-run
```

Each kind of output has a quota (`QUOTA_EXCEEDED` when full). Nothing is deleted
automatically, and `prune` never deletes your visual baselines or your own files.
