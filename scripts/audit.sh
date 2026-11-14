#!/usr/bin/env bash
# Supply-chain checks (spec 004): RustSec advisories, licenses, bans and sources with
# cargo-deny (policy in deny.toml), plus license metadata of the shipped crate closure.
#
#   scripts/audit.sh            # all checks; fetches the advisory DB (network)
#   scripts/audit.sh --offline  # use the cached advisory DB only
#
# Exit: 0 clean, 1 findings, 3 cargo-deny not installed.
# Cargo cannot see inside libcef.so: Chromium/CEF CVEs follow the policy in docs/release-linux.md.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

deny_args=(--locked check)
if [[ "${1:-}" == "--offline" ]]; then
    deny_args=(--frozen check)
fi

if ! command -v cargo-deny >/dev/null 2>&1; then
    echo "cargo-deny is not installed: cargo install --locked cargo-deny" >&2
    exit 3
fi

echo "== cargo deny $(cargo deny --version | awk '{print $2}')" >&2
status=0
cargo deny "${deny_args[@]}" || status=1

echo "== license metadata of the shipped closure (cef-engine,recording)" >&2
NAUTAZ_SBOM_OFFLINE=${NAUTAZ_SBOM_OFFLINE:-1} python3 scripts/third_party.py check --features cef-engine,recording || status=1
exit $status
