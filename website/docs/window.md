---
title: The window
description: A tour of the Nautaz desktop window — the mosaic of spaces, the inspector tabs, Settings, the space menu, keyboard shortcuts and how to open it on a given monitor.
---

# The window

The window is where you watch your agents. Every space is a tile in a mosaic, and every command
an agent sends over the socket or MCP shows up there live. The window never changes a page's
viewport by itself: what you see is scaled to fit.

```bash
nautaz                          # open the window (it also serves the default socket)
nautaz --monitor HDMI-1-0       # open it on a monitor (X11), without stealing focus
nautaz --no-socket              # window only, no socket for agents
```

On Linux and Windows the window is available; on macOS only the service runs for now.

## The workspace

| Part | What it shows |
| --- | --- |
| Header | The Nautaz signature, the view controls and the gear that opens **Settings**. |
| Side list | Every space with its title; fold it with **Ctrl+B**. |
| Workspace bar | **Overview** or **Focus** (one space big, the others in a strip), the distribution of the mosaic and **Fit**. |
| Panel header | Favicon, title, the real TLS state of the page, a chip with the client that last acted, and badges such as «Simulated network» or a session chip. |
| Panel footer | RAM of the space, its viewport `W × H` and the zoom of the tile. |
| Status bar | Total RAM of the app. |

Double-click a panel header (or its maximize button) to focus a space; **Esc** goes back to the
overview. Focusing is the same as the `layout maximize` command, so agents and you share it.

## The inspector

**Ctrl+J** opens the inspector for the selected space, docked at the bottom:

| Tab | Use it to |
| --- | --- |
| Console | Read console messages, filtered by level. |
| Network | See requests with status, type and timing (URLs redacted like `resources`). |
| Activity | Follow every command answered and every page event, filtered by who sent it. |
| Details | The space's state: URL, phase, viewport, emulation, policies. |
| SEO | Head metadata, indexing and heuristic issues, read on demand. |
| Performance | Lab Core Web Vitals rated with the web.dev thresholds. |
| Accessibility | Run the [audit](/docs/review#audit-accessibility-and-layout) of the space, filter findings, highlight an element, propose a check, try simulations. |
| Compare | Read one component across a [responsive group](/docs/review#responsive-groups). |

## The space menu

The **…** button on each panel opens the space menu:

- **Session**: connect a session imported from your browser, or disconnect it
  ([Sessions](/docs/sessions)).
- **Canopy** layers: grid, page rulers, X-Ray and annotations ([Canopy](/docs/canopy)).
- **Manual control**: click and type in the page yourself, for example to sign in to a
  [QA profile](/docs/supervision#qa-profiles).
- **Close space**.

**Responsive group** in the workspace bar opens the same page in mobile, tablet and desktop
tiles at once.

## Settings

The gear opens **Settings**: a searchable list of sections on the left and the settings on the
right. **Esc** or a click outside closes it.

| Section | What you set |
| --- | --- |
| Appearance | Theme (system, light, dark) and language (English, Spanish). |
| Window | The monitor the window opens on and the distribution of the mosaic. |
| Viewports | The mobile, tablet and desktop presets of responsive groups. |
| Agents | Connect an agent, and pause, resume or revoke the clients that are connected. |
| QA profiles | Create named profiles, open a space on one, delete them. |
| Sessions | The default browser profile for cookie imports. |
| Recordings and screenshots | Output folders and the default recording format. |
| Data and files | Attachment (upload) limits and the folders for state files, HAR and traces. |
| Reports | Brands for the portable QA report: logos, colors, eyedropper, contrast check. |
| Keyboard shortcuts, About | The shortcut list, the version and credits. |

Settings are stored in `~/.config/nautaz` (`desktop.json`, `artifacts.json`, `viewports.json`…).
`NAUTAZ_THEME=light|dark` forces the theme for a session.

## Connect my agent

With no spaces open, the empty workspace offers **Connect my agent**, a three-step assistant
(choose the agent, configure, verify). It is also in Settings › Agents. See
[Connect your agent](/docs/connect).

## Keyboard shortcuts

| Keys | Action |
| --- | --- |
| Ctrl+J | Open or close the inspector |
| Ctrl+B | Fold the side list |
| Ctrl+Shift+F | Focus the selected space, or go back |
| Esc | Close Settings, or back to the overview |
| Ctrl+1 … Ctrl+6 | Inspector tabs |
| Alt+↑ / Alt+↓ | Previous or next space |

The keyboard never reaches the pages, unless you turn on **Manual control** for a space.

## Opening monitor

On X11, `--monitor` takes a connector name (`HDMI-1-0`, `DP-1`), `primary` or `cursor`; the
`NAUTAZ_MONITOR` variable and the choice saved in Settings work the same way, in that order.
`nautaz cli capabilities` lists the monitors in `window.monitors`. On Wayland the option is
ignored.
