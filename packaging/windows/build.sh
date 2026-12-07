#!/usr/bin/env bash
# Windows x86_64 packages of Nautaz (spec 028): portable zip and per-user NSIS installer.
#
#   packaging/windows/build.sh [--out-dir DIR] [--features F] [--cef-dir DIR] [--no-build]
#                              [--no-installer]
#
# Outputs, in --out-dir (default dist/):
#   nautaz-<V>-windows-x64.zip      portable folder nautaz-<V>-windows-x64/
#   Nautaz-<V>-Setup-x64.exe        installer (current user, no administrator)
#   and a .sha256 for each (`sha256sum -c` format).
#
# Layout (CEF >= 138 sandbox model, include/cef_sandbox_win.h):
#   nautaz.exe      = CEF bootstrap.exe (GUI) + Nautaz icon/version; loads nautaz.dll -> RunWinMain
#   nautaz-cli.exe  = CEF bootstrapc.exe (console) + icon/version; loads nautaz-cli.dll -> RunConsoleMain
#   nautaz.dll / nautaz-cli.dll: the same cdylib twice (the bootstrap loads <its own name>.dll)
#   CEF runtime next to them (libcef.dll, chrome_elf.dll, *.pak, icudtl.dat, locales/...).
#
# Build host:
#   - Windows (Git Bash, MSVC developer environment, as in the release workflow): native
#     `cargo rustc --target x86_64-pc-windows-msvc`; rcedit runs directly; NSIS from PATH or
#     "C:\Program Files (x86)\NSIS".
#   - Linux: `cargo xwin rustc` (cargo-xwin, LLVM clang-cl/lld-link/llvm-lib, ninja, cmake;
#     XWIN_ACCEPT_LICENSE=1 accepts the Windows SDK license), target dir target/xwin and CEF
#     cache target/xwin/cef so the Linux build is untouched; rcedit runs under wine; makensis.
#   Never windows-gnu: CEF only supports MSVC on Windows.
#
# The browser engine still reports UNSUPPORTED_PLATFORM on Windows (gate in bootstrap.rs,
# spec 034). Nothing here is signed.
set -euo pipefail

cd "$(dirname "$0")/../.."
repo=$PWD
target=x86_64-pc-windows-msvc
out_dir=dist
# No `recording` on Windows yet: shiguredo_libvpx's windows prebuilt uses the dynamic CRT (/MD)
# while the CEF wrapper needs the static one (/MT); fixed in spec 034.
features=desktop
cef_dir=
build=1
installer=1
while [ $# -gt 0 ]; do
  case "$1" in
    --out-dir) out_dir=$2; shift 2 ;;
    --features) features=$2; shift 2 ;;
    --cef-dir) cef_dir=$2; shift 2 ;;
    --no-build) build=0; shift ;;
    --no-installer) installer=0; shift ;;
    -h|--help) sed -n '2,30p' "$0"; exit 0 ;;
    *) echo "build.sh: unknown option $1" >&2; exit 2 ;;
  esac
done

# Windows runners may only have `python`.
python=python3
command -v "$python" >/dev/null 2>&1 || python=python

# rcedit 2.0.0 (electron/rcedit, MIT), pinned by sha256.
RCEDIT_URL=https://github.com/electron/rcedit/releases/download/v2.0.0/rcedit-x64.exe
RCEDIT_SHA256=3e7801db1a5edbec91b49a24a094aad776cb4515488ea5a4ca2289c400eade2a

version=$(cargo metadata --no-deps --format-version 1 --locked |
  "$python" -c 'import json,sys; print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"]=="nautaz"))')
[ -n "$version" ] || { echo "build.sh: no version for package nautaz" >&2; exit 1; }
# Windows version resources want four numbers.
numbers="${version%%-*}.0"

windows_host=0
[ "${OS:-}" = "Windows_NT" ] && windows_host=1

