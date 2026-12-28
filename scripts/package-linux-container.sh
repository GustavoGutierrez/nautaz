#!/usr/bin/env bash
# F39: build and package the Linux release inside an ubuntu:20.04 container (glibc 2.31), so the
# Nautaz binary runs on Ubuntu 20.04 and newer. Used by CI (release-linux.yml) and locally.
#
#   scripts/package-linux-container.sh [--image ubuntu:20.04] [--cache-dir DIR] [--base-binary FILE]
#       [--firefox-executor FILE] [package-linux.sh options...]
#
# --base-binary also compiles the light base (`--features window`, specs 055/057) and copies its
# executable to FILE, for scripts/package_linux_engines.py --base-binary.
#
# --firefox-executor also compiles nautaz-firefox-executor (spec 047) and copies it to FILE, for
# scripts/package_linux_engines.py --firefox-executor.
#
# Everything after the script options goes to scripts/package-linux.sh unchanged (--features,
# --out-dir, --no-build, --no-appimage, ...). The repository is bind-mounted at its own absolute
# path, so --out-dir, --cef-dir, APPIMAGETOOL and APPIMAGE_RUNTIME must be paths inside the
# repository. The cache dir (default target/ubuntu2004, also inside the repository) holds the
# container's rustup/cargo homes, its Cargo target dir, the CEF download and cmake; the host's
# target/ is never touched.
#
# Environment passed into the container: APPIMAGETOOL, APPIMAGE_RUNTIME (AppImage build, run with
# APPIMAGE_EXTRACT_AND_RUN=1 because containers have no FUSE), SOURCE_DATE_EPOCH,
# CEF_PATH (default <cache>/cef).
#
# apt runs as root inside the container; cargo and packaging run as an unprivileged user with the
# host uid/gid, so every file written to the bind mount belongs to the caller. Pinned downloads
# (rustup-init, cmake >= 3.21 for the CEF wrapper; focal ships 3.16) are sha256-verified.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
image=ubuntu:20.04
cache_dir="$root/target/ubuntu2004"
base_binary=""
firefox_executor=""

die() { echo "package-linux-container: $*" >&2; exit 1; }

