#!/bin/sh
# Optional, administrator-only: make the bundled chrome-sandbox a setuid-root helper.
#
# Only needed where unprivileged user namespaces are unavailable (sysctl
# kernel.unprivileged_userns_clone=0, or Ubuntu 24.04+ AppArmor restriction for unconfined
# binaries without the bundled AppArmor profile). With user namespaces Chromium uses the
# namespace sandbox and this file is not required. Nautaz itself always runs as a normal user.
#
# Usage: sudo ./install-sandbox.sh [bundle-dir]
set -eu
bundle=${1:-$(dirname "$(readlink -f "$0")")}
sandbox="$bundle/lib/nautaz/chrome-sandbox"
[ -f "$sandbox" ] || { echo "not found: $sandbox" >&2; exit 1; }
if [ "$(id -u)" != 0 ]; then
    echo "run as root: sudo $0 $bundle" >&2
    exit 1
fi
chown root:root "$sandbox"
chmod 4755 "$sandbox"
ls -l "$sandbox"
