#!/usr/bin/env bash
# F39: reproducible Linux bundle (.tar.gz) and .deb for Nautaz.
#
#   scripts/package-linux.sh [--features desktop,recording] [--version V] [--out-dir DIR]
#                            [--cef-dir DIR] [--no-build] [--no-strip] [--no-deb] [--no-appimage]
#                            [--sign-key KEY.json --min-compatible V [--url-base URL]]
#
# Builds `cargo build --release --locked --features <features>` (unless --no-build; default
# `desktop,recording`: native window + headless/serve/cli/mcp from the same binary), stages
# nautaz-<V>-linux-x86_64/ with the binary, the CEF runtime, launcher, health check, licenses,
# SBOM, desktop entry, icons, BUNDLE-MANIFEST.json and SHA256SUMS, then writes a deterministic
# tar.gz (sorted entries, uid/gid 0, mtime = SOURCE_DATE_EPOCH, gzip -n) and, if dpkg-deb
# exists, a .deb installing to /opt/nautaz with /usr/bin/nautaz, /usr/bin/nautaz-healthcheck,
# the .desktop file and hicolor icons, plus nautaz-<V>-x86_64.AppImage when appimagetool is
# available (APPIMAGETOOL / PATH; APPIMAGE_RUNTIME for an offline runtime, see
# scripts/package-appimage.sh). With --sign-key it also writes the signed F46 manifest.
#
# CARGO_TARGET_DIR is honored (scripts/package-linux-container.sh builds in target/ubuntu2004).
# SOURCE_DATE_EPOCH defaults to the last commit time. Never runs anything as root; the .deb
# marks chrome-sandbox setuid root through dpkg-deb --root-owner-group only.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

features=desktop,recording
version=""
out_dir="$root/dist"
cef_dir=""
build=1
strip_cef=1
make_deb=1
make_appimage=1
sign_key=""
min_compatible=""
url_base=""
maintainer=${NAUTAZ_DEB_MAINTAINER:-"Nautaz Maintainers <release@nautaz.invalid>"}

die() { echo "package-linux: $*" >&2; exit 1; }
need_value() { [[ $# -ge 2 && -n "$2" ]] || die "$1 needs a value"; }

while [[ $# -gt 0 ]]; do
    case "$1" in
        --features) need_value "$@"; features=$2; shift 2 ;;
        --version) need_value "$@"; version=$2; shift 2 ;;
        --out-dir) need_value "$@"; out_dir=$2; shift 2 ;;
        --cef-dir) need_value "$@"; cef_dir=$2; shift 2 ;;
        --no-build) build=0; shift ;;
        --no-strip) strip_cef=0; shift ;;
        --no-deb) make_deb=0; shift ;;
        --no-appimage) make_appimage=0; shift ;;
        --sign-key) need_value "$@"; sign_key=$2; shift 2 ;;
        --min-compatible) need_value "$@"; min_compatible=$2; shift 2 ;;
        --url-base) need_value "$@"; url_base=$2; shift 2 ;;
        -h|--help) sed -n '2,19p' "$0"; exit 0 ;;
        *) die "unknown option $1" ;;
    esac
done

[[ "$(uname -s)-$(uname -m)" == "Linux-x86_64" ]] || die "only Linux x86_64 is packaged here"
[[ "$(id -u)" != 0 ]] || die "do not package as root"
# desktop and recording imply cef-engine (Cargo.toml).
[[ ",$features," =~ ,(cef-engine|recording|desktop), ]] || die "--features must include cef-engine (or desktop/recording)"
[[ -z "$sign_key" || -n "$min_compatible" ]] || die "--sign-key needs --min-compatible"

cargo_version=$(cargo metadata --no-deps --format-version 1 --locked |
    python3 -c 'import json,sys; print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"]=="nautaz"))')
version=${version:-$cargo_version}
platform=linux-x86_64
name="nautaz-$version-$platform"

if [[ -z "${SOURCE_DATE_EPOCH:-}" ]]; then
    SOURCE_DATE_EPOCH=$(git log -1 --format=%ct 2>/dev/null || echo 0)
fi
export SOURCE_DATE_EPOCH
export TZ=UTC LC_ALL=C

if [[ $build == 1 ]]; then
    echo "== cargo build --release --locked --features $features" >&2
    cargo build --release --locked --features "$features"
fi
target_dir=${CARGO_TARGET_DIR:-$root/target}
binary="$target_dir/release/nautaz"
[[ -x "$binary" ]] || die "missing $binary (build first or drop --no-build)"

