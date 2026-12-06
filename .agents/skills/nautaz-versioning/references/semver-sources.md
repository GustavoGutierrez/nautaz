# SemVer sources and how Nautaz applies them

Checked on 2026-12-06.

## SemVer 2.0.0 (https://semver.org/)

- MAJOR for incompatible API changes, MINOR for backward-compatible functionality, PATCH for backward-compatible bug fixes (items 6–8). Lower numbers reset to 0 on a bump.
- Item 3: a released version MUST NOT be modified; changes go in a new version.
- Item 4: `0.y.z` is initial development; anything MAY change and the public API is not stable.
- FAQ: start at `0.1.0` and bump MINOR for each subsequent release; move to `1.0.0` when the software is used in production with users depending on a stable API.
- Item 7 + FAQ: deprecations ship in a MINOR release before removal.
- Items 9–11: pre-release `-rc.1` has lower precedence than the release; build metadata `+…` is ignored for precedence.

## Cargo (Rust ecosystem)

- Cargo treats the left-most non-zero number as "major": `^0.2.3` means `>=0.2.3, <0.3.0`. In 0.x a MINOR bump is the breaking bump and PATCH stays compatible.
  Sources: Cargo Book, "Specifying Dependencies" (caret requirements) and "SemVer Compatibility"; https://rustprojectprimer.com/releasing/versioning.html
- Cargo Book (manifest `version` field): before 1.0.0, make breaking changes by incrementing the minor version.

## Nautaz policy (user decision, 2026-12-06)

Nautaz is an application, not a library, but its public surface (JSON protocol, CLI, MCP tools, Gherkin steps, file formats, env vars, defaults) is consumed by agents and scripts. In `0.x` every feature or visible change bumps MINOR and only fixes bump PATCH. This is stricter than SemVer's "anything may change in 0.x" and matches Cargo's 0.x semantics, so a PATCH update is always safe to install.
