---
name: nautaz-versioning
description: "Trigger: version bump, subir versión, release, semver, 0.x, changelog, minCompatibleVersion, schema version. Decide which Nautaz version number to bump and how."
license: PolyForm-Strict-1.0.0
metadata:
  author: Nautaz
  # Project-internal: hidden from `npx skills add` (skills.sh).
  internal: true
  version: "1.0"
---

## Activation Contract

Use before bumping `version` in the root `Cargo.toml`, building a release or package, opening the `develop`→`main` PR, or versioning a file format/protocol schema.

## Hard Rules

- The product version is ONLY `[package] version` of the root crate `nautaz`. Crates in `crates/*` stay at their internal `0.1.0`; never bump them for a release.
- Format: `MAJOR.MINOR.PATCH` (SemVer 2.0.0), numbers without leading zeros, each part compared numerically (`0.9.0` → `0.10.0`, never `1.0`).
- A published version is immutable: never re-tag or rebuild a released `vX.Y.Z` with other content; any change is a new version. `release-linux` refuses an existing tag.
- Bump exactly one number per release, from the LAST released version, and reset the numbers to its right to 0.
- While Nautaz is `0.x` (user decision, 2026-12-06):
  - MINOR (`0.1.6` → `0.2.0`): any new feature, new command/flag/MCP field, visible behaviour change, changed default, removed or renamed thing, or new incompatible file/profile format.
  - PATCH (`0.2.0` → `0.2.1`): ONLY fixes of incorrect behaviour, docs, internal refactors, security updates of dependencies without new behaviour.
  - When unsure, choose MINOR.
- `1.0.0` is a user decision, never an agent's. After it: MAJOR = breaking public API, MINOR = backward-compatible additions or deprecations, PATCH = backward-compatible fixes.
- Deprecate before removing: mark it deprecated in a MINOR release (docs + skill), remove it in a later MINOR (0.x) or MAJOR (≥1.0).
- Raise `minCompatibleVersion` in the signed update manifest only when profile/state formats stop being readable by older versions; say so in the release notes.
- Schema identifiers (`nautaz.evidence/v1`, `nautaz.update/v2`, `nautaz.state/v1`…) version their own format independently: new optional fields keep `vN`; incompatible changes create `vN+1`, and readers keep accepting `vN` when feasible. A new `vN+1` is itself a visible change → MINOR product bump.
- A PR `develop`→`main` is ONLY for publishing a release (merging it publishes). To validate CI without releasing, run the workflows manually on develop: `gh workflow run release-linux.yml --ref develop` (and `ci.yml`, `platforms.yml`, `supply-chain.yml`); `publish` never runs outside a push to `main`.
- Pre-releases only as `X.Y.Z-rc.N` (lower precedence than `X.Y.Z`); build metadata `+…` never decides precedence.

## Decision Gates

| What changed since the last release | Bump |
| --- | --- |
| New command, step, MCP tool/field, flag, env var, UI feature | MINOR |
| Changed default, renamed/removed field, stricter validation, different output shape | MINOR |
| New incompatible format version (`/vN+1`) or `minCompatibleVersion` raised | MINOR |
| Bug fix restoring documented behaviour, perf fix, docs, refactor, dependency/CVE update | PATCH |
| Mixed features + fixes | MINOR (one bump) |
| Nothing user-visible and nothing shipped | no bump |

## Execution Steps

1. Read the last released version: `git fetch --tags origin` then `git tag --list 'v*' --sort=-v:refname | head -1` (release tags live on `origin`), and the current `Cargo.toml` (it may already be bumped and unreleased — then do not bump again unless the kind rises from PATCH to MINOR).
2. Classify the changes since that tag (`git log <tag>..develop --oneline`; `feat`/behaviour changes → MINOR, only `fix`/`docs`/`chore`/`refactor` → PATCH) with the table above.
3. Edit root `Cargo.toml`, run `cargo update -p nautaz --offline`, commit both: `chore(release): bump version to X.Y.Z` (no AI attribution).
4. Build and verify per `docs/release-linux.md` («Subir la versión», «Build local para probar antes del PR»): the package name `nautaz_X.Y.Z_amd64.deb`, `dpkg-query -W nautaz` after install, the bundle `VERSION` file and MCP `serverInfo.version` must all report `X.Y.Z` (there is no `--version` flag: running `nautaz --version` opens the window).

## Output Contract

State the previous version, the new version, the rule that chose it, and the commit.

## References

- `references/semver-sources.md` — SemVer 2.0.0 and Cargo 0.x rules with sources.
- `docs/release-linux.md` — branch flow, version bump, packaging, update manifest rules.
