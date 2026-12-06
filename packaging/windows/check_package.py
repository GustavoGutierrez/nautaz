#!/usr/bin/env python3
"""Structural check of the Windows package of Nautaz (spec 028).

    python3 packaging/windows/check_package.py <nautaz-V-windows-x64.zip | staged dir>
    python3 packaging/windows/check_package.py --pe <file.dll|file.exe>

Checks, without running anything (the engine is gated on Windows until spec 034):

- every required file is present (CEF runtime, launchers, DLLs, manifests, locales);
- `nautaz.dll` and `nautaz-cli.dll` are identical, export `RunWinMain` and `RunConsoleMain`
  and import `libcef.dll`;
- `nautaz.exe` / `nautaz-cli.exe` are x86-64 PE files of the GUI / console subsystem whose
  version resource no longer says "CEF Bootstrap Application".

Pure standard library (Python 3.8+): the same script runs on Linux and on the Windows runner.
`--pe` prints the exports, imports and subsystem of one file (evidence for the spec).
"""

from __future__ import annotations

import hashlib
import json
import struct
import sys
import zipfile
from pathlib import Path

REQUIRED = [
    "nautaz.exe",
    "nautaz.dll",
    "nautaz-cli.exe",
    "nautaz-cli.dll",
    "nautaz.exe.manifest",
    "nautaz-cli.exe.manifest",
    "libcef.dll",
    "chrome_elf.dll",
    "icudtl.dat",
    "resources.pak",
    "chrome_100_percent.pak",
    "chrome_200_percent.pak",
    "v8_context_snapshot.bin",
    "locales/en-US.pak",
    "locales/es.pak",
    "VERSION",
    "LEEME.txt",
    "LICENSE.txt",
    "ATTRIBUTION.md",
    "THIRD_PARTY_NOTICES.md",
    "CREDITS.html",
]
# Shipped when the CEF distribution has them (CEF 154 dropped libEGL/libGLESv2).
OPTIONAL = [
    "d3dcompiler_47.dll",
    "dxcompiler.dll",
    "dxil.dll",
    "vk_swiftshader.dll",
    "vk_swiftshader_icd.json",
    "vulkan-1.dll",
    "libEGL.dll",
    "libGLESv2.dll",
]
SUBSYSTEMS = {2: "windows-gui", 3: "windows-console"}


class PeError(Exception):
    pass


def parse_pe(data: bytes) -> dict:
    """Machine, subsystem, exported names and imported DLLs of a PE32+ image."""
    if data[:2] != b"MZ":
        raise PeError("not an MZ image")
    pe = struct.unpack_from("<I", data, 0x3C)[0]
    if data[pe : pe + 4] != b"PE\0\0":
        raise PeError("no PE signature")
    machine, sections, _, _, _, opt_size, _ = struct.unpack_from("<HHIIIHH", data, pe + 4)
    opt = pe + 24
    if struct.unpack_from("<H", data, opt)[0] != 0x20B:
        raise PeError("not PE32+")
    subsystem = struct.unpack_from("<H", data, opt + 68)[0]
    count = struct.unpack_from("<I", data, opt + 108)[0]
    dirs = [struct.unpack_from("<II", data, opt + 112 + 8 * i) for i in range(count)]
    table = opt + opt_size
    layout = []
    for i in range(sections):
        base = table + 40 * i
        vsize, vaddr, rsize, raddr = struct.unpack_from("<IIII", data, base + 8)
        layout.append((vaddr, max(vsize, rsize), raddr))

    def offset(rva: int) -> int:
        for vaddr, size, raddr in layout:
            if vaddr <= rva < vaddr + size:
                return rva - vaddr + raddr
        raise PeError(f"RVA {rva:#x} outside the sections")

    def cstr(rva: int) -> str:
        start = offset(rva)
        return data[start : data.index(b"\0", start)].decode("ascii", "replace")

    exports: list[str] = []
    if count > 0 and dirs[0][0]:
        exp = offset(dirs[0][0])
        names, name_table = struct.unpack_from("<I", data, exp + 24)[0], struct.unpack_from(
            "<I", data, exp + 32
        )[0]
        for i in range(names):
            exports.append(cstr(struct.unpack_from("<I", data, offset(name_table) + 4 * i)[0]))
    imports: list[str] = []
    if count > 1 and dirs[1][0]:
        desc = offset(dirs[1][0])
        while True:
            fields = struct.unpack_from("<IIIII", data, desc)
            if not any(fields):
                break
            imports.append(cstr(fields[3]))
            desc += 20
    delay: list[str] = []
    if count > 13 and dirs[13][0]:
        desc = offset(dirs[13][0])
        while True:
            fields = struct.unpack_from("<IIIIIIII", data, desc)
            if not any(fields):
                break
            delay.append(cstr(fields[1]))
            desc += 32
    return {
        "machine": "x86-64" if machine == 0x8664 else hex(machine),
        "subsystem": SUBSYSTEMS.get(subsystem, str(subsystem)),
        "exports": sorted(exports),
        "imports": sorted(imports, key=str.lower),
        "delayImports": sorted(delay, key=str.lower),
    }


