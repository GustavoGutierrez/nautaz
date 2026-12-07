---
title: Installation
description: Install Nautaz Browser on Linux from the .deb, tar.gz or AppImage package, verify its SHA-256 checksum and start the window or the headless daemon.
---

# Installation

Nautaz is published on [GitHub Releases](https://github.com/GustavoGutierrez/nautaz/releases)
and on the [download section](/#download) of this site. The Linux packages are built in an
Ubuntu 20.04 container (glibc 2.31), so they run on Ubuntu 20.04 and newer.

## Pick a package

| Package | Use |
| --- | --- |
| `nautaz_<version>_amd64.deb` | Recommended on Ubuntu and Debian. Installs to `/opt/nautaz` with `/usr/bin/nautaz`, a menu entry and icons, and the Chromium sandbox helper. |
| `nautaz-<version>-linux-x86_64.tar.gz` | Extract anywhere and run `bin/nautaz`; no root needed. Required for the signed offline updates (`nautaz update`). |
| `nautaz-<version>-x86_64.AppImage` | One file for any distribution. Needs FUSE and unprivileged user namespaces; on Ubuntu 24.04 and newer prefer the `.deb`. |

## Verify the download

Every package has a `.sha256` file next to it. Download both into the same folder and check:

```bash
sha256sum -c nautaz_0.3.0_amd64.deb.sha256
# nautaz_0.3.0_amd64.deb: OK
```

The download section also shows each checksum, ready to copy.

## Install

::: code-group

```bash [.deb]
sudo apt install ./nautaz_0.3.0_amd64.deb
nautaz-healthcheck            # headless start, sandbox and a capture
```

```bash [tar.gz]
tar -xzf nautaz-0.3.0-linux-x86_64.tar.gz
cd nautaz-0.3.0-linux-x86_64
bin/nautaz-healthcheck
```

```bash [AppImage]
chmod +x nautaz-0.3.0-x86_64.AppImage
./nautaz-0.3.0-x86_64.AppImage healthcheck
```

:::

Replace `0.3.0` with the version you downloaded. The health check refuses to run as root, and so
does Nautaz: it never disables the Chromium sandbox.

## First launch: the window

Open **Nautaz Browser** from the applications menu, or run:

```bash
nautaz
```

The window opens ready for agents. It also serves the local socket, so any
`nautaz cli` or `nautaz mcp` you start afterwards drives the window you are watching.

## Without a window: the daemon

On a server, in CI or in a container, run the daemon instead. Without a display it starts
headless on its own; `--headless` forces it:

```bash
nautaz serve --headless &
nautaz cli capabilities        # "engine":"cef"
nautaz cli shutdown
```

## The socket

The window and the daemon listen on the same default endpoint:

```text
$XDG_RUNTIME_DIR/nautaz/nautaz.sock
```

The directory is private (0700) and the socket is 0600. `--socket PATH` picks another path for
`serve`, the window and every client (`cli`, `mcp`, `gherkin`). Only one process can own a
socket: if the window starts while a daemon owns it, the window opens without serving it.

Screenshots, PDFs and recordings go to `~/.local/share/nautaz/artifacts` unless
`NAUTAZ_ARTIFACTS` says otherwise; `nautaz cli capabilities` shows the folder in
`artifacts.dir`.

## Windows and macOS

The Windows installer and zip and the macOS `.dmg` are previews and cannot be used yet: they
install, but the browser engine does not start and answers `UNSUPPORTED_PLATFORM`, so there is no
window, space or page to drive. They are not signed either: Windows SmartScreen warns on install
and macOS Gatekeeper blocks the first launch. To use Nautaz today, use Linux.