if [ "$windows_host" = 1 ]; then
  target_dir=${CARGO_TARGET_DIR:-target}
  cargo_cmd=(cargo rustc)
  # In a Visual Studio environment (msvc-dev-cmd) rustc calls `link.exe` from PATH, and Git
  # Bash puts its coreutils `link` first. Point cargo at MSVC's linker explicitly.
  if [ -n "${VCToolsInstallDir:-}" ] && [ -z "${CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER:-}" ]; then
    msvc_link="$(cygpath -u "$VCToolsInstallDir")/bin/Hostx64/x64/link.exe"
    [ -f "$msvc_link" ] || { echo "build.sh: MSVC linker not found at $msvc_link" >&2; exit 1; }
    export CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER="$msvc_link"
  fi
else
  target_dir=${CARGO_TARGET_DIR:-target/xwin}
  cargo_cmd=(cargo xwin rustc)
  export CEF_PATH=${CEF_PATH:-$repo/target/xwin/cef}
  if [ -d /usr/lib/llvm-20/bin ]; then
    export PATH="/usr/lib/llvm-20/bin:$PATH"
  fi
fi
tools_dir=$target_dir/packaging-tools
mkdir -p "$tools_dir"
tools_dir=$(cd "$tools_dir" && pwd)
release_dir=$target_dir/$target/release

if [ "$build" = 1 ]; then
  # The CEF wrapper is built with /MT (cef-dll-sys): the DLL takes the static CRT as well, so
  # it needs no VC++ Redistributable.
  export CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS="-C target-feature=+crt-static ${CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS:-}"
  "${cargo_cmd[@]}" --locked --release --target "$target" --target-dir "$target_dir" \
    --features "$features" --lib --crate-type cdylib
fi
dll=$release_dir/nautaz.dll
[ -f "$dll" ] || { echo "build.sh: $dll not found (build first or drop --no-build)" >&2; exit 1; }

# The CEF distribution the DLL was built against (cef-dll-sys prints it as metadata).
if [ -z "$cef_dir" ]; then
  output=$(ls -t "$release_dir"/build/cef-dll-sys-*/output 2>/dev/null | head -n 1 || true)
  [ -n "$output" ] || { echo "build.sh: no cef-dll-sys build output; pass --cef-dir" >&2; exit 1; }
  cef_dir=$(sed -n 's/^cargo::\{0,1\}:\{0,1\}metadata=CEF_DIR=//p' "$output" | tail -n 1)
fi
[ -f "$cef_dir/libcef.dll" ] || { echo "build.sh: $cef_dir has no libcef.dll" >&2; exit 1; }
cef_version=$("$python" -c 'import json,sys; print(json.load(open(sys.argv[1]))["name"])' "$cef_dir/archive.json" 2>/dev/null || echo unknown)

# rcedit: cached, sha256-verified; under wine on Linux.
rcedit=$tools_dir/rcedit-x64.exe
mkdir -p "$tools_dir"
if ! echo "$RCEDIT_SHA256  $rcedit" | sha256sum --quiet -c - >/dev/null 2>&1; then
  curl -fsSL --retry 3 -o "$rcedit" "$RCEDIT_URL"
  echo "$RCEDIT_SHA256  $rcedit" | sha256sum --quiet -c -
fi
run_rcedit() {
  if [ "$windows_host" = 1 ]; then
    "$rcedit" "$@"
  else
    command -v wine >/dev/null || { echo "build.sh: wine is needed to run rcedit on Linux" >&2; exit 1; }
    WINEPREFIX=${WINEPREFIX:-$tools_dir/wine} WINEDEBUG=-all WINEDLLOVERRIDES="mscoree,mshtml=" \
      wine "$rcedit" "$@"
  fi
}

name=nautaz-$version-windows-x64
stage_root=$target_dir/packaging/windows
stage=$stage_root/$name
rm -rf "$stage_root"
mkdir -p "$stage/locales" "$out_dir"

# CEF runtime: required files are fatal, optional ones are copied when present.
required=(libcef.dll chrome_elf.dll icudtl.dat resources.pak chrome_100_percent.pak
  chrome_200_percent.pak v8_context_snapshot.bin)
optional=(d3dcompiler_47.dll dxcompiler.dll dxil.dll vk_swiftshader.dll vk_swiftshader_icd.json
  vulkan-1.dll libEGL.dll libGLESv2.dll)
