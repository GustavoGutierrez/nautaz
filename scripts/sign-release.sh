#!/usr/bin/env bash
# Spec 059 (A11): signs the engine packages and latest.signed.json of one release. Used by the
# `publish` job of release-linux.yml and by its rehearsal (`signing`), which publishes nothing.
#
#   NAUTAZ_SIGNING_KEY="$(cat KEY.json)" scripts/sign-release.sh VERSION DIST OWNER/NAME
#
# DIST has the packages of VERSION. Writes to DIST the signed engine descriptors
# and latest.signed.json. The key is only in the environment and in a private temporary file, deleted
# on exit. `verify-release` uses the key compiled into Nautaz: a wrong secret fails here.
set -euo pipefail

[[ $# == 3 ]] || { sed -n '2,10p' "$0" >&2; exit 2; }
version=$1 dist=$(cd "$2" && pwd) repo=$3
root=$(cd "$(dirname "$0")/.." && pwd)
key_text=${NAUTAZ_SIGNING_KEY:-}
# Nothing started from here on inherits it.
unset NAUTAZ_SIGNING_KEY
[[ -n "$key_text" ]] || { echo "sign-release: NAUTAZ_SIGNING_KEY is empty" >&2; exit 1; }

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
(umask 077; printf '%s' "$key_text" > "$work/key.json")
unset key_text

base="nautaz-base-$version-linux-x86_64"
tar -xzf "$dist/$base.tar.gz" -C "$work"
nautaz="$work/$base/bin/nautaz"
rm -f "$dist"/nautaz-engine-*.signed.json "$dist/latest.signed.json"

# The descriptors first: latest.signed.json carries their size and hash.
for name in chromium firefox; do
    engine="$dist/nautaz-engine-$name-$version-linux-x86_64"
    "$nautaz" engines sign "$engine.engine.json" --key "$work/key.json" --out "$engine.signed.json"
done
python3 -B "$root/scripts/update_manifest.py" build --version "$version" --dir "$dist" \
    --repo "$repo" --published "$(date -u +%Y-%m-%dT%H:%M:%SZ)" --out "$work/release.unsigned.json"
"$nautaz" update sign-release "$work/release.unsigned.json" --key "$work/key.json" --out "$dist/latest.signed.json"
"$nautaz" update verify-release "$dist/latest.signed.json"
python3 -B "$root/scripts/update_manifest.py" check "$dist/latest.signed.json" --dir "$dist"
