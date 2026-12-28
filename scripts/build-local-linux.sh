#!/usr/bin/env bash
# Local Linux build to install and test before opening the develop -> main PR.
#
#   scripts/build-local-linux.sh [--features desktop,recording] [package-linux.sh options...]
#
# Writes to dist/ the full bundle, the .deb (no browser inside, spec 055) and Chromium as its own
# package. The published engines only fit published versions, so the local one is signed with a
# throwaway key made in target/local-engine-key, and only installs with its --pubkey. Prints the
# exact install commands. It never bumps the version and never touches git; the version comes from
# Cargo.toml as in CI. Extra options (--no-appimage, --no-strip, --cef-dir DIR, ...) go to
# package-linux.sh.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

features=desktop,recording
passthrough=()

while [[ $# -gt 0 ]]; do
    case "$1" in
        --features)
            [[ $# -ge 2 && -n "$2" ]] || { echo "build-local-linux: --features needs a value" >&2; exit 1; }
            features=$2; shift 2 ;;
        --out-dir|--version)
            echo "build-local-linux: $1 is fixed here (dist/, version from Cargo.toml); use scripts/package-linux.sh" >&2
            exit 1 ;;
        -h|--help) sed -n '2,12p' "$0"; exit 0 ;;
        *) passthrough+=("$1"); shift ;;
    esac
done

release=${CARGO_TARGET_DIR:-$root/target}/release
base="$root/target/base/nautaz"
key="$root/target/local-engine-key/local"
# Copied aside at once: the full build writes the same target/release/nautaz.
cargo build --release --locked --features window
mkdir -p "$(dirname "$base")"
cp "$release/nautaz" "$base"
if [[ ! -f "$key.key.json" ]]; then
    mkdir -p -m 0700 "$(dirname "$key")"
    "$base" update keygen --out "$key" >/dev/null
fi

full=$(scripts/package-linux.sh --features "$features" --out-dir "$root/dist" "${passthrough[@]}")
bundle=$(python3 -c 'import json, sys; print(json.loads(sys.argv[1])["tarball"]["path"])' "$full")
summary=$(python3 scripts/package_linux_engines.py --out-dir "$root/dist" --base-binary "$base" \
    --full-bundle "$bundle" --sign-key "$key.key.json")
echo "$full"
echo "$summary"

python3 - "$summary" "$key.pub.json" <<'PY'
import json, os, sys
summary, key = json.loads(sys.argv[1]), sys.argv[2]
deb, engine = (os.path.relpath(path) for path in (summary["deb"]["path"], summary["signedDescriptor"]))
print(f"""
Nautaz {summary["version"]}
sha256 {summary["deb"]["sha256"]}  {deb}
Install:
  sudo apt install --reinstall ./{deb}
  nautaz engines install --from {engine} --pubkey {os.path.relpath(key)} --yes""")
PY
