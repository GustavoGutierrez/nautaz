#!/usr/bin/env bash
# macOS Apple Silicon package of Nautaz (spec 028): Nautaz.app in a .dmg, signed ad hoc (not
# notarized). macOS only (the release workflow runs it on macos-15).
#
#   packaging/macos/build.sh [--out-dir DIR] [--features F] [--cef-dir DIR] [--no-build]
#
# Outputs, in --out-dir (default dist/): Nautaz-<V>-macos-arm64.dmg and its .sha256.
#
# Layout (cef crate build_util::mac, CEF "GeneralUsage" for macOS):
#   Nautaz.app/Contents/MacOS/Nautaz
#   Nautaz.app/Contents/Frameworks/Chromium Embedded Framework.framework
#   Nautaz.app/Contents/Frameworks/Nautaz Helper{, (GPU), (Renderer), (Plugin), (Alerts)}.app
#   Nautaz.app/Contents/Resources/{Nautaz.icns, VERSION, LEEME.txt, LICENSE.txt, ATTRIBUTION.md,
#                                  THIRD_PARTY_NOTICES.md}
# The helpers carry the same binary (spec 034: they start the macOS sandbox, then load the
# framework). The engine runs as a service (`serve`, `--service`); the desktop window is not
# enabled on macOS yet.
set -euo pipefail

cd "$(dirname "$0")/../.."
repo=$PWD
out_dir=dist
features=desktop,recording
cef_dir=
build=1
while [ $# -gt 0 ]; do
  case "$1" in
    --out-dir) out_dir=$2; shift 2 ;;
    --features) features=$2; shift 2 ;;
    --cef-dir) cef_dir=$2; shift 2 ;;
    --no-build) build=0; shift ;;
    -h|--help) sed -n '2,17p' "$0"; exit 0 ;;
    *) echo "build.sh: unknown option $1" >&2; exit 2 ;;
  esac
done
[ "$(uname -s)" = Darwin ] || { echo "build.sh: macOS only" >&2; exit 1; }

version=$(cargo metadata --no-deps --format-version 1 --locked |
  python3 -c 'import json,sys; print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"]=="nautaz"))')
arch=$(uname -m)
[ "$arch" = arm64 ] || echo "::warning::building on $arch; the published package is arm64"
target_dir=${CARGO_TARGET_DIR:-target}

if [ "$build" = 1 ]; then
  cargo build --release --locked --features "$features"
fi
bin=$target_dir/release/nautaz
[ -f "$bin" ] || { echo "build.sh: $bin not found" >&2; exit 1; }
if [ -z "$cef_dir" ]; then
  output=$(ls -t "$target_dir"/release/build/cef-dll-sys-*/output 2>/dev/null | head -n 1 || true)
  [ -n "$output" ] || { echo "build.sh: no cef-dll-sys build output; pass --cef-dir" >&2; exit 1; }
  cef_dir=$(sed -n 's/^cargo::\{0,1\}:\{0,1\}metadata=CEF_DIR=//p' "$output" | tail -n 1)
fi
framework_name="Chromium Embedded Framework.framework"
[ -d "$cef_dir/$framework_name" ] || { echo "build.sh: $cef_dir has no $framework_name" >&2; exit 1; }

stage=$target_dir/packaging/macos
app=$stage/Nautaz.app
rm -rf "$stage"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$app/Contents/Frameworks" "$out_dir"

# Icon from the brand renders (docs/manual-marca/assets).
iconset=$stage/Nautaz.iconset
mkdir -p "$iconset"
icons=docs/manual-marca/assets
for size in 16 32 128 256 512; do
  cp "$icons/nautaz-icono-$size.png" "$iconset/icon_${size}x${size}.png"
  cp "$icons/nautaz-icono-$((size * 2)).png" "$iconset/icon_${size}x${size}@2x.png" 2>/dev/null ||
    sips -z $((size * 2)) $((size * 2)) "$icons/nautaz-icono-1024.png" --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$iconset" -o "$app/Contents/Resources/Nautaz.icns"
rm -rf "$iconset"