for file in "${required[@]}"; do
  [ -f "$cef_dir/$file" ] || { echo "build.sh: CEF file $file missing in $cef_dir" >&2; exit 1; }
  cp "$cef_dir/$file" "$stage/"
done
for file in "${optional[@]}"; do
  if [ -f "$cef_dir/$file" ]; then cp "$cef_dir/$file" "$stage/"; fi
done
cp "$cef_dir"/locales/*.pak "$stage/locales/"
cp "$cef_dir/CREDITS.html" "$stage/"

# Launchers and the DLL twice (bootstrap.exe loads nautaz.dll, bootstrapc.exe nautaz-cli.dll).
cp "$cef_dir/bootstrap.exe" "$stage/nautaz.exe"
cp "$cef_dir/bootstrapc.exe" "$stage/nautaz-cli.exe"
cp "$dll" "$stage/nautaz.dll"
cp "$dll" "$stage/nautaz-cli.dll"
# Same manifest the cef crate's bundler writes (build_util/win/cef-app.exe.manifest); the
# bootstrap also embeds an equivalent one, which Windows prefers.
cef_pkg=$(cargo metadata --format-version 1 --locked --filter-platform "$target" |
  "$python" -c 'import json,os,sys; print(next(os.path.dirname(p["manifest_path"]) for p in json.load(sys.stdin)["packages"] if p["name"]=="cef"))')
manifest=$cef_pkg/src/build_util/win/cef-app.exe.manifest
[ -f "$manifest" ] || { echo "build.sh: $manifest not found" >&2; exit 1; }
cp "$manifest" "$stage/nautaz.exe.manifest"
cp "$manifest" "$stage/nautaz-cli.exe.manifest"

for exe in nautaz nautaz-cli; do
  description="Nautaz Browser"
  [ "$exe" = nautaz-cli ] && description="Nautaz Browser (console)"
  run_rcedit "$stage/$exe.exe" \
    --set-icon packaging/windows/nautaz.ico \
    --set-file-version "$numbers" \
    --set-product-version "$version" \
    --set-version-string ProductName "Nautaz Browser" \
    --set-version-string FileDescription "$description" \
    --set-version-string CompanyName "Nautaz" \
    --set-version-string LegalCopyright "Copyright (c) 2026 Ing. Gustavo Gutierrez. All rights reserved." \
    --set-version-string InternalName "$exe" \
    --set-version-string OriginalFilename "$exe.exe" \
    --set-version-string FileVersion "$version" \
    --set-version-string ProductVersion "$version"
done

echo "$version" >"$stage/VERSION"
cp THIRD_PARTY_NOTICES.md ATTRIBUTION.md "$stage/"
cp LICENSE "$stage/LICENSE.txt"
cat >"$stage/LEEME.txt" <<EOF
Nautaz Browser $version para Windows x86_64 (sin firmar).

Estado: este paquete compila y se instala, pero el motor del navegador todavia no esta
habilitado en Windows: la ventana y "nautaz-cli serve" responden UNSUPPORTED_PLATFORM hasta la
spec 034 (ejecucion real, firma y notarizacion). Los clientes puros funcionan:
  nautaz-cli.exe cli <comando> --socket \\\\.\\pipe\\nautaz-<usuario>
  nautaz-cli.exe mcp
  nautaz-cli.exe gherkin <archivo.feature>
  nautaz-cli.exe update verify <manifiesto> <artefacto> --pubkey <clave>

nautaz.exe     ventana (subsistema GUI)
nautaz-cli.exe terminal (subsistema consola)
PolyForm Strict License 1.0.0, uso no comercial (LICENSE.txt). CEF: $cef_version.
Avisos y licencias de terceros: ATTRIBUTION.md, THIRD_PARTY_NOTICES.md y CREDITS.html (Chromium).
EOF

# Portable zip: sorted entries, fixed timestamp (SOURCE_DATE_EPOCH or the last commit).
epoch=${SOURCE_DATE_EPOCH:-$(git log -1 --format=%ct 2>/dev/null || echo 315532800)}
zip_path=$out_dir/$name.zip
"$python" - "$stage_root" "$name" "$zip_path" "$epoch" <<'PY'
import os, sys, time, zipfile
root, name, out, epoch = sys.argv[1], sys.argv[2], sys.argv[3], int(sys.argv[4])
stamp = time.gmtime(max(epoch, 315532800))[:6]
paths = []
for base, dirs, files in os.walk(os.path.join(root, name)):
    dirs.sort()
    for file in sorted(files):
        paths.append(os.path.join(base, file))
with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as archive:
    for path in paths:
        arc = os.path.relpath(path, root).replace(os.sep, "/")
        info = zipfile.ZipInfo(arc, stamp)
        info.compress_type = zipfile.ZIP_DEFLATED
        info.external_attr = 0o644 << 16
        with open(path, "rb") as handle:
            archive.writestr(info, handle.read(), compresslevel=9)
PY
"$python" packaging/windows/check_package.py "$zip_path" >/dev/null

outputs=("$zip_path")
if [ "$installer" = 1 ]; then
  # Explicit file lists so the uninstaller removes what was installed and nothing else.
  lists=$stage_root/nsis
  mkdir -p "$lists"
  setup=$out_dir/Nautaz-$version-Setup-x64.exe
  abs() { (cd "$(dirname "$1")" && echo "$PWD/$(basename "$1")"); }
  out_abs=$(abs "$setup")
  stage_abs=$(cd "$stage" && pwd)
  lists_abs=$(cd "$lists" && pwd)
  icon_abs=$repo/packaging/windows/nautaz.ico
  sep=/
  if [ "$windows_host" = 1 ]; then
    # NSIS on Windows wants native paths with backslashes.
    out_abs=$(cygpath -w "$out_abs")
    stage_abs=$(cygpath -w "$stage_abs")
    lists_abs=$(cygpath -w "$lists_abs")
    icon_abs=$(cygpath -w "$icon_abs")
    sep="\\"
  fi
  "$python" - "$stage" "$lists" "$stage_abs" "$sep" <<'PY'
import os, sys
stage, out, source_root, sep = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4]
dirs, files = set(), []
for base, subdirs, names in os.walk(stage):
    subdirs.sort()
    rel = os.path.relpath(base, stage)
    parts = [] if rel == "." else rel.replace(os.sep, "/").split("/")
    if parts:
        dirs.add("\\".join(parts))
    for name in sorted(names):
        files.append((parts, name))
with open(os.path.join(out, "install.nsh"), "w", encoding="utf-8") as handle:
    current = None
    for parts, name in files:
        if parts != current:
            handle.write('  SetOutPath "$INSTDIR' + "".join("\\" + p for p in parts) + '"\n')
            current = parts
        handle.write('  File "' + sep.join([source_root, *parts, name]) + '"\n')
    handle.write('  SetOutPath "$INSTDIR"\n')
with open(os.path.join(out, "uninstall.nsh"), "w", encoding="utf-8") as handle:
    for parts, name in files:
        handle.write('  Delete "$INSTDIR\\' + "\\".join([*parts, name]) + '"\n')
    for rel in sorted(dirs, key=lambda d: d.count("\\"), reverse=True):
        handle.write('  RMDir "$INSTDIR\\' + rel + '"\n')
PY
  makensis_bin=makensis
  if ! command -v makensis >/dev/null 2>&1 && [ -x "/c/Program Files (x86)/NSIS/makensis.exe" ]; then
    makensis_bin="/c/Program Files (x86)/NSIS/makensis.exe"
  fi
  # As -D arguments, so that MSYS does not rewrite them.
  MSYS2_ARG_CONV_EXCL='*' "$makensis_bin" -V2 -NOCD \
    "-DAPP_VERSION=$version" "-DAPP_NUMBERS=$numbers" "-DOUT_FILE=$out_abs" \
    "-DLISTS=$lists_abs" "-DICON=$icon_abs" "-DSEP=$sep" packaging/windows/nautaz.nsi
  outputs+=("$setup")
fi

for file in "${outputs[@]}"; do
  (cd "$(dirname "$file")" && sha256sum -- "$(basename "$file")" >"$(basename "$file").sha256")
done
echo "windows: ${outputs[*]}"
