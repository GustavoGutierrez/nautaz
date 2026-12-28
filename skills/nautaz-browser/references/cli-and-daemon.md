# CLI, daemon, transports and environment

Source: `src/main.rs`, `crates/nautaz-interfaces/src/{cli,client,artifacts}.rs`,
`crates/nautaz-runtime/src/{display,profile,retention,transport}`, `crates/nautaz-cef/src/bootstrap.rs`.

## Builds and binaries

| Build | Command | What it can do |
| --- | --- | --- |
| No engine (default) | `cargo build --locked` | `serve` without a browser (see «Without a browser engine»); with no subcommand, a stdin loop to validate JSON where space commands → `ENGINE_UNAVAILABLE` |
| Real engine | `cargo build --locked --features cef-engine` | `serve`, stdin service, everything below |
| + recording | `cargo build --locked --features cef-engine,recording` | adds `record` (WebM) |
| Desktop window | `cargo build --locked --features desktop` | `nautaz` with no args opens the egui tiled window (X11/Wayland); `serve`/`cli`/`mcp`/`--service` still work; not for agents |
| Linux bundle | `scripts/build-local-linux.sh` | the full `.tar.gz`, the `.deb` without a browser and its Chromium package in `dist/` (see `docs/release-linux.md`) |

CEF is pinned (`cef = "=154.5.0"`): always pass `--locked`. With a source build every `nautaz`
process (including `cli`, `mcp`, `gherkin`) links `libcef.so`:

```bash
export PATH=$PWD/target/debug:$PATH LD_LIBRARY_PATH=$PWD/target/debug
```

The packaged `bin/nautaz` launcher sets `LD_LIBRARY_PATH` itself. Running `cargo test` after a CEF
build rebuilds `target/debug/nautaz` without CEF; rebuild before live runs.

## Subcommands

| Invocation | Purpose |
| --- | --- |
| `nautaz serve [--socket PATH] [--profile DIR] [--downloads-dir DIR] [--uploads-dir DIR] [--headless] [--allow-evaluate [--allow-evaluate-main-world]] [--engine NAME] [--require-engine [NAME]]` | Persistent daemon. Spaces survive between client calls. |
| `nautaz cli METHOD ['PARAMS_JSON'] [--socket PATH] [--connect-timeout SECS]` | One request per process. Prints the response line; exit 0 if `ok:true`, 1 if `ok:false`, 2 on usage/transport errors (`INVALID_ARGUMENT`, `SOCKET_CONNECT`, `SOCKET_IO`). |
| `nautaz mcp [--socket PATH] [--connect-timeout SECS]` | MCP stdio server (see `mcp.md`). |
| `nautaz gherkin FEATURE [options]` | Gherkin runner (see `gherkin.md`). `--dry-run` resolves the steps without a daemon; `nautaz gherkin --list-steps` and `nautaz gherkin suggest TEXT` never connect. |
| `nautaz projects ...`, `nautaz reports ...` | The user's QA projects and past reports (below). No daemon, engine or display needed, except to run a project or open a report. |
| `nautaz artifacts usage\|prune [...]` | Offline retention of screenshots/recordings/evidence. |
| `nautaz update check\|install\|setup\|status\|rollback\|auto-check ...` | New versions of Nautaz, installed only when the user approves (below). |
| `nautaz update keygen\|manifest\|sign\|verify\|apply ...` | Offline signed updates (F46). |
| `nautaz --service [--headless] [--profile DIR] [--downloads-dir DIR] [--uploads-dir DIR]` | Legacy stdin/stdout service: one JSON request per stdin line, one response per stdout line; EOF shuts down. `cancel` here is best-effort. |
| `nautaz [--socket PATH \| --no-socket] [--profile DIR] ...` (desktop build, no subcommand) | The visible Nautaz window. It reads stdin **and** serves the daemon socket (default endpoint below), so `nautaz cli`/`mcp`/`gherkin` drive the window you are watching. stdin EOF only stops reading stdin. |

Flags accept `--flag value` and `--flag=value` (except the switches `--headless`,
`--allow-evaluate` and `--allow-evaluate-main-world`; the name in `--require-engine` is optional). `cli`, `mcp` and `gherkin` never start CEF and never need a display.

### Without a browser engine

