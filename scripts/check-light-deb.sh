#!/usr/bin/env bash
# Spec 055 (E16): the published .deb has no browser, is small and grants no privileges by itself.
#
#   scripts/check-light-deb.sh dist/nautaz_<V>_amd64.deb
set -euo pipefail
deb=${1:?usage: check-light-deb.sh <package.deb>}
max=35000000
die() { echo "check-light-deb: $*" >&2; exit 1; }

size=$(stat -c %s "$deb")
[[ $size -le $max ]] || die "$size bytes, more than $max"
listing=$(dpkg-deb --contents "$deb")
if grep -E 'libcef|\.pak$|icudtl|snapshot|chrome-sandbox|swiftshader|/firefox|/lib/nautaz' <<<"$listing"; then
    die "it has files of a browser"
fi
# Column 1 is the mode, column 2 the owner.
awk '$1 ~ /[sS]/ || $1 ~ /^-.......w/ || $2 != "root/root" {print; bad = 1} END {exit bad}' <<<"$listing" ||
    die "setuid, writable by others or not of root"
for path in ./opt/nautaz/bin/nautaz ./opt/nautaz/bin/nautaz-healthcheck ./usr/bin/nautaz ./usr/bin/nautaz-healthcheck \
    ./usr/share/applications/nautaz.desktop ./usr/share/icons/hicolor/256x256/apps/nautaz.png \
    ./opt/nautaz/share/nautaz/apparmor/opt.nautaz.lib.nautaz.nautaz; do
    awk -v path="$path" '$6 == path {found = 1} END {exit !found}' <<<"$listing" || die "$path is missing"
done
echo "OK: $(basename "$deb"), $size bytes, no browser inside"
