#!/usr/bin/env bash
# Local Linux build to install and test before opening the develop -> main PR.
#
#   scripts/build-local-linux.sh [--features desktop,recording] [package-linux.sh options...]
#
# Thin wrapper around scripts/package-linux.sh: default features desktop,recording (native
# window + headless/serve/cli/mcp), output in dist/. Prints the exact install command and the
# sha256 of the .deb. It never bumps the version and never touches git; the version comes from
# Cargo.toml as in CI. Extra options (--no-appimage, --no-strip, --cef-dir DIR, ...) are passed
# through to package-linux.sh.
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
        -h|--help) sed -n '2,10p' "$0"; exit 0 ;;
        *) passthrough+=("$1"); shift ;;
    esac
done

summary=$(scripts/package-linux.sh --features "$features" --out-dir "$root/dist" "${passthrough[@]}")
echo "$summary"

read -r version deb_path deb_sha < <(python3 -c '
import json, sys
s = json.loads(sys.argv[1])
deb = s.get("deb") or {}
print(s["version"], deb.get("path", "-"), deb.get("sha256", "-"))
' "$summary")

echo
if [[ "$deb_path" == "-" ]]; then
    echo "No .deb was built (dpkg-deb missing?). Bundle: dist/nautaz-$version-linux-x86_64.tar.gz" >&2
    exit 1
fi
echo "Nautaz $version ($features)"
echo "sha256 $deb_sha  dist/$(basename "$deb_path")"
echo "Install:"
echo "  sudo apt install --reinstall ./dist/nautaz_${version}_amd64.deb"