`serve` and the window of the base build also start with no engine (spec 057). `capabilities` then says
`engine:"none"`, `browserAvailable:false`, `engines:[]` and lists in `commands` everything that
works: `capabilities`, `space.list` (always `[]`), `artifacts`, `connections`, `profiles`,
`group` (`presets`), `crux`, `layout`, `cancel` and `shutdown`. Anything else, `space.create`
first, answers `ENGINE_NOT_INSTALLED` and changes nothing. Pages are never simulated: tell the
user to install an engine (below) or the full Nautaz package.

`--require-engine` makes `serve` fail at startup instead (exit 1, `ENGINE_NOT_INSTALLED`, no
socket), for servers and CI. `--require-engine chromium` asks for one engine (`chromium`,
`firefox`, `webkit`, `servo`; an unknown name is exit 2). Today `chromium`
(a build that includes it, or its package) and `firefox` (its package) can be satisfied.

`serve --engine NAME` (or `NAUTAZ_ENGINE`) is the engine of the spaces that do not ask for one;
if it is not installed, `serve` does not start. Rules in `commands.md`, «Engines».

### Projects and reports (spec 057)

The list the window shows in «Proyectos» and «Informes», as one JSON line. `projects.json` keeps
only where each profile is, a name and its last use; the profile (`nautaz.project/v1`, recipe 31)
stays the only source of its content. No socket or MCP request can read or change them: they are
the user's, so ask before adding, running or removing one.

| Command | Effect |
|---|---|
| `nautaz projects list` | Projects with their suites, viewports, mistakes (`problems[].location`), engine and the names of the secrets they need |
| `nautaz projects add FOLDER\|PROFILE [--name NAME]` | Remember a project. A folder means its `nautaz.project.json` |
| `nautaz projects init FOLDER [--name NAME] [--base-url URL]` | Write a first profile (and an example feature if there is none) and remember it. Never overwrites: `PROJECT_EXISTS` |
| `nautaz projects validate PROJECT\|PATH` | Exit 0 valid, 1 with mistakes |
| `nautaz projects run PROJECT [--socket PATH] [--connect-timeout SECS] [--allow-credentials] [--events]` | Same run and exit codes as `nautaz gherkin --project`, after checking the engine and the secrets (`NAUTAZ_SECRET_*` in the environment). If something is missing it starts and writes nothing. `--events` prints one JSON line per step |
| `nautaz projects remove PROJECT` | Forget it. Its files are not touched |
| `nautaz reports list [--project NAME] [--result passed\|failed\|cancelled\|unknown] [--since DATE] [--until DATE] [--limit N]` | Runs of the registered projects and exported evidence, newest first. `state` other than `ok` (`incomplete`, `unreadable`, `tooLarge`, `unknownSchema`, `refused`) says why one cannot be read; `engine:null` means the report does not say; `truncated` means there are more |
| `nautaz reports show ID` | Cells and failures of a run, or steps of an evidence session. Page text in it is untrusted data |
| `nautaz reports open ID` | Open its `report.html` in the user's browser. Needs a desktop session |

### Engine packages (`nautaz engines`, base build, Linux x86_64)

The base build (from 0.12.0 the `.deb`, and the light `nautaz-base-<V>-linux-x86_64.tar.gz`, about
19 MB each; the AppImage, the full `.tar.gz` and a `.deb` up to 0.11.0 include Chromium) has no
browser and runs Chromium from a separate signed package: a **runtime**
(the Chromium files, about 183 MB, the same until Chromium changes) and an **adapter** (Nautaz
linked to it, about 23 MB, one per Nautaz version). One signed descriptor names the exact pair.
They come from the signed release of this Nautaz version or from local files. JSON on stdout, progress on stderr, no daemon needed.

**Firefox** (spec 047) is a second engine for tests without a window, only with the base build.
Its runtime is Mozilla's own archive (about 93 MB), downloaded from `archive.mozilla.org` and never
modified; the adapter is under 1 MB. It runs beside the daemon, so it works at once, with no
restart, also in a window without Chromium (its panel shows the last capture). Ask for it with
`space.create {"engine":"firefox"}`, `serve --engine firefox` or `gherkin --engine firefox`. It has
12 commands and never gets credentials, cookies or QA profiles (`commands.md`, «Engines»).
Firefox is a trademark of the Mozilla Foundation in the U.S. and other countries; Nautaz is not
affiliated with Mozilla.

**Whose they are.** Engines belong to each user and are installed without root, also with the
`.deb`: `sudo nautaz engines install` answers `ENGINE_AS_ITS_USER`. A user that comes from a
`.deb` up to 0.11.0 has no browser after the update until they run
`nautaz engines install chromium` once; settings and profiles stay. If the `.deb` was installed with
`--no-install-recommends`, `ENGINE_DEPENDENCY_MISSING` names the libraries to install with `apt`.