def load(source: Path) -> tuple[dict[str, bytes | None], str]:
    """Relative path -> bytes (only the files this check reads) and the root folder name."""
    files: dict[str, bytes | None] = {}
    wanted = {"nautaz.exe", "nautaz.dll", "nautaz-cli.exe", "nautaz-cli.dll", "VERSION"}
    if source.is_dir():
        root = source.name
        for path in sorted(source.rglob("*")):
            if path.is_file():
                rel = path.relative_to(source).as_posix()
                files[rel] = path.read_bytes() if rel in wanted else None
        return files, root
    with zipfile.ZipFile(source) as archive:
        names = [n for n in archive.namelist() if not n.endswith("/")]
        roots = {n.split("/", 1)[0] for n in names}
        if len(roots) != 1:
            raise SystemExit(f"FAIL: the zip must have one top folder, found {sorted(roots)}")
        root = roots.pop()
        for name in names:
            rel = name.split("/", 1)[1]
            files[rel] = archive.read(name) if rel in wanted else None
    return files, root


def check(source: Path) -> int:
    files, root = load(source)
    failures: list[str] = []
    for rel in REQUIRED:
        if rel not in files:
            failures.append(f"missing required file {rel}")
    optional = [rel for rel in OPTIONAL if rel in files]
    report: dict = {"package": source.name, "root": root, "files": len(files), "optional": optional}
    dlls = {}
    for name in ("nautaz.dll", "nautaz-cli.dll"):
        data = files.get(name)
        if not data:
            continue
        info = parse_pe(data)
        dlls[name] = hashlib.sha256(data).hexdigest()
        for export in ("RunWinMain", "RunConsoleMain"):
            if export not in info["exports"]:
                failures.append(f"{name} does not export {export}")
        if "libcef.dll" not in [i.lower() for i in info["imports"] + info["delayImports"]]:
            failures.append(f"{name} does not import libcef.dll")
        report[name] = {"exports": info["exports"], "imports": info["imports"]}
    if len(set(dlls.values())) > 1:
        failures.append("nautaz.dll and nautaz-cli.dll differ")
    for name, subsystem in (("nautaz.exe", "windows-gui"), ("nautaz-cli.exe", "windows-console")):
        data = files.get(name)
        if not data:
            continue
        info = parse_pe(data)
        if info["machine"] != "x86-64" or info["subsystem"] != subsystem:
            failures.append(f"{name} is {info['machine']} {info['subsystem']}, want x86-64 {subsystem}")
        text = data.decode("utf-16-le", "ignore") + data[1:].decode("utf-16-le", "ignore")
        if "CEF Bootstrap Application" in text:
            failures.append(f"{name} still carries the CEF Bootstrap version resource")
        if "Nautaz Browser" not in text:
            failures.append(f"{name} has no Nautaz version resource")
        report[name] = {"subsystem": info["subsystem"]}
    version = files.get("VERSION")
    if version is not None:
        report["version"] = version.decode().strip()
        if not root.startswith(f"nautaz-{report['version']}-windows-x64"):
            failures.append(f"root folder {root} does not match VERSION {report['version']}")
    print(json.dumps(report, indent=2))
    for failure in failures:
        print(f"FAIL: {failure}", file=sys.stderr)
    if not failures:
        print(f"OK: {len(REQUIRED)} required files, {len(optional)} optional, exports and imports checked")
    return 1 if failures else 0


def main(argv: list[str]) -> int:
    if len(argv) == 2 and argv[0] == "--pe":
        print(json.dumps(parse_pe(Path(argv[1]).read_bytes()), indent=2))
        return 0
    if len(argv) != 1:
        print(__doc__, file=sys.stderr)
        return 2
    return check(Path(argv[0]))


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
