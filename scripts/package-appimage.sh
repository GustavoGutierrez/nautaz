#!/usr/bin/env bash
# Nautaz AppImage (x86_64) from an already staged Linux bundle.
#
#   scripts/package-appimage.sh BUNDLE_DIR|BUNDLE.tar.gz --out FILE.AppImage
#
# Build tools (declared, never downloaded here):
#   APPIMAGETOOL     appimagetool binary (default: `appimagetool` on PATH)
#   APPIMAGE_RUNTIME type2 runtime file passed as --runtime-file (offline build; optional)
#
# The AppDir is the bundle as is (launcher, CEF runtime, licenses, SBOM) plus AppRun,
# nautaz.desktop and the icons rendered from the SVG master. The AppImage mounts read-only and
# nosuid, so chrome-sandbox can never be setuid inside it: Chromium needs unprivileged user
# namespaces (see docs/release-linux.md). Nautaz never adds --no-sandbox.
set -euo pipefail

die() { echo "package-appimage: $*" >&2; exit 1; }

input=""
out=""
while [[ $# -gt 0 ]]; do
    case "$1" in
        --out) [[ $# -ge 2 ]] || die "--out needs a value"; out=$2; shift 2 ;;
        -h|--help) sed -n '2,13p' "$0"; exit 0 ;;
        -*) die "unknown option $1" ;;
        *) [[ -z "$input" ]] || die "only one bundle"; input=$1; shift ;;
    esac
done
[[ -n "$input" && -n "$out" ]] || die "usage: package-appimage.sh BUNDLE_DIR|BUNDLE.tar.gz --out FILE"

tool=${APPIMAGETOOL:-$(command -v appimagetool || true)}
[[ -n "$tool" && -x "$tool" ]] || die "appimagetool not found (set APPIMAGETOOL)"
runtime_args=()
if [[ -n "${APPIMAGE_RUNTIME:-}" ]]; then
    [[ -f "$APPIMAGE_RUNTIME" ]] || die "APPIMAGE_RUNTIME not found: $APPIMAGE_RUNTIME"
    runtime_args=(--runtime-file "$APPIMAGE_RUNTIME")
fi

work=$(mktemp -d "${TMPDIR:-/tmp}/nautaz-appimage.XXXXXX")
trap 'rm -rf "$work"' EXIT
appdir="$work/Nautaz.AppDir"
if [[ -d "$input" ]]; then
    cp -a "$input" "$appdir"
else
    mkdir -p "$work/x"
    tar -xzf "$input" -C "$work/x"
    mv "$work/x"/nautaz-*-linux-x86_64 "$appdir"
fi
[[ -x "$appdir/bin/nautaz" && -f "$appdir/VERSION" ]] || die "not a Nautaz bundle: $input"
version=$(cat "$appdir/VERSION")

cat > "$appdir/AppRun" <<'EOF'
#!/bin/sh
# Nautaz AppImage entry point: the bundle launcher sets LD_LIBRARY_PATH and execs the binary.
# `<AppImage> healthcheck` runs the bundle health check instead.
here=$(dirname "$(readlink -f "$0")")
if [ "${1:-}" = healthcheck ]; then
    shift
    exec "$here/bin/nautaz-healthcheck" "$@"
fi
exec "$here/bin/nautaz" "$@"
EOF
chmod 0755 "$appdir/AppRun"
sed "/^Version=/a X-AppImage-Version=$version" "$appdir/share/applications/nautaz.desktop" \
    > "$appdir/nautaz.desktop"
cp "$appdir/share/icons/hicolor/scalable/apps/nautaz.svg" "$appdir/nautaz.svg"
cp "$appdir/share/icons/hicolor/256x256/apps/nautaz.png" "$appdir/.DirIcon"
# The setuid helper cannot work from a nosuid mount; keep it non-setuid (fails closed).
chmod 0755 "$appdir/lib/nautaz/chrome-sandbox"

if [[ -n "${SOURCE_DATE_EPOCH:-}" ]]; then
    find "$appdir" -exec touch -h -d "@$SOURCE_DATE_EPOCH" {} +
fi
mkdir -p "$(dirname "$out")"
ARCH=x86_64 "$tool" --no-appstream "${runtime_args[@]}" "$appdir" "$out" >&2
chmod 0755 "$out"
echo "$out"