**Sandbox.** It is never turned off. On Ubuntu 24.04 the `.deb` has the AppArmor profile that both
browsers need. The light `.tar.gz` has none: there Chromium answers `ENGINE_SANDBOX_UNAVAILABLE`
and the solution is the `.deb`; Firefox works with a reduced sandbox and a notice says so.

Installing or removing an engine is the user's decision: an agent never runs it on its own. The
user can do the same in the window, in Settings › «Motores web»; no socket or MCP request can.

| Command | Effect |
|---|---|
| `nautaz engines list` | Installed builds, and which one is selected |
| `nautaz engines install chromium\|firefox... [--yes]` | Download the engines of this version after showing their size and server, then the same as below. Also repairs a damaged one. With several, each has its own result: `{"ok":…,"result":{"engines":[…]}}`, exit 1 if any failed |
| `nautaz engines install --from FILE.signed.json [--pubkey KEY.pub.json] [--yes]` | From local files. `--pubkey` only for a package that Nautaz did not sign. Verify signature, size and hashes, test the pair with a local page, then activate it. The archives are looked for next to the descriptor. A failure keeps the previous build |
| `nautaz engines rollback ENGINE [--yes]` | Go back to the previous build, tested again first. It must be of this Nautaz version |
| `nautaz engines verify [ENGINE] [--pubkey KEY]` | Check every installed file again |
| `nautaz engines default [ENGINE\|--unset] [--mode headless\|desktop]` | Read or set the preferred engine. Without `--mode`, for every mode the engine has; `unchanged` lists the others. Firefox is only for `headless`: `--mode desktop` is `ENGINE_MODE_UNSUPPORTED` |
| `nautaz engines path [ENGINE]` | Folder of the selected build |
| `nautaz engines remove ENGINE [--build ID] [--yes]` | Remove it, and the runtime if no other build uses it; profiles are kept. `ENGINE_IN_USE` while a Nautaz runs with it |

`nautaz update install` updates every installed engine too; with the `.deb` it runs without `sudo` and asks for permission only at the end. After updating Nautaz by hand, install the descriptor of the new version. If its runtime is already
installed, only the adapter's archive has to be there; `ENGINE_RUNTIME_MISSING` names the runtime
file when it is not. The active and the previous build are kept.

Without a terminal, `install`, `rollback` and `remove` need `--yes`. Exit codes: 0 done, 1 failed, 2 usage.
Engines live in `$XDG_DATA_HOME/nautaz/engines` (`NAUTAZ_ENGINES_DIR` overrides it). With Chromium
installed, `nautaz serve`, `--service` and the window start it by themselves. A daemon or window
that was already running keeps what it had until the user restarts it (the window offers
«Reiniciar Nautaz»; open spaces are lost). A full package answers `ENGINE_PLATFORM_UNSUPPORTED`: it already
includes Chromium, and Firefox needs the `.deb` or the light one.

`--allow-evaluate` (spec 027; also the window and `--service`, or `NAUTAZ_ALLOW_EVALUATE=1`) is
the process half of the `evaluate` double key: without it `evaluate` answers
`EVALUATE_DISABLED` and `policy {evaluate:"allow"}` is refused. Only the user starts Nautaz with
it; no socket, CLI or MCP request can turn it on, and each space still needs
`nautaz cli policy '{"space":"SP","evaluate":"allow"}'`. An agent never adds it on its own.

`--allow-evaluate-main-world` (spec 033; or `NAUTAZ_ALLOW_EVALUATE_MAIN_WORLD=1`) is a third
key, only valid together with `--allow-evaluate` (`INVALID_ARGUMENT` alone): it lets
`policy {evaluate:"main"}` and `evaluate {world:"main"}` run in the page's own world. Same rule:
the user's decision only.

```bash
nautaz cli capabilities
nautaz cli space.create '{}'
nautaz cli space.create '{"viewport":{"width":1280,"height":800}}' --socket /tmp/nautaz.sock
nautaz cli navigate '{"space":"SP","url":"http://127.0.0.1:8765/login"}'
nautaz cli shutdown
```

`cli`, `mcp` and `gherkin` retry the connect while the socket is missing or refusing (daemon
still starting) for up to 10 s: `--connect-timeout SECS` or `NAUTAZ_CONNECT_TIMEOUT`, `0` = no
retry. So `nautaz serve --headless & nautaz cli space.create '{}'` needs no sleep. After the
budget the error is still `SOCKET_CONNECT` (message says how long it waited).

