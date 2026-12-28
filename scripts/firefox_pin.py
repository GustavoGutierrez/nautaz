#!/usr/bin/env python3
"""The Firefox that Nautaz installs: Mozilla's own archive, never repacked (spec 047).

    python3 scripts/firefox_pin.py fetch DIR    # downloads it once, checks it, prints its path
    python3 scripts/firefox_pin.py check FILE

`packaging/engines/firefox.json` is the only place that names the version. How to change it:
docs/release-linux.md, "Cambiar la versión de Firefox".
"""

from __future__ import annotations

import hashlib
import json
import re
import subprocess
import sys
from pathlib import Path

PIN = Path(__file__).resolve().parent.parent / "packaging/engines/firefox.json"
RELEASES = "https://archive.mozilla.org/pub/firefox/releases/"


class PinError(Exception):
    pass


def load(path: Path = PIN) -> dict:
    pin = json.loads(path.read_text(encoding="utf-8"))
    version = pin["version"]
    if not re.fullmatch(r"[0-9]+(\.[0-9]+)+(esr)?", version) or not re.fullmatch(r"[0-9]{14}", pin["buildId"]):
        raise PinError(f"{path}: the version or the build id is not one of Firefox")
    # The installed Nautaz only downloads from here (crates/nautaz-download/src/origin.rs).
    if pin["url"] != f"{RELEASES}{version}/linux-x86_64/en-US/firefox-{version}.tar.xz":
        raise PinError(f"{path}: the address is not the one of Firefox {version} at Mozilla")
    if not re.fullmatch(r"[0-9a-f]{64}", pin["sha256"]) or not 0 < pin["size"] < 1 << 30:
        raise PinError(f"{path}: the size or the SHA-256 is not valid")
    return {**pin, "file": pin["url"].rsplit("/", 1)[1]}


def check(archive: Path, pin: dict) -> None:
    size = archive.stat().st_size
    digest = hashlib.sha256()
    with archive.open("rb") as handle:
        while chunk := handle.read(1 << 20):
            digest.update(chunk)
    if (size, digest.hexdigest()) != (pin["size"], pin["sha256"]):
        raise PinError(f"{archive} is not the Firefox {pin['version']} of {PIN.name}")


def fetch(folder: Path, pin: dict) -> Path:
    folder.mkdir(parents=True, exist_ok=True)
    target = folder / pin["file"]
    if target.is_file():
        try:
            check(target, pin)
            return target
        except PinError:
            target.unlink()
    part = target.with_name(target.name + ".part")
    subprocess.run(
        ["curl", "-fsS", "--proto", "=https", "--retry", "3", "--max-filesize", str(pin["size"]), "-o", part, pin["url"]],
        check=True,
    )
    check(part, pin)
    part.rename(target)
    return target


def main(argv: list[str]) -> int:
    if len(argv) != 2 or argv[0] not in ("fetch", "check"):
        print(__doc__, file=sys.stderr)
        return 2
    try:
        pin = load()
        if argv[0] == "fetch":
            print(fetch(Path(argv[1]), pin))
        else:
            check(Path(argv[1]), pin)
    except (PinError, OSError, KeyError, ValueError, subprocess.CalledProcessError) as error:
        print(f"firefox_pin: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
