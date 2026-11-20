#!/usr/bin/env bash
# F39: fail if any ELF in the Linux packages needs a glibc newer than the supported baseline.
#
#   scripts/check-glibc.sh [--max 2.31] FILE...
#
# FILE is a bundle .tar.gz, a .deb, an ELF file (e.g. the AppImage, whose outer ELF is the static
# type2 runtime) or a directory. Every ELF found is checked with `objdump -T`: the highest
# GLIBC_x.y version it references must be <= --max (default 2.31, Ubuntu 20.04). Prints one line
# per ELF with its maximum and exits 1 on any violation.
set -euo pipefail

max=2.31
inputs=()
while [[ $# -gt 0 ]]; do
    case "$1" in
        --max) [[ $# -ge 2 ]] || { echo "check-glibc: --max needs a value" >&2; exit 2; }; max=$2; shift 2 ;;
        -h|--help) sed -n '2,9p' "$0"; exit 0 ;;
        *) inputs+=("$1"); shift ;;
    esac
done
[[ ${#inputs[@]} -gt 0 ]] || { echo "usage: check-glibc.sh [--max 2.31] FILE..." >&2; exit 2; }
command -v objdump >/dev/null || { echo "check-glibc: objdump (binutils) not found" >&2; exit 2; }

work=$(mktemp -d "${TMPDIR:-/tmp}/nautaz-glibc.XXXXXX")
trap 'rm -rf "$work"' EXIT

is_elf() { [[ -f "$1" && ! -L "$1" && "$(head -c 4 "$1" | od -An -tx1 | tr -d ' \n')" == 7f454c46 ]]; }

checked=0
bad=0
check_file() {
    local file=$1 label=$2 need
    is_elf "$file" || return 0
    need=$(objdump -T "$file" 2>/dev/null | grep -oE 'GLIBC_[0-9]+(\.[0-9]+)+' | sed 's/^GLIBC_//' | sort -Vu | tail -1 || true)
    checked=$((checked + 1))
    if [[ -z "$need" ]]; then
        echo "ok    -      $label"
    elif [[ "$(printf '%s\n%s\n' "$need" "$max" | sort -V | tail -1)" == "$max" ]]; then
        echo "ok    $need  $label"
    else
        echo "FAIL  $need  $label (max allowed $max)"
        bad=$((bad + 1))
    fi
}
check_tree() {
    local dir=$1 prefix=$2 file
    while IFS= read -r -d '' file; do
        check_file "$file" "$prefix${file#"$dir"/}"
    done < <(find "$dir" -type f -print0 | sort -z)
}

n=0
for input in "${inputs[@]}"; do
    n=$((n + 1))
    case "$input" in
        *.tar.gz|*.tgz)
            mkdir -p "$work/$n"
            tar -xzf "$input" -C "$work/$n"
            check_tree "$work/$n" "$(basename "$input"):" ;;
        *.deb)
            mkdir -p "$work/$n"
            dpkg-deb -x "$input" "$work/$n"
            check_tree "$work/$n" "$(basename "$input"):" ;;
        *)
            if [[ -d "$input" ]]; then
                check_tree "$input" "$input/"
            elif is_elf "$input"; then
                check_file "$input" "$input"
            else
                echo "check-glibc: not an archive, directory or ELF: $input" >&2
                exit 2
            fi ;;
    esac
done

echo "check-glibc: $checked ELF files, $bad above GLIBC_$max"
[[ $checked -gt 0 ]] || { echo "check-glibc: no ELF files found" >&2; exit 1; }
[[ $bad == 0 ]]