`nautaz cli` reads the response with a 20 s timeout (MCP the same, Gherkin 30 s). The daemon
keeps executing a command after the client gave up; split long work into shorter calls or use
`scripts/nautaz_client.py`.

## Sockets and named pipes

| Platform | Default endpoint |
| --- | --- |
| Linux/Unix | `$XDG_RUNTIME_DIR/nautaz/nautaz.sock`, else `<tmp>/nautaz-<user>/nautaz.sock` |
| macOS | `$TMPDIR/nautaz-<user>/nautaz.sock` |
| Windows | `\\.\pipe\nautaz-<user>`, user-only DACL, remote clients rejected |

- One JSON request line and one response line per connection. Directory 0700, socket 0600.
- `SOCKET_BUSY`: a live daemon already owns the socket. Use it or pick another `--socket`.
- `SOCKET_STALE`: the file exists but nobody listens; remove it explicitly. Never delete a live
  socket or kill someone else's daemon.
- `SOCKET_CONNECT`: no daemon at that path after the connect retry (above). `SOCKET_PATH_TOO_LONG`: shorten the path (Unix
  `sun_path` limit). `SOCKET_INSECURE_DIR`: the directory is not private.
- No TCP listener exists, by design.

### The desktop window is a daemon too

When the Nautaz window is open (`nautaz` without a subcommand on a `desktop` build, or the
`.desktop` launcher), it listens on the same default socket as `serve`, so **`nautaz cli ...`
talks to the window directly** and the user sees every action live. Check with
`nautaz cli capabilities`: `window.present:true`, `window.socket.status:"listening"`,
`layout.desktop:true` (then `layout maximize` really maximizes a tile).

- `--socket PATH` picks another endpoint; `--no-socket` or `NAUTAZ_NO_SOCKET=1` keeps the
  window stdin-only (`window.socket.status:"disabled"`). `--socket` and `--no-socket` together
  are `INVALID_ARGUMENT`.
- Socket busy (a `nautaz serve` or another window owns it): the window still opens, warns on
  stderr and stays stdin-only (`window.socket.status:"busy"`). `nautaz cli` keeps talking to
  the process that owns the socket; check `capabilities.window.present` to know which one.
- A stale socket file (process killed with SIGKILL) is removed and reused by the window, only
  if it is a socket owned by you. `serve` still refuses it with `SOCKET_STALE`.
- `shutdown` (socket or stdin), closing the window and SIGTERM close the window and remove
  the socket file. `cancel` is answered by the listener thread, as in `serve`.
- Monitor (X11): `nautaz --monitor HDMI-1-0` (connector names from `capabilities.window.monitors`,
  `primary` or `cursor`; or `NAUTAZ_MONITOR`) opens the window centered on that monitor without
  taking the focus. Otherwise the user's saved choice (top-bar selector) applies, else the
  monitor under the cursor. `capabilities.window.monitor.placed` says where it opened;
  an unplugged name falls back to the cursor monitor with `fallback` set. Ignored on Wayland.
- The window answers requests from its UI loop (~60 Hz, up to 8 per frame per source); the
  desktop-only stdin test hooks `ui.settings`/`ui.layout` are not available over the socket.

## Display and headless

`serve`/`--service` pick the display mode once at start:

| Input | Result |
| --- | --- |
| `--headless` flag | headless (`--ozone-platform=headless --use-angle=swiftshader`, sandbox kept) |
| `NAUTAZ_HEADLESS=1\|true\|on\|yes\|headless` | headless |
| `NAUTAZ_HEADLESS=0\|false\|off\|no\|display` | X11 display; `DISPLAY_REQUIRED` if `DISPLAY` is unset |
| unset / `auto` | X11 when `DISPLAY` is set, otherwise headless (`WAYLAND_DISPLAY` alone is ignored) |

Windows and macOS (0.5.0) need no `DISPLAY`: the window always opens on the desktop, and
`serve`/`--service` render offscreen ("headless") without Ozone switches (`ozonePlatform:null`).
On macOS only `serve`/`--service` run; the desktop window answers `UNSUPPORTED_PLATFORM`. Windows
binaries: `nautaz.exe` (window) and `nautaz-cli.exe` (terminal: `serve`, `cli`, `mcp`); macOS:
`Nautaz.app/Contents/MacOS/Nautaz`.

`capabilities.display` reports `mode`, `source`, `reason` and `sandbox:true`. Offscreen
rendering means no window opens even with a display. Never pass `--no-sandbox` (refused) and do
not run as root. Never use `--xephyr` in automated runs (it opens a visible window).