if [[ -z "$cef_dir" ]]; then
    # The CEF distribution cef-dll-sys linked against (printed by its build script).
    output=$(find "$target_dir/release/build" -maxdepth 2 -path '*/cef-dll-sys-*/output' -printf '%T@ %p\n' 2>/dev/null |
        sort -n | tail -1 | cut -d' ' -f2-)
    [[ -n "$output" ]] && cef_dir=$(sed -n 's/^cargo::metadata=CEF_DIR=//p' "$output" | tail -1)
fi
[[ -n "$cef_dir" && -f "$cef_dir/archive.json" && -f "$cef_dir/libcef.so" ]] ||
    die "CEF distribution not found; pass --cef-dir (directory with archive.json and libcef.so)"

mkdir -p "$out_dir"
out_dir=$(cd "$out_dir" && pwd)
stage_root="$out_dir/stage"
stage="$stage_root/$name"
rm -rf "$stage_root"
mkdir -p "$stage"/{bin,lib/nautaz/locales,share/doc/nautaz,share/nautaz/apparmor,share/applications}

echo "== staging $name from $cef_dir" >&2
install -m 0755 "$binary" "$stage/lib/nautaz/nautaz"
cef_files=(libcef.so chrome-sandbox chrome_100_percent.pak chrome_200_percent.pak resources.pak
    icudtl.dat v8_context_snapshot.bin libvk_swiftshader.so libvulkan.so.1 vk_swiftshader_icd.json)
for file in "${cef_files[@]}"; do
    [[ -f "$cef_dir/$file" ]] || die "CEF file missing: $cef_dir/$file"
    mode=0644
    case "$file" in *.so|*.so.*|chrome-sandbox) mode=0755 ;; esac
    install -m "$mode" "$cef_dir/$file" "$stage/lib/nautaz/$file"
