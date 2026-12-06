#!/usr/bin/env bash
# Structural check of the macOS package of Nautaz (spec 028), without running it (the engine is
# gated on macOS until spec 034):
#
#   packaging/macos/check_package.sh dist/Nautaz-<V>-macos-arm64.dmg
#
# Mounts the image read-only and checks the app, framework and helper layout, the arm64 Mach-O
# executables, the Info.plist executables and the ad hoc signature. macOS only.
set -euo pipefail

dmg=${1:?usage: check_package.sh <dmg>}
mount=$(mktemp -d)
hdiutil attach -readonly -nobrowse -mountpoint "$mount" "$dmg" >/dev/null
trap 'hdiutil detach "$mount" >/dev/null 2>&1 || true; rmdir "$mount" 2>/dev/null || true' EXIT

app=$mount/Nautaz.app
fail=0
need() { [ -e "$1" ] || { echo "FAIL: missing ${1#"$mount"/}"; fail=1; }; }
need "$mount/Applications"
need "$app/Contents/Info.plist"
need "$app/Contents/MacOS/Nautaz"
need "$app/Contents/Resources/Nautaz.icns"
need "$app/Contents/Resources/VERSION"
need "$app/Contents/Resources/THIRD_PARTY_NOTICES.md"
need "$app/Contents/Resources/LICENSE.txt"
framework="$app/Contents/Frameworks/Chromium Embedded Framework.framework"
need "$framework/Chromium Embedded Framework"
need "$framework/Resources"
need "$framework/Libraries"
for helper in "Helper" "Helper (GPU)" "Helper (Renderer)" "Helper (Plugin)" "Helper (Alerts)"; do
  bundle="$app/Contents/Frameworks/Nautaz $helper.app"
  need "$bundle/Contents/Info.plist"
  need "$bundle/Contents/MacOS/Nautaz $helper"
  if [ -f "$bundle/Contents/Info.plist" ]; then
    exe=$(/usr/libexec/PlistBuddy -c 'Print :CFBundleExecutable' "$bundle/Contents/Info.plist")
    [ "$exe" = "Nautaz $helper" ] || { echo "FAIL: $helper CFBundleExecutable is '$exe'"; fail=1; }
  fi
done
if [ -f "$app/Contents/MacOS/Nautaz" ]; then
  archs=$(lipo -archs "$app/Contents/MacOS/Nautaz")
  [[ " $archs " == *" arm64 "* ]] || { echo "FAIL: Nautaz is '$archs', want arm64"; fail=1; }
fi
version=$(cat "$app/Contents/Resources/VERSION" 2>/dev/null || echo "?")
case "$(basename "$dmg")" in
  "Nautaz-$version-macos-arm64.dmg") ;;
  *) echo "FAIL: $(basename "$dmg") does not match VERSION $version"; fail=1 ;;
esac
codesign --verify --deep --strict "$app" || { echo "FAIL: codesign --verify"; fail=1; }
codesign -dv "$app" 2>&1 | grep -E '^(Identifier|Signature)=' || true
du -sh "$app" | sed 's/^/size: /'
[ "$fail" = 0 ] && echo "OK: Nautaz.app $version layout, arm64 and ad hoc signature checked"
exit "$fail"