while [[ $# -gt 0 ]]; do
    case "$1" in
        --image) [[ $# -ge 2 && -n "$2" ]] || die "--image needs a value"; image=$2; shift 2 ;;
        --cache-dir) [[ $# -ge 2 && -n "$2" ]] || die "--cache-dir needs a value"; cache_dir=$2; shift 2 ;;
        --base-binary) [[ $# -ge 2 && -n "$2" ]] || die "--base-binary needs a value"; base_binary=$2; shift 2 ;;
        --firefox-executor) [[ $# -ge 2 && -n "$2" ]] || die "--firefox-executor needs a value"; firefox_executor=$2; shift 2 ;;
        -h|--help) sed -n '2,27p' "$0"; exit 0 ;;
        *) break ;;
    esac
done

[[ "$(id -u)" != 0 ]] || die "run as an unprivileged user (files in the bind mount get the caller's uid)"
engine=""
for candidate in docker podman; do
    if command -v "$candidate" >/dev/null 2>&1; then engine=$candidate; break; fi
done
[[ -n "$engine" ]] || die "neither docker nor podman is available"

mkdir -p "$cache_dir"
cache_dir=$(cd "$cache_dir" && pwd)
case "$cache_dir/" in "$root"/*) ;; *) die "--cache-dir must be inside $root" ;; esac
if [[ -n "$base_binary" ]]; then
    mkdir -p "$(dirname "$base_binary")"
    base_binary=$(cd "$(dirname "$base_binary")" && pwd)/$(basename "$base_binary")
    case "$base_binary" in "$root"/*) ;; *) die "--base-binary must be inside $root" ;; esac
fi
if [[ -n "$firefox_executor" ]]; then
    mkdir -p "$(dirname "$firefox_executor")"
    firefox_executor=$(cd "$(dirname "$firefox_executor")" && pwd)/$(basename "$firefox_executor")
    case "$firefox_executor" in "$root"/*) ;; *) die "--firefox-executor must be inside $root" ;; esac
fi
for var in APPIMAGETOOL APPIMAGE_RUNTIME; do
    value=${!var:-}
    [[ -z "$value" ]] && continue
    value=$(readlink -f "$value")
    [[ -f "$value" ]] || die "$var not found: $value"
    case "$value" in "$root"/*) ;; *) die "$var must be inside $root (bind mount): $value" ;; esac
    export "$var=$value"
done
if [[ -z "${SOURCE_DATE_EPOCH:-}" ]]; then
    SOURCE_DATE_EPOCH=$(git -C "$root" log -1 --format=%ct 2>/dev/null || echo 0)
fi

# Runs as root in the container: system packages, build user, pinned toolchain downloads.
inner=$(cat <<'SH'
set -euo pipefail
export DEBIAN_FRONTEND=noninteractive
. /etc/os-release
echo "== container $PRETTY_NAME, glibc $(ldd --version | head -1 | awk '{print $NF}')" >&2

# Build tools plus the libraries libcef.so links against: ld resolves libcef's own NEEDED
# entries when linking the executable. gcc-10: the CEF wrapper is C++20 (focal's default is 9).
apt-get update -qq
apt-get install -y -qq --no-install-recommends \
    ca-certificates curl git make ninja-build python3 dpkg-dev binutils file xz-utils \
    gcc-10 g++-10 libc6-dev \
    libnss3 libnspr4 libatk1.0-0 libatk-bridge2.0-0 libatspi2.0-0 libcups2 libgbm1 \
    libxkbcommon0 libxcomposite1 libxdamage1 libxrandr2 libxfixes3 libasound2 \
    libpango-1.0-0 libcairo2 libdbus-1-3 libudev1 libexpat1 libx11-6 libxcb1 libxext6 \
    >/dev/null
update-alternatives --install /usr/bin/cc cc /usr/bin/gcc-10 100 >/dev/null
update-alternatives --install /usr/bin/c++ c++ /usr/bin/g++-10 100 >/dev/null

groupadd -o -g "$HOST_GID" builder
useradd -o -u "$HOST_UID" -g "$HOST_GID" -m -d /home/builder -s /bin/bash builder

fetch() { # url sha256 dest
    if [[ -f "$3" ]] && echo "$2  $3" | sha256sum --quiet -c - 2>/dev/null; then return; fi
    curl -fsSL --retry 3 -o "$3.part" "$1"
    echo "$2  $3.part" | sha256sum --quiet -c -
    mv "$3.part" "$3"
}
tools="$CACHE/tools"
runuser -u builder -- mkdir -p "$tools" "$CACHE/cargo" "$CACHE/rustup" "$CACHE/target"

cmake_dir="$tools/cmake-$CMAKE_VERSION-linux-x86_64"
if [[ ! -x "$cmake_dir/bin/cmake" ]]; then
    fetch "https://github.com/Kitware/CMake/releases/download/v$CMAKE_VERSION/cmake-$CMAKE_VERSION-linux-x86_64.tar.gz" \
        "$CMAKE_SHA256" "$tools/cmake.tar.gz"
    tar -xzf "$tools/cmake.tar.gz" -C "$tools"
    rm -f "$tools/cmake.tar.gz"
fi
fetch "https://static.rust-lang.org/rustup/archive/$RUSTUP_VERSION/x86_64-unknown-linux-gnu/rustup-init" \
    "$RUSTUP_SHA256" "$tools/rustup-init-$RUSTUP_VERSION"
chmod 0755 "$tools/rustup-init-$RUSTUP_VERSION"
chown -R "$HOST_UID:$HOST_GID" "$tools"

# shellcheck disable=SC2016
runuser -u builder -- env -i \
    HOME=/home/builder PATH="$CACHE/cargo/bin:$cmake_dir/bin:/usr/local/bin:/usr/bin:/bin" \
    RUSTUP_HOME="$CACHE/rustup" CARGO_HOME="$CACHE/cargo" CARGO_TARGET_DIR="$CACHE/target" \
    CARGO_TERM_COLOR="${CARGO_TERM_COLOR:-auto}" CEF_PATH="$CEF_PATH" \
    CC=gcc-10 CXX=g++-10 LIBVPX_TARGET=ubuntu-22.04_x86_64 \
    SOURCE_DATE_EPOCH="$SOURCE_DATE_EPOCH" \
    APPIMAGETOOL="$APPIMAGETOOL" APPIMAGE_RUNTIME="$APPIMAGE_RUNTIME" APPIMAGE_EXTRACT_AND_RUN=1 \
    RUST_TOOLCHAIN="$RUST_TOOLCHAIN" TOOLS="$tools" RUSTUP_VERSION="$RUSTUP_VERSION" \
    BASE_BINARY="$BASE_BINARY" FIREFOX_EXECUTOR="$FIREFOX_EXECUTOR" \
    bash -c '
set -euo pipefail
[[ -n "$APPIMAGETOOL" ]] || unset APPIMAGETOOL
[[ -n "$APPIMAGE_RUNTIME" ]] || unset APPIMAGE_RUNTIME
if ! rustup toolchain list 2>/dev/null | grep -q "^$RUST_TOOLCHAIN-"; then
    "$TOOLS/rustup-init-$RUSTUP_VERSION" -y --no-modify-path --profile minimal \
        --default-toolchain "$RUST_TOOLCHAIN" >&2
fi
rustup default "$RUST_TOOLCHAIN" >&2
cmake --version | head -1 >&2
rustc --version >&2
# third_party.py runs `cargo metadata --offline`, which needs every locked package.
cargo fetch --locked >&2
# Before the full build: both write target/release/nautaz, and --no-build repackages the last one.
if [[ -n "$BASE_BINARY" ]]; then
    cargo build --release --locked --features window >&2
    cp "$CARGO_TARGET_DIR/release/nautaz" "$BASE_BINARY"
fi
if [[ -n "$FIREFOX_EXECUTOR" ]]; then
    cargo build --release --locked -p nautaz-firefox >&2
    cp "$CARGO_TARGET_DIR/release/nautaz-firefox-executor" "$FIREFOX_EXECUTOR"
fi
exec scripts/package-linux.sh "$@"
' package-linux "$@"
SH
)

# LIBVPX_TARGET: shiguredo_libvpx only knows Ubuntu 22.04/24.04 prebuilts; the 22.04 static
# libvpx.a only references baseline glibc symbols (checked: no __isoc23_*, no *_chk >= 2.32).
"$engine" run --rm \
    -v "$root:$root" -w "$root" \
    -e HOST_UID="$(id -u)" -e HOST_GID="$(id -g)" -e CACHE="$cache_dir" \
    -e CEF_PATH="${CEF_PATH:-$cache_dir/cef}" \
    -e SOURCE_DATE_EPOCH="$SOURCE_DATE_EPOCH" \
    -e APPIMAGETOOL="${APPIMAGETOOL:-}" -e APPIMAGE_RUNTIME="${APPIMAGE_RUNTIME:-}" \
    -e CARGO_TERM_COLOR="${CARGO_TERM_COLOR:-auto}" \
    -e BASE_BINARY="$base_binary" -e FIREFOX_EXECUTOR="$firefox_executor" \
    -e RUST_TOOLCHAIN=1.93.1 \
    -e RUSTUP_VERSION=1.28.2 \
    -e RUSTUP_SHA256=20a06e644b0d9bd2fbdbfd52d42540bdde820ea7df86e92e533c073da0cdd43c \
    -e CMAKE_VERSION=3.31.6 \
    -e CMAKE_SHA256=5a1133ff103c71eb5120e2cc3de922733e7d8a26a98ae716397e8676adb367bf \
    "$image" bash -c "$inner" container "$@"
