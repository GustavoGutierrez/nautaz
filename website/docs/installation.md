---
title: Installation
description: Install Nautaz Browser on Linux (.deb, tar.gz, AppImage), Windows (installer or zip) or macOS (.dmg, service only), verify the checksum and start the window or the headless daemon.
---

# Installation

Nautaz is published on [GitHub Releases](https://github.com/GustavoGutierrez/nautaz/releases)
and on the [download section](/#download) of this site. The Linux packages are built in an
Ubuntu 20.04 container (glibc 2.31), so they run on Ubuntu 20.04 and newer.

## Pick a package

| Package | Use |
| --- | --- |
| `nautaz_<version>_amd64.deb` | Recommended on Ubuntu and Debian. Installs to `/opt/nautaz` with `/usr/bin/nautaz`, a menu entry and icons. About 19 MB, without a browser: you [add it afterwards](#browser). |
| `nautaz-<version>-linux-x86_64.tar.gz` | Includes Chromium. Extract anywhere and run `bin/nautaz`; no root needed. `bin/nautaz update setup` turns it into an installation you can update from Nautaz. |
| `nautaz-base-<version>-linux-x86_64.tar.gz` | The light package: about 19 MB, without a browser, no root needed ([how](#light-package)). |
| `nautaz-<version>-x86_64.AppImage` | One file for any distribution, with Chromium. Needs FUSE and unprivileged user namespaces; on Ubuntu 24.04 and newer prefer the `.deb`. |

## Verify the download

Every package has a `.sha256` file next to it. Download both into the same folder and check:

```bash
sha256sum -c nautaz_0.12.0_amd64.deb.sha256
# nautaz_0.12.0_amd64.deb: OK
```

The download section also shows each checksum, ready to copy.

## Install

::: code-group

```bash [.deb]
sudo apt install ./nautaz_0.12.0_amd64.deb
nautaz engines install chromium   # the browser, once, without sudo; tested with a real page
```

```bash [tar.gz]
tar -xzf nautaz-0.12.0-linux-x86_64.tar.gz
cd nautaz-0.12.0-linux-x86_64
bin/nautaz-healthcheck            # headless start, sandbox and a capture
```

```bash [AppImage]
chmod +x nautaz-0.12.0-x86_64.AppImage
./nautaz-0.12.0-x86_64.AppImage healthcheck
```

:::

Replace `0.12.0` with the version you downloaded. Nautaz refuses to run as root, and it never
disables the Chromium sandbox.

## Add a browser {#browser}

The `.deb` and the light `tar.gz` have no browser inside, so you choose which one to download. Run
this once as your own user, without `sudo`:

```bash
nautaz engines install chromium     # recommended; about 207 MB, shows the size and asks first
nautaz engines install firefox      # optional; about 94 MB
```

You can also do it in the window, in **Settings › Web engines**. Until then Nautaz opens and shows
your projects, reports and settings, and anything that needs a page answers
`ENGINE_NOT_INSTALLED`. Each user of the computer installs their own. When you update, only the
parts that changed are downloaded again.

- **Chromium** is the recommended engine and supports everything.
- **Firefox** is for tests without a window: ask for it with `nautaz serve --engine firefox` or
  `nautaz gherkin --engine firefox`. It supports 12 commands (navigate, click, type, find, expect,
  screenshot…) and never receives credentials or cookies. It is downloaded from Mozilla, unmodified.

If you installed the `.deb` with `--no-install-recommends`, the command names the system libraries
that are missing.

Firefox is a trademark of the Mozilla Foundation in the U.S. and other countries; Nautaz is not
affiliated with Mozilla.

## Light tar.gz {#light-package}

The same Nautaz as the `.deb`, for Linux x86_64 and without root:

```bash
tar -xzf nautaz-base-0.12.0-linux-x86_64.tar.gz
nautaz-base-0.12.0-linux-x86_64/bin/nautaz update setup --yes   # installs ~/.local/bin/nautaz
~/.local/bin/nautaz engines install chromium
```

On Ubuntu 24.04 and newer use the `.deb`: the system restricts the Chromium sandbox outside
`/opt/nautaz`, and Nautaz never starts Chromium without it.

## First launch: the window

Open **Nautaz Browser** from the applications menu, or run:

```bash
nautaz
```

The window opens ready for agents. It also serves the local socket, so any
`nautaz cli` or `nautaz mcp` you start afterwards drives the window you are watching. A tour of
the window is in [The window](/docs/window).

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

## Windows

Run `Nautaz-<version>-Setup-x64.exe`. It is not signed, so SmartScreen
warns: choose "More info", then "Run anyway". It installs for the current user, without
administrator rights, in `%LOCALAPPDATA%\Programs\Nautaz`, with a "Nautaz Browser" entry in the
Start menu (the window). The portable zip is the same folder. From a terminal:

```powershell
$nz = "$env:LOCALAPPDATA\Programs\Nautaz\nautaz-cli.exe"
& $nz serve            # headless daemon; the window also serves the socket
& $nz cli capabilities # in another terminal
& $nz mcp              # MCP server for an agent
```

Settings live in `%APPDATA%\nautaz`, artifacts in `%LOCALAPPDATA%\nautaz\artifacts`. The default
endpoint is the named pipe `\\.\pipe\nautaz-<user>`, reachable only by your user.

## macOS (preview)

On Apple Silicon, drag `Nautaz.app` from the `.dmg` to Applications. It has an
ad hoc signature and is not notarized, so remove the quarantine once:
`xattr -dr com.apple.quarantine /Applications/Nautaz.app`. The engine runs as a service; the
desktop window is not enabled yet:

```bash
NZ=/Applications/Nautaz.app/Contents/MacOS/Nautaz
"$NZ" serve              # headless daemon
"$NZ" cli capabilities   # in another terminal
"$NZ" mcp                # MCP server for an agent
```

The desktop window answers `UNSUPPORTED_PLATFORM` on macOS for now.

## Updates

On Linux, the window and `nautaz serve` look for a new version when they start and once a day.
They only read a small signed file from nautaz.dev: **nothing is downloaded or installed until you
approve it**, with the button in the window or from a terminal. An agent cannot approve it.

```bash
nautaz update check             # exit code 100 if there is a new version
nautaz update install           # asks, downloads, verifies and switches
nautaz update rollback          # back to the previous version
nautaz update auto-check off    # stop looking for new versions
```

| How you installed it | To update |
| --- | --- |
| `.deb` | The button or `nautaz update install`, without `sudo`: it asks for your password only to replace the package. `rollback` prints the `apt` command to run. |
| AppImage | The button or `nautaz update install`. |
| `tar.gz`, full or light | Once: `bin/nautaz update setup`. After that, the button or `nautaz update install`. |

::: warning Updating the .deb from 0.11.0 or earlier
Those versions had Chromium inside and the new one does not. After updating, run
`nautaz engines install chromium` once for each user (on a server, add `--yes`), or press
"Install Chromium" in the window. Your settings and profiles are kept. In 0.11.0 the terminal
command is still `sudo nautaz update install`.
:::

A server that is already running keeps its version until you restart it. Versions before 0.11.0
have no updater: install 0.11.0 by hand once. On Windows and macOS, download the new version from
this site.

## Next steps

- [Quick start](/docs/quick-start): drive a page from the CLI.
- [Connect your agent](/docs/connect): set up Claude Code, Codex or Cursor in one command.
