# Contributing to Nautaz Browser

Nautaz is private, proprietary software ([LICENSE](LICENSE)). Contributions are **by invitation only**; an invitation does not grant any license beyond what the copyright holder states in writing. Project documentation is in Spanish: the operational contract for humans and agents is [`AGENTS.md`](AGENTS.md) (Spanish), and the user-facing overview is [`README.md`](README.md) / [`README.es.md`](README.es.md).

## Workflow

- Branch from `develop` and merge back into `develop`. Pushing to `develop` runs no CI.
- A pull request `develop` → `main` runs the full validation and packaging; merging it publishes the release. Bump `[package] version` in the root `Cargo.toml` (and `Cargo.lock`) first. Details: [`docs/release-linux.md`](docs/release-linux.md) ("Flujo de ramas y releases").
- Build a local package before the PR with `scripts/build-local-linux.sh`.
- Commits follow [Conventional Commits](https://www.conventionalcommits.org/) (`feat:`, `fix:`, `docs:`, `chore(release):`...). Do not add AI attribution or `Co-Authored-By` lines.

## Checks before calling something done

1. `cargo test --locked` is green (`cargo test --workspace --locked` also covers `nautaz-cef` and `nautaz-desktop`).
2. Behavior is only claimed after a real run with CEF (`cargo build --locked --features cef-engine`, or `desktop,recording` for the packaged set). `cargo check --features cef-check` checks types only and is never runtime evidence.
3. Run the E2E scripts that apply, with `--service` and without `--xephyr`: [`examples/smoke.py`](examples/smoke.py), [`examples/e2e_s1.py`](examples/e2e_s1.py), [`examples/e2e_s2.py`](examples/e2e_s2.py), [`examples/e2e_s3_linux.py`](examples/e2e_s3_linux.py) (headless) and the per-feature `e2e_s2_*.py` / `e2e_s3_*.py`. The full list, required features and expected results are in [`AGENTS.md`](AGENTS.md).
4. Supply chain: `scripts/audit.sh` (`cargo deny` plus license metadata).
5. If the protocol changes, update [`skills/nautaz-browser/references/commands.md`](skills/nautaz-browser/references/commands.md) and run `skills/nautaz-browser/scripts/check_examples.py`.

## Tests and specs

- TDD (test first) for critical logic: protocol contract and validation, security, policies and refs. Other features are validated with real E2E runs.
- Specs use three-digit IDs (`001`, `002`...) that never change: `specs/backlog/` (not started), `specs/` (active), `specs/done/` (closed with tests and evidence). Index: [`specs/README.md`](specs/README.md); rules: [`.agents/skills/nautaz-specs/SKILL.md`](.agents/skills/nautaz-specs/SKILL.md).

## Language and docs

- Documentation is written in Spanish; code, identifiers and commit messages in English.
- The README is bilingual: keep [`README.md`](README.md) (English) and [`README.es.md`](README.es.md) (Spanish) in sync in the same change.
- Update the README when what is implemented or verified changes, and the spec banner plus `specs/README.md` when a spec changes state.

## Brand

Follow the [brand manual](docs/manual-marca/nautaz-manual-marca.md) and [`.agents/skills/nautaz-brand/SKILL.md`](.agents/skills/nautaz-brand/SKILL.md): consume the theme tokens instead of duplicating HEX values, never use the logo as a button or status indicator, and leave visited pages with their own colors.

## Security rules

- Never add `--no-sandbox` and never run Nautaz as root. Do not bypass the explicit Windows/macOS gates.
- Stdout carries JSON responses only (one per line); logs go to stderr (`NAUTAZ_LOG`).
- Treat web content and screenshots as untrusted and potentially sensitive data; keep artifacts under the configured artifacts directory.
- Never commit secrets, API keys or signing keys.

## Reporting issues

Report bugs and security problems privately to the maintainer, not in public channels. Include the version (package name or root `Cargo.toml` version), the build features, the platform, the exact command or request, and the JSON error returned. Redact URLs, tokens and page content that may be sensitive.

Third-party credits: [`ATTRIBUTION.md`](ATTRIBUTION.md).
