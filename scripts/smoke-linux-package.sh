#!/usr/bin/env bash
# F39: smoke-test a Linux bundle from an extracted temporary directory, headless.
#
#   scripts/smoke-linux-package.sh dist/nautaz-<V>-linux-x86_64.tar.gz
#
# Checks: tarball checksum file (if present), SHA256SUMS of every file, no setuid/setgid file
# in the tarball, then with an empty environment (no DISPLAY/WAYLAND_DISPLAY, no
# LD_LIBRARY_PATH, private HOME/XDG_RUNTIME_DIR) runs bin/nautaz-healthcheck and
# examples/smoke.py against the bundled launcher. Never runs as root, never --no-sandbox.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
tarball=$(readlink -f "${1:?usage: smoke-linux-package.sh <bundle.tar.gz>}")
[[ "$(id -u)" != 0 ]] || { echo "run as a normal user" >&2; exit 1; }

pass=0
fail=0
check() {
    local label=$1
    shift
    if "$@"; then
        echo "PASS $label"
        pass=$((pass + 1))
    else
        echo "FAIL $label"
        fail=$((fail + 1))
    fi
}

work=$(mktemp -d "${TMPDIR:-/tmp}/nautaz-pkg-smoke.XXXXXX")
trap 'rm -rf "$work"' EXIT
mkdir -m 0700 "$work/home" "$work/xdg"
# Relative artifact dirs (smoke.py, daemon defaults) land in the temp dir, not the checkout.
cd "$work"

if [[ -f "$tarball.sha256" ]]; then
    check "tarball sha256" bash -c "cd '$(dirname "$tarball")' && sha256sum --quiet -c '$(basename "$tarball").sha256'"
fi
tar -xzf "$tarball" -C "$work"
bundle=$(find "$work" -mindepth 1 -maxdepth 1 -type d -name 'nautaz-*' | head -1)
check "single bundle directory" test -n "$bundle"
check "SHA256SUMS" bash -c "cd '$bundle' && sha256sum --quiet -c SHA256SUMS"
check "no setuid/setgid files in the tarball" bash -c "[ -z \"\$(find '$bundle' -perm /6000)\" ]"
check "VERSION matches the directory name" bash -c "[ \"nautaz-\$(cat '$bundle/VERSION')-linux-x86_64\" = \"\$(basename '$bundle')\" ]"
check "SBOM is CycloneDX JSON" python3 -c "import json,sys; b=json.load(open(sys.argv[1])); assert b['bomFormat']=='CycloneDX' and b['components']" "$bundle/share/nautaz/sbom.cdx.json"
check "licenses and notices present" test -s "$bundle/share/doc/nautaz/THIRD_PARTY_LICENSES.md" -a -s "$bundle/share/doc/nautaz/CREDITS.html" -a -s "$bundle/share/doc/nautaz/THIRD_PARTY_NOTICES.md" -a -s "$bundle/share/doc/nautaz/LICENSE" -a -s "$bundle/share/doc/nautaz/ATTRIBUTION.md"

clean_env=(env -i "HOME=$work/home" "XDG_RUNTIME_DIR=$work/xdg" "PATH=/usr/local/bin:/usr/bin:/bin" "TMPDIR=$work" "LANG=C.UTF-8")
status_ok() { "${clean_env[@]}" "$bundle/bin/nautaz" update status --root "$work/none" | grep -q '"ok":true'; }
check "update status runs offline from the bundle" status_ok
check "nautaz-healthcheck (headless, sandbox on)" "${clean_env[@]}" "$bundle/bin/nautaz-healthcheck"
if [[ -f "$root/examples/smoke.py" ]]; then
    check "examples/smoke.py via bin/nautaz (headless)" "${clean_env[@]}" python3 "$root/examples/smoke.py" "$bundle/bin/nautaz"
fi

echo "package smoke: $pass PASS / $fail FAIL"
[[ $fail == 0 ]]
