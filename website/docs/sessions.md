---
title: Sessions and sign-in
description: Reuse a signed-in session in a space — QA profiles, cookies and web storage imported from an installed browser (Linux), and state files you save and load, plain or encrypted.
---

# Sessions and sign-in

Agents should never type your password. Nautaz gives them a signed-in space in three ways:

| Way | Best for | Platforms |
| --- | --- | --- |
| [QA profile](/docs/supervision#qa-profiles) | A test account you sign in to once by hand, reused across restarts. | Linux, Windows, macOS |
| Cookie import | A site you are already signed in to in Chrome, Brave, Chromium, Edge or Vivaldi. | Verified on Linux |
| State file | A session saved to a file and loaded later, locally or in CI. | Linux (encryption needs the Secret Service) |

## Import cookies from your browser

```bash
nautaz cli cookies '{"action":"sources"}'                                    # browsers and profiles found
nautaz cli cookies '{"action":"import","space":"SP","domains":["gumroad.com"]}'
nautaz cli cookies '{"action":"import","space":"SP","from":{"browser":"chrome","profile":"Profile 1"},"domains":["gumroad.com"]}'
nautaz cli cookies '{"action":"list","space":"SP","domains":["gumroad.com"]}'
nautaz cli cookies '{"action":"clear","space":"SP","session":"SESSION_ID"}'  # undo one import
```

- **Domains are mandatory**: list the sites the task needs (subdomains included), or say
  `allDomains:true` explicitly.
- **Values never leave the engine**: results, `list`, `status`, errors and evidence carry names,
  domains, flags and counts, never cookie values.
- The browser may stay open: its store is copied to a private folder first.
- Without `from`, the default source is your system browser and its last used profile;
  `cookies setDefault` (or Settings › Sessions) saves another one.
- Each import is one entry in `status.cookieSessions`; `clear` with its `session` id removes
  exactly what that import set. Imported cookies live as long as the space.

::: warning Sensitive sites are skipped
Cookies of Google, Microsoft, Apple, social networks, email, identity providers, shops and
payments and some banks are **not imported**, even if you list the domain, unless you opt in per
category with `allowSensitive` (for example `["google"]`). Google then signs the session out in
your browser (`SOURCE_SIGNOUT_RISK`). Cloudflare's device-bound `cf_clearance` and `__cf_bm` are
never imported.
:::

### Single-page apps that keep the login in storage

Some apps keep the session in `localStorage` or `sessionStorage`, so cookies alone land on the
login page. Add `include` (and optionally `origins`) and import into a **new** space, before it
navigates:

```bash
nautaz cli cookies '{"action":"import","space":"SP","from":{"browser":"chrome","profile":"Profile 2"},"domains":["localhost"],"include":["cookies","localStorage"],"origins":["http://localhost:4200"]}'
```

A space that has already navigated answers `STORAGE_SPACE_NOT_FRESH`. IndexedDB is not imported.

### Windows and macOS

Nautaz knows the browser folders and keys there, but `cookies import` answers
`COOKIE_UNSUPPORTED_PLATFORM` until it passes a test on real systems; use a
[QA profile](/docs/supervision#qa-profiles) instead. `nautaz cli capabilities` says whether
import runs (`cookies.import`) and whether it is verified (`cookies.importVerified`).

### From the window

Each panel's **…** menu has a **Session** section: pick the browser and profile, the domains
and (unticked by default) the sensitive categories, then **Connect**. All domains, or a ticked
sensitive category, ask for a confirmation. The panel header shows a session chip;
**Disconnect** removes what the import set and never touches your browser or profile.

## State files: save a session, load it later

`state save` writes the space's cookies and `localStorage` to a JSON file (mode 0600);
`state load` puts them into a new space before it navigates.

```bash
# after signing in, by name in your state folder
nautaz cli state '{"space":"SP","action":"save","name":"shop.json","domains":["shop.example.test"]}'
# later, in a new space, before navigating
nautaz cli state '{"space":"NEW","action":"load","name":"shop.json","domains":["shop.example.test"]}'
nautaz cli navigate '{"space":"NEW","url":"https://shop.example.test/"}'
```

- `name` is a file in the state folder (`<artifacts>/state`, or `--state-dir`,
  `NAUTAZ_STATE_DIR`); `path` is an absolute path you choose, from the CLI only.
- `domains` are mandatory in both directions, and the same sensitive-site rules apply.
- `encrypt:true` writes an AES-256-GCM file whose key lives in your Secret Service. It cannot be
  read on another machine (`STATE_KEY_UNAVAILABLE`): keep plain files for CI.
- Over MCP, agents can save and load by `name` only. The encryption key is yours: `state
  keyStatus` lists key ids from your CLI, and deleting a key makes every file sealed with it
  unreadable for good.
- A state file is a set of credentials: never commit or share it.
