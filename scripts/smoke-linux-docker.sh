#!/usr/bin/env bash
# F39: smoke the Linux packages in clean Ubuntu containers (docker or podman).
#
#   scripts/smoke-linux-docker.sh dist/nautaz-<V>-linux-x86_64.tar.gz dist/nautaz_<V>_amd64.deb \
#       [--firefox-archive FILE] [--image ubuntu:24.04]... [--seccomp default|unconfined]
#
# Per image, headless and as an unprivileged user (spec 055, E16): the .deb with only its Depends
# starts, says that it has no engine, and the installation of each engine names the libraries that
# are missing; with its Recommends the engine installs and examples/smoke.py passes. Then the
# extracted tar.gz bundle. The engine packages of dist/ (package_linux_engines.py) are signed here
# with a throwaway key; --firefox-archive also checks Firefox, with Mozilla's archive.
#
# This shares the kernel of the host: what Ubuntu 24.04 does with the sandbox is only seen in
# examples/e2e_s3_deb_vm055.py.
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
firefox=""
while [[ $# -gt 0 ]]; do
    case "$1" in
        --image) images+=("$2"); shift 2 ;;
        --seccomp) seccomp=$2; shift 2 ;;
        --firefox-archive) firefox=$(readlink -f "$2"); shift 2 ;;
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

mounts=()
[[ -z "$firefox" ]] || mounts=(-v "$firefox:/firefox/$(basename "$firefox"):ro")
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
useradd -m tester
pass=0; fail=0
user() { runuser -u tester -- env -u DISPLAY -u WAYLAND_DISPLAY HOME=/home/tester "$@"; }
run() { label=$1; shift; if user "$@" >/tmp/out.log 2>&1; then echo "PASS $label"; pass=$((pass+1)); else echo "FAIL $label"; tail -15 /tmp/out.log; fail=$((fail+1)); fi; }
run "deb: nautaz-healthcheck without an engine" /usr/bin/nautaz-healthcheck
run "deb: serve --require-engine names the command" sh -c '! nautaz serve --headless --require-engine --socket /tmp/n.sock 2>&1 >/tmp/n.out | tee /tmp/n.err; cat /tmp/n.out; cat /tmp/n.out /tmp/n.err | grep -q "nautaz engines install chromium"'
run "deb: update verify CLI present" sh -c 'nautaz update status --root /tmp/none | grep -q "\"ok\":true"'
engines=chromium
mkdir /home/tester/pk
cp /dist/nautaz-engine-*.tar.gz /dist/nautaz-engine-*.engine.json /home/tester/pk/
if [ -n "$FIREFOX" ]; then cp "/firefox/$FIREFOX" /home/tester/pk/; engines="chromium firefox"; fi
chown -R tester /home/tester/pk
user sh -c 'cd ~/pk && nautaz update keygen --out k >/dev/null'
for engine in $engines; do
    user sh -c "cd ~/pk && nautaz engines sign $(basename "$(ls /home/tester/pk/nautaz-engine-$engine-*.engine.json)") --key k.key.json --out $engine.signed.json >/dev/null"
    run "deb without Recommends: $engine names what is missing" sh -c "cd ~/pk; ! nautaz engines install --from $engine.signed.json --pubkey k.pub.json --yes >out 2>err || exit 1; cat out err; cat out err | grep ENGINE_DEPENDENCY_MISSING | grep -q 'lib.*\.so'"
    grep -oE 'lib[A-Za-z0-9_+.-]+\.so[.0-9]*' /tmp/out.log | sort -u | tr '\n' ' '; echo
done
apt-get satisfy -y -qq --no-install-recommends "$(dpkg-query -W -f '${Recommends}' nautaz)" >/tmp/apt.log 2>&1 || { tail -20 /tmp/apt.log; exit 1; }
for engine in $engines; do
    run "deb with Recommends: installs $engine" sh -c "cd ~/pk; nautaz engines install --from $engine.signed.json --pubkey k.pub.json --yes"
done
run "deb: smoke.py /usr/bin/nautaz" sh -c 'cd /tmp && python3 /examples/smoke.py /usr/bin/nautaz'
[ -z "$(find /opt/nautaz -newer /etc/passwd -type f)" ] && [ ! -e /opt/nautaz/lib ] || { echo "FAIL the engines touched /opt/nautaz"; fail=$((fail+1)); }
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
    "$engine" run --rm "${security[@]}" "${mounts[@]}" -e FIREFOX="$(basename "$firefox")" \
        -e DEB="$(basename "$deb")" -e TARBALL="$(basename "$tarball")" \
        -v "$dist:/dist:ro" -v "$root/examples:/examples:ro" \
        "$image" bash -c "$inner" || status=1
done
exit $status
