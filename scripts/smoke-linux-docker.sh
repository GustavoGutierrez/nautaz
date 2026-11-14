#!/usr/bin/env bash
# F39: smoke the Linux packages in clean Ubuntu containers (docker or podman).
#
#   scripts/smoke-linux-docker.sh dist/nautaz-<V>-linux-x86_64.tar.gz dist/nautaz_<V>_amd64.deb \
#       [--image ubuntu:24.04] [--image ubuntu:22.04] [--seccomp default|unconfined]
#
# Per image: `apt-get install ./nautaz_<V>_amd64.deb` (resolves Depends from the archive), then
# as an unprivileged user: /opt/nautaz/bin/nautaz-healthcheck and examples/smoke.py against
# /usr/bin/nautaz, then the extracted tar.gz bundle the same way. Headless, no DISPLAY.
#
# Sandbox note: Docker's default seccomp profile blocks the user-namespace clone Chromium's
# namespace sandbox needs, and the container lacks CAP_SYS_ADMIN for the setuid helper, so
# `--seccomp default` is expected to fail with "No usable sandbox". `--seccomp unconfined`
# (the default here) relaxes only the container filter; Nautaz still runs with its own
# Chromium sandbox on and never passes --no-sandbox.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
tarball=$(readlink -f "${1:?usage: smoke-linux-docker.sh <bundle.tar.gz> <package.deb> [--image I]... }")
deb=$(readlink -f "${2:?missing .deb}")
shift 2
images=()
seccomp=unconfined
while [[ $# -gt 0 ]]; do
    case "$1" in
        --image) images+=("$2"); shift 2 ;;
        --seccomp) seccomp=$2; shift 2 ;;
        *) echo "unknown option $1" >&2; exit 2 ;;
    esac
done
[[ ${#images[@]} -gt 0 ]] || images=(ubuntu:24.04 ubuntu:22.04)

engine=""
for candidate in docker podman; do
    if command -v "$candidate" >/dev/null 2>&1 && "$candidate" info >/dev/null 2>&1; then
        engine=$candidate
        break
    fi
done
[[ -n "$engine" ]] || { echo "neither docker nor podman is available" >&2; exit 3; }

security=()
[[ "$seccomp" == unconfined ]] && security=(--security-opt seccomp=unconfined)

dist=$(dirname "$tarball")
[[ "$(dirname "$deb")" == "$dist" ]] || { echo "tarball and .deb must be in the same directory" >&2; exit 2; }

inner=$(cat <<'SH'
set -eu
export DEBIAN_FRONTEND=noninteractive
. /etc/os-release
echo "== $PRETTY_NAME"
apt-get update -qq >/dev/null
apt-get install -y -qq --no-install-recommends "/dist/$DEB" python3 ca-certificates >/tmp/apt.log 2>&1 || { tail -20 /tmp/apt.log; exit 1; }
echo "installed: $(dpkg-query -W -f '${Package} ${Version}' nautaz)"
ls -l /opt/nautaz/lib/nautaz/chrome-sandbox
useradd -m tester
pass=0; fail=0
run() { label=$1; shift; if runuser -u tester -- env -u DISPLAY -u WAYLAND_DISPLAY HOME=/home/tester "$@" >/tmp/out.log 2>&1; then echo "PASS $label"; pass=$((pass+1)); else echo "FAIL $label"; tail -15 /tmp/out.log; fail=$((fail+1)); fi; }
run "deb: nautaz-healthcheck" /opt/nautaz/bin/nautaz-healthcheck
run "deb: smoke.py /usr/bin/nautaz" sh -c 'cd /tmp && python3 /examples/smoke.py /usr/bin/nautaz'
run "deb: update verify CLI present" sh -c '/usr/bin/nautaz update status --root /tmp/none | grep -q "\"ok\":true"'
runuser -u tester -- mkdir -p /home/tester/bundle
runuser -u tester -- tar -xzf "/dist/$TARBALL" -C /home/tester/bundle
b=$(ls -d /home/tester/bundle/nautaz-*)
run "tar.gz: SHA256SUMS" sh -c "cd $b && sha256sum --quiet -c SHA256SUMS"
run "tar.gz: nautaz-healthcheck" "$b/bin/nautaz-healthcheck"
run "tar.gz: smoke.py" sh -c "cd /tmp && python3 /examples/smoke.py $b/bin/nautaz"
echo "container $ID $VERSION_ID: $pass PASS / $fail FAIL"
[ "$fail" = 0 ]
SH
)

status=0
for image in "${images[@]}"; do
    echo "=== $engine $image (seccomp=$seccomp)"
    "$engine" run --rm "${security[@]}" \
        -e DEB="$(basename "$deb")" -e TARBALL="$(basename "$tarball")" \
        -v "$dist:/dist:ro" -v "$root/examples:/examples:ro" \
        "$image" bash -c "$inner" || status=1
done
exit $status