```bash
env -u DISPLAY -u WAYLAND_DISPLAY nautaz serve --headless --socket /tmp/nautaz.sock
```

## Profiles

- Default: a unique temporary profile per process, removed on clean shutdown (SIGTERM/SIGINT
  are handled); `capabilities.profileMode:"temporary"`.
- Persistent: `--profile DIR` (wins) or `NAUTAZ_PROFILE=DIR`. A lock file
  `.nautaz-profile.lock` holds the PID; a second process on the same profile fails with
  `PROFILE_BUSY` naming the path. Stale locks are recovered; never delete a live owner's lock.
- `PROFILE_INVALID`: unusable directory or empty `--profile`.

## Environment variables

| Variable | Effect |
| --- | --- |
| `NAUTAZ_HEADLESS` | display mode override (above) |
| `NAUTAZ_PROFILE` | persistent profile dir |
| `NAUTAZ_ARTIFACTS` | screenshots, `evidence/`, `recordings/` and the default `downloads/`/`uploads/` roots. Default: `$XDG_DATA_HOME/nautaz/artifacts` (else `~/.local/share/nautaz/artifacts`, dirs 0700); `./artifacts` of the daemon cwd only for a source build run from Cargo's `target/` |
| `NAUTAZ_SCREENSHOTS_DIR` / `--screenshots-dir`, `NAUTAZ_RECORDINGS_DIR` / `--recordings-dir`, `NAUTAZ_PDF_DIR` / `--pdf-dir`, `NAUTAZ_EVIDENCE_DIR` / `--evidence-dir`, `NAUTAZ_BASELINES_DIR` / `--baselines-dir` (visual `expect` references; default `<screenshots>/baselines`) | spec 019 output folder of one kind; precedence flag > env > saved (`artifacts setDirs`, `<config>/artifacts.json`) > `NAUTAZ_ARTIFACTS` > default. Change it at runtime with `nautaz cli artifacts '{"action":"setDirs","recordings":"/home/me/Videos/nautaz"}'` (no restart) |
| `NAUTAZ_CONFIG_DIR` | folder of `artifacts.json`/`cookies.json`/`desktop.json` (default `$XDG_CONFIG_HOME/nautaz`, else `~/.config/nautaz`) |
| `NAUTAZ_FFMPEG` | absolute path of the system `ffmpeg` used for `record` `codec:"h264"` (default: `ffmpeg` in `PATH`; never bundled) |
| `NAUTAZ_CONNECT_TIMEOUT` | client connect retry budget in seconds (default 10, `0` = off); `--connect-timeout` wins |
| `NAUTAZ_DOWNLOADS` / `--downloads-dir` | download root (default `<artifacts>/downloads`); files go to `<root>/<space>/` |
| `NAUTAZ_UPLOADS` / `--uploads-dir` | the only directory `upload` may read (default `<artifacts>/uploads`) |
| `NAUTAZ_UPLOAD_MAX_FILE_BYTES` / `NAUTAZ_UPLOAD_MAX_TOTAL_BYTES` | upload size limits in whole bytes (1 MiB–64 GiB); override the saved ones (`artifacts setUploadLimits`) per limit; default 4 GiB per file, 8 GiB per upload; invalid values are ignored (`artifacts uploadLimits` lists them in `ignoredEnv`) |
| `NAUTAZ_QUOTA_ARTIFACTS_BYTES` | quota for screenshots (default 6 GiB; `0` = unlimited) |
| `NAUTAZ_QUOTA_RECORDINGS_BYTES` | quota for recordings (default 4 GiB, one 2 h recording; a `record start` without `maxBytes` is lowered to what is left) |
| `NAUTAZ_QUOTA_EVIDENCE_BYTES` | quota for evidence bundles (default 512 MiB) |
| `NAUTAZ_LOG` | tracing filter for stderr (default `warn`; e.g. `info`) |
| `NAUTAZ_CRUX_API_KEY` | CrUX key, sent only as `X-Goog-Api-Key`, never returned |
| `NAUTAZ_CRUX_URL` | CrUX endpoint override, for local mocks in tests only |
| `NAUTAZ_SECRET_<NAME>` | Gherkin secret values (see `gherkin.md`) |
| `NAUTAZ_THEME` | `light`/`dark` for the desktop window only |
| `NAUTAZ_NO_SOCKET` | `1` keeps the desktop window stdin-only (no socket); `--socket` wins |
| `NAUTAZ_ALLOW_EVALUATE` | `1`/`true` = `--allow-evaluate` (the user's decision; see above) |
| `NAUTAZ_ALLOW_EVALUATE_MAIN_WORLD` | `1`/`true` = `--allow-evaluate-main-world` (spec 033; needs the evaluate switch too) |
| `NAUTAZ_STATE_DIR` | state folder for `state` by `name` (spec 033; `--state-dir` wins; default `<artifacts>/state`) |

A write that would exceed its quota fails with `QUOTA_EXCEEDED`; usage and quotas are in
`capabilities.artifacts`. Nothing is pruned automatically.

## Artifacts retention

```bash
nautaz artifacts usage
nautaz artifacts usage --dir /path/to/artifacts
nautaz artifacts prune --max-age-hours 24 --max-bytes 1073741824 --dry-run
nautaz artifacts prune --max-age-secs 3600
```

Without `--dir` the command scans the effective folders (spec 019: env, the saved setting, the
artifacts base); in a folder the user chose only Nautaz names (`<uuid>.png`, `<uuid>.mp4`…)
are counted or pruned, so the user's own files there are never touched. `--dir D` keeps the
preconfigured layout under `D`. The output lists `dirs` per category. Failed visual
comparisons (`<screenshots>/diffs/`) are pruned like screenshots; the baselines folder is never
pruned (`neverPruned` in the output).

```bash
nautaz cli artifacts '{"action":"dirs"}'
nautaz cli artifacts '{"action":"setDirs","recordings":"/home/me/Videos/nautaz"}'
nautaz cli artifacts '{"action":"setDefaults","format":"mp4"}'
nautaz cli artifacts '{"action":"setUploadLimits","maxFileBytes":524288000}'
```

`prune` needs `--max-age-hours`, `--max-age-secs` or `--max-bytes`; it deletes units older than
the age, then the oldest until the total fits. Units modified in the last 60 s are protected
(`protectedInUse`). One JSON line: `dir`, `dryRun`, `deleted[]`, `freedBytes`, `before`, `after`,
`failures[]`.

## New versions of Nautaz

The window and `serve` look for a new version when they start and once a day; nothing is
downloaded or installed until the user approves it. **Never approve it for them**: tell the user
that there is a version and which command installs it. No socket, stdin or MCP request can install
it. `capabilities.update` says `{"available":false}` or `{"available":true, current, latest,
approval:"person", command}`.

| Command | Effect |
|---|---|
| `nautaz update check` | JSON on stdout. Exit 100 with a new version, 0 without, 1 on failure |
| `nautaz update install [--yes]` | Asks, downloads, verifies, tests the new version and switches to it. `sudo` with the Debian package only |
| `nautaz update setup [--root DIR] [--yes]` | Turns an unpacked `.tar.gz` into this user's own installation, which can update itself |
| `nautaz update auto-check [on\|off]` | The automatic check. `NAUTAZ_NO_UPDATE_CHECK=1` or `CI` also turn it off |
| `nautaz update status`, `nautaz update rollback` | What is installed; back to the previous version where the copy keeps it |

A running daemon or window keeps its version until the user restarts it.

## Signed updates (offline)

```bash
nautaz update verify nautaz-0.2.0.signed.json nautaz-0.2.0-linux-x86_64.tar.gz --pubkey release.pub.json
nautaz update apply nautaz-0.2.0.signed.json nautaz-0.2.0-linux-x86_64.tar.gz --pubkey release.pub.json --root /opt/nautaz-root
nautaz update status --root /opt/nautaz-root
nautaz update rollback --root /opt/nautaz-root
```

These commands download nothing: the caller puts the ed25519-signed manifest and the bundle on
disk. One JSON line per call; exit 0 ok, 1 refused/failed/rolled back, 2 usage. Main refusals:
`UNKNOWN_KEY`, `BAD_SIGNATURE`, `ARTIFACT_HASH_MISMATCH`, `UPDATE_DOWNGRADE`,
`UPDATE_INCOMPATIBLE`, `UPDATE_ROLLED_BACK` (health check failed). `keygen`, `manifest` and
`sign` are for release engineering; see `docs/release-linux.md`.

## Leases (multi-agent)

If several agents or processes may drive one space, `space.claim` it and pass the returned
`lease` on every mutating command; `status` shows `leaseOwner`/`leaseExpiresAt`, never the
token. Do not log the token. A second claim gets `LEASE_BUSY`; leases expire after `ttlMs`.