plist() { # <path> <executable> <identifier> <helper:0|1>
  python3 - "$@" "$version" <<'PY'
import plistlib, sys
path, exe, ident, helper, version = sys.argv[1:6]
base = version.split("-")[0]
data = {
    "CFBundleName": exe,
    "CFBundleDisplayName": "Nautaz Browser" if helper == "0" else exe,
    "CFBundleExecutable": exe,
    "CFBundleIdentifier": ident,
    "CFBundleInfoDictionaryVersion": "6.0",
    "CFBundlePackageType": "APPL",
    "CFBundleSignature": "????",
    "CFBundleVersion": base,
    "CFBundleShortVersionString": base,
    "CFBundleDevelopmentRegion": "es",
    "LSMinimumSystemVersion": "11.0",
    "LSEnvironment": {"MallocNanoZone": "0"},
    "LSFileQuarantineEnabled": True,
    "NSHighResolutionCapable": True,
    "NSSupportsAutomaticGraphicsSwitching": True,
}
if helper == "1":
    data["LSUIElement"] = "1"
else:
    data["CFBundleIconFile"] = "Nautaz.icns"
    data["NSCameraUsageDescription"] = "Nautaz Browser"
    data["NSMicrophoneUsageDescription"] = "Nautaz Browser"
with open(path, "wb") as handle:
    plistlib.dump(data, handle)
PY
}

cp "$bin" "$app/Contents/MacOS/Nautaz"
plist "$app/Contents/Info.plist" Nautaz dev.nautaz.browser 0
ditto "$cef_dir/$framework_name" "$app/Contents/Frameworks/$framework_name"
helpers=("Helper" "Helper (GPU)" "Helper (Renderer)" "Helper (Plugin)" "Helper (Alerts)")
for helper in "${helpers[@]}"; do
  name="Nautaz $helper"
  suffix=$(echo "$helper" | tr -d '()' | tr ' ' '.' | tr '[:upper:]' '[:lower:]')
  dir="$app/Contents/Frameworks/$name.app/Contents"
  mkdir -p "$dir/MacOS"
  cp "$bin" "$dir/MacOS/$name"
  plist "$dir/Info.plist" "$name" "dev.nautaz.browser.$suffix" 1
done
echo "$version" >"$app/Contents/Resources/VERSION"
cp THIRD_PARTY_NOTICES.md ATTRIBUTION.md "$app/Contents/Resources/"
cp LICENSE "$app/Contents/Resources/LICENSE.txt"
cat >"$app/Contents/Resources/LEEME.txt" <<EOF
Nautaz Browser $version para macOS Apple Silicon (firma ad hoc, sin notarizar).

Estado (spec 034, en validacion): el motor del navegador (Chromium) funciona como servicio desde
una terminal; la ventana de escritorio todavia no esta habilitada en macOS.
  /Applications/Nautaz.app/Contents/MacOS/Nautaz serve
  /Applications/Nautaz.app/Contents/MacOS/Nautaz cli capabilities
  /Applications/Nautaz.app/Contents/MacOS/Nautaz mcp
Gatekeeper bloquea la primera apertura (sin notarizar): clic derecho > Abrir, o
  xattr -dr com.apple.quarantine /Applications/Nautaz.app
EOF

# Ad hoc signature, inside out (framework, helpers, app); no hardened runtime yet (spec 034).
codesign --force --sign - --timestamp=none "$app/Contents/Frameworks/$framework_name"
for helper in "${helpers[@]}"; do
  codesign --force --sign - --timestamp=none "$app/Contents/Frameworks/Nautaz $helper.app"
done
codesign --force --sign - --timestamp=none "$app"
codesign --verify --deep --strict "$app"

ln -s /Applications "$stage/Applications"
dmg=$out_dir/Nautaz-$version-macos-arm64.dmg
rm -f "$dmg"
hdiutil create -volname "Nautaz Browser" -srcfolder "$stage" -ov -format UDZO "$dmg" >/dev/null
(cd "$out_dir" && shasum -a 256 "$(basename "$dmg")" >"$(basename "$dmg").sha256")
"$repo/packaging/macos/check_package.sh" "$dmg"
echo "macos: $dmg"