done
install -m 0644 "$cef_dir"/locales/*.pak "$stage/lib/nautaz/locales/"
libcef_sha256_original=$(sha256sum "$cef_dir/libcef.so" | cut -d' ' -f1)
strip_tool=""
if [[ $strip_cef == 1 ]]; then
    strip_tool=$(command -v strip) || die "strip not found (or pass --no-strip)"
    "$strip_tool" --strip-debug "$stage/lib/nautaz/libcef.so"
fi

install -m 0755 packaging/linux/nautaz "$stage/bin/nautaz"
install -m 0755 packaging/linux/nautaz-healthcheck "$stage/bin/nautaz-healthcheck"
install -m 0755 packaging/linux/install-sandbox.sh "$stage/install-sandbox.sh"
install -m 0644 packaging/linux/LEEME.md "$stage/share/doc/nautaz/LEEME.md"
install -m 0644 LICENSE "$stage/share/doc/nautaz/LICENSE"
install -m 0644 ATTRIBUTION.md "$stage/share/doc/nautaz/ATTRIBUTION.md"
install -m 0644 THIRD_PARTY_NOTICES.md "$stage/share/doc/nautaz/THIRD_PARTY_NOTICES.md"
install -m 0644 "$cef_dir/CREDITS.html" "$stage/share/doc/nautaz/CREDITS.html"
install -m 0644 "$cef_dir/archive.json" "$stage/share/nautaz/cef-archive.json"
install -m 0644 packaging/linux/deb/apparmor-profile "$stage/share/nautaz/apparmor/opt.nautaz.lib.nautaz.nautaz"
# Desktop entry and hicolor icons: the SVG master (scalable) plus exact-size PNG renders of it
# (docs/manual-marca/assets, regenerated with inkscape); the .deb copies them to /usr/share.
install -m 0644 packaging/linux/nautaz.desktop "$stage/share/applications/nautaz.desktop"
icon_sizes=(16 22 24 32 48 64 128 256 512)
for size in "${icon_sizes[@]}"; do
    icon_dir="$stage/share/icons/hicolor/${size}x${size}/apps"
    mkdir -p "$icon_dir"
    install -m 0644 "docs/manual-marca/assets/nautaz-icono-$size.png" "$icon_dir/nautaz.png"
done
mkdir -p "$stage/share/icons/hicolor/scalable/apps"
install -m 0644 docs/manual-marca/assets/nautaz-icono.svg "$stage/share/icons/hicolor/scalable/apps/nautaz.svg"
printf '%s\n' "$version" > "$stage/VERSION"
chmod 0644 "$stage/VERSION"

echo "== SBOM and license report" >&2
python3 scripts/third_party.py sbom --features "$features" --cef-dir "$cef_dir" --version "$version" \
    --out "$stage/share/nautaz/sbom.cdx.json"
python3 scripts/third_party.py licenses --features "$features" --cef-dir "$cef_dir" --version "$version" \
    --out "$stage/share/doc/nautaz/THIRD_PARTY_LICENSES.md"
chmod 0644 "$stage/share/nautaz/sbom.cdx.json" "$stage/share/doc/nautaz/THIRD_PARTY_LICENSES.md"

commit=$(git rev-parse HEAD 2>/dev/null || echo unknown)
# shellcheck disable=SC1091 # build host os-release, recorded in BUNDLE-MANIFEST.json
build_os=$( (. /etc/os-release && echo "$PRETTY_NAME") 2>/dev/null || uname -sr)
dirty=false
[[ -z "$(git status --porcelain --untracked-files=no 2>/dev/null)" ]] || dirty=true
NAUTAZ_STAGE="$stage" NAUTAZ_VERSION="$version" NAUTAZ_FEATURES="$features" NAUTAZ_COMMIT="$commit" \
NAUTAZ_DIRTY="$dirty" NAUTAZ_BUILD_OS="$build_os" NAUTAZ_RUSTC="$(rustc --version)" NAUTAZ_STRIP="${strip_tool:+$("$strip_tool" --version | head -1)}" \
NAUTAZ_LIBCEF_ORIGINAL="$libcef_sha256_original" NAUTAZ_CEF_DIR="$cef_dir" python3 - <<'PY'
import hashlib, json, os, pathlib, re
stage = pathlib.Path(os.environ["NAUTAZ_STAGE"])
cef_dir = pathlib.Path(os.environ["NAUTAZ_CEF_DIR"])
version_h = (cef_dir / "include" / "cef_version.h").read_text() if (cef_dir / "include").is_dir() else ""
match = re.search(r'#define CEF_VERSION "([^"]+)"', version_h)
files = []
for path in sorted(p for p in stage.rglob("*") if p.is_file()):
    data = path.read_bytes()
    files.append({
        "path": path.relative_to(stage).as_posix(),
        "size": len(data),
        "mode": oct(path.stat().st_mode & 0o7777),
        "sha256": hashlib.sha256(data).hexdigest(),
    })
manifest = {
    "schema": "nautaz.bundle/v1",
    "product": "nautaz",
    "version": os.environ["NAUTAZ_VERSION"],
    "platform": "linux-x86_64",
    "sourceDateEpoch": int(os.environ["SOURCE_DATE_EPOCH"]),
    "build": {
        "command": f"cargo build --release --locked --features {os.environ['NAUTAZ_FEATURES']}",
        "features": os.environ["NAUTAZ_FEATURES"].split(","),
        "commit": os.environ["NAUTAZ_COMMIT"],
        "dirty": os.environ["NAUTAZ_DIRTY"] == "true",
        "rustc": os.environ["NAUTAZ_RUSTC"],
        "os": os.environ["NAUTAZ_BUILD_OS"],
    },
    "cef": {
        "version": match.group(1) if match else None,
        "archive": json.loads((cef_dir / "archive.json").read_text()),
        "libcefSha256Original": os.environ["NAUTAZ_LIBCEF_ORIGINAL"],
        "libcefStripped": bool(os.environ["NAUTAZ_STRIP"]),
        "strip": os.environ["NAUTAZ_STRIP"] or None,
    },
    "sandbox": {
        "helper": "lib/nautaz/chrome-sandbox",
        "tarball": "not setuid: user namespaces, or `sudo ./install-sandbox.sh`",
        "deb": "root:root 4755 + AppArmor userns profile on AppArmor 4",
    },
    "files": files,
}
(stage / "BUNDLE-MANIFEST.json").write_text(json.dumps(manifest, indent=2) + "\n")
sums = [f"{f['sha256']}  {f['path']}" for f in files]
sums.append(f"{hashlib.sha256((stage / 'BUNDLE-MANIFEST.json').read_bytes()).hexdigest()}  BUNDLE-MANIFEST.json")
(stage / "SHA256SUMS").write_text("\n".join(sorted(sums, key=lambda s: s.split('  ', 1)[1])) + "\n")
PY
chmod 0644 "$stage/BUNDLE-MANIFEST.json" "$stage/SHA256SUMS"
find "$stage_root" -type d -exec chmod 0755 {} +
find "$stage_root" -exec touch -h -d "@$SOURCE_DATE_EPOCH" {} +

tarball="$out_dir/$name.tar.gz"
echo "== $tarball" >&2
tar --sort=name --format=gnu --owner=0 --group=0 --numeric-owner --mtime="@$SOURCE_DATE_EPOCH" \
    -C "$stage_root" -cf - "$name" | gzip -n -6 > "$tarball"
(cd "$out_dir" && sha256sum "$name.tar.gz" > "$name.tar.gz.sha256")

deb=""
if [[ $make_deb == 1 ]] && command -v dpkg-deb >/dev/null 2>&1; then
    debroot="$out_dir/deb-stage"
    rm -rf "$debroot"
    mkdir -p "$debroot/DEBIAN" "$debroot/opt" "$debroot/usr/bin" "$debroot/usr/share/doc/nautaz" \
        "$debroot/usr/share/applications"
    cp -a "$stage" "$debroot/opt/nautaz"
    # Setuid fallback for systems without unprivileged user namespaces; owner root via
    # --root-owner-group, so nothing here runs as root.
    chmod 4755 "$debroot/opt/nautaz/lib/nautaz/chrome-sandbox"
    ln -s /opt/nautaz/bin/nautaz "$debroot/usr/bin/nautaz"
    ln -s /opt/nautaz/bin/nautaz-healthcheck "$debroot/usr/bin/nautaz-healthcheck"
    install -m 0644 "$stage/share/applications/nautaz.desktop" "$debroot/usr/share/applications/nautaz.desktop"
    cp -a "$stage/share/icons" "$debroot/usr/share/icons"
    printf 'Nautaz %s. Copyright (c) 2026 Ing. Gustavo Gutierrez. PolyForm Strict License 1.0.0: uso no comercial; uso comercial con licencia aparte (/opt/nautaz/share/doc/nautaz/LICENSE). Avisos y licencias de terceros: /opt/nautaz/share/doc/nautaz/\n' "$version" \
        > "$debroot/usr/share/doc/nautaz/copyright"
    installed_kb=$(du -sk --apparent-size "$debroot/opt" "$debroot/usr" | awk '{s+=$1} END {print s}')
    cef_version=$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["cef"]["version"])' "$stage/BUNDLE-MANIFEST.json")
    sed -e "s|@VERSION@|$version|" -e "s|@MAINTAINER@|$maintainer|" \
        -e "s|@INSTALLED_SIZE@|$installed_kb|" -e "s|@CEF_VERSION@|$cef_version|" \
        packaging/linux/deb/control.in > "$debroot/DEBIAN/control"
    install -m 0755 packaging/linux/deb/postinst "$debroot/DEBIAN/postinst"
    install -m 0755 packaging/linux/deb/postrm "$debroot/DEBIAN/postrm"
    chmod 0644 "$debroot/DEBIAN/control" "$debroot/usr/share/doc/nautaz/copyright"
    find "$debroot" -type d -exec chmod 0755 {} +
    find "$debroot" -exec touch -h -d "@$SOURCE_DATE_EPOCH" {} +
    deb="$out_dir/nautaz_${version}_amd64.deb"
    echo "== $deb" >&2
    dpkg-deb --root-owner-group -Zgzip -z6 --build "$debroot" "$deb" >&2
    (cd "$out_dir" && sha256sum "$(basename "$deb")" > "$(basename "$deb").sha256")
    rm -rf "$debroot"
elif [[ $make_deb == 1 ]]; then
    echo "package-linux: dpkg-deb not found, skipping .deb" >&2
fi

update=""
if [[ -n "$sign_key" ]]; then
    url="$name.tar.gz"
    [[ -z "$url_base" ]] || url="${url_base%/}/$name.tar.gz"
    "$binary" update manifest --artifact "$tarball" --version "$version" --min-compatible "$min_compatible" \
        --platform "$platform" --url "$url" --out "$out_dir/$name.update-manifest.json" >/dev/null
    "$binary" update sign "$out_dir/$name.update-manifest.json" --key "$sign_key" \
        --out "$out_dir/$name.update.json" >/dev/null
    update="$out_dir/$name.update.json"
fi

appimage=""
if [[ $make_appimage == 1 ]]; then
    if [[ -n "${APPIMAGETOOL:-}" ]] || command -v appimagetool >/dev/null 2>&1; then
        appimage="$out_dir/nautaz-$version-x86_64.AppImage"
        echo "== $appimage" >&2
        rm -f "$appimage"
        scripts/package-appimage.sh "$stage" --out "$appimage" >/dev/null
        (cd "$out_dir" && sha256sum "$(basename "$appimage")" > "$(basename "$appimage").sha256")
    else
        echo "package-linux: appimagetool not found (APPIMAGETOOL), skipping .AppImage" >&2
    fi
fi

rm -rf "$stage_root"
python3 - "$tarball" "$deb" "$update" "$version" "$features" "$appimage" <<'PY'
import hashlib, json, os, sys
tarball, deb, update, version, features, appimage = sys.argv[1:]
def describe(path):
    if not path:
        return None
    with open(path, "rb") as handle:
        digest = hashlib.sha256(handle.read()).hexdigest()
    return {"path": path, "size": os.path.getsize(path), "sha256": digest}
print(json.dumps({"version": version, "features": features.split(","),
                  "tarball": describe(tarball), "deb": describe(deb), "appimage": describe(appimage),
                  "update": describe(update)}))
PY
