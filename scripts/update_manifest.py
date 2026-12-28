#!/usr/bin/env python3
"""Write latest.signed.json, what an installed Nautaz reads to update itself (spec 059).

The website serves it as `https://nautaz.dev/latest.json`. It is not the unsigned latest.json
of the GitHub release, which only feeds the download page: Nautaz installs from this one, so
it is worth nothing without the signature of the release key:

    python3 scripts/update_manifest.py build --version 0.11.0 --dir DIST \\
        --repo GustavoGutierrez/nautaz --published 2026-12-28T10:00:00Z --out release.unsigned.json
    nautaz update sign-release release.unsigned.json --key KEY.json --out latest.signed.json
    nautaz update verify-release latest.signed.json
    python3 scripts/update_manifest.py check latest.signed.json --dir DIST

DIST has the packages of the release and the engine package of
`package_linux_engines.py --sign-key KEY.json`. `check` compares every file of a signed or
unsigned latest.signed.json with DIST; only `nautaz update verify-release` checks the signature.
Firefox itself is not in DIST nor in our release (spec 047): it is Mozilla's file, compared
with packaging/engines/firefox.json. This script never reads a key.
"""

from __future__ import annotations

import argparse
import base64
import json
import re
import subprocess
import sys
import tarfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import firefox_pin  # noqa: E402
import release_manifest as rm  # noqa: E402

SCHEMA = "nautaz.release/v1"
SIGNED_SCHEMA = "nautaz.release.signed/v1"
ENGINE_SIGNED_SCHEMA = "nautaz.engine.signed/v1"
PLATFORM = "linux-x86_64"
# The first version that can update itself.
MIN_COMPATIBLE = "0.11.0"

# Ids as `nautaz_update::installed::Copy::file_id` names them.
FILES = {
    "linux-deb-x86_64": r"nautaz_{V}_amd64\.deb",
    "linux-appimage-x86_64": r"nautaz-{V}-x86_64\.AppImage",
    "linux-tar-x86_64": r"nautaz-{V}-linux-x86_64\.tar\.gz",
    "linux-base-x86_64": r"nautaz-base-{V}-linux-x86_64\.tar\.gz",
    # Only the download page uses these today: Windows and macOS do not install by themselves.
    "windows-setup-x64": r"Nautaz-{V}-Setup-x64\.exe",
    "macos-dmg-arm64": r"Nautaz-{V}-macos-arm64\.dmg",
}
REQUIRED = [name for name in FILES if name.startswith("linux-")]
# In this order: Nautaz 0.11.0 only knows the first one.
ENGINES = ("chromium", "firefox")


def mozilla_file() -> dict:
    """The only file of a release that we do not publish."""
    pin = firefox_pin.load()
    return {"name": pin["file"], "url": pin["url"], "size": pin["size"], "sha256": pin["sha256"]}


def payload(document: dict, schema: str) -> dict:
    if document.get("schema") != schema:
        raise rm.ManifestError(f"schema {document.get('schema')!r} is not {schema}")
    return json.loads(base64.b64decode(document["payload"], validate=True))


def installed_size(path: Path) -> int | None:
    if path.name.endswith(".deb"):
        field = subprocess.run(["dpkg-deb", "--field", path, "Installed-Size"], capture_output=True, text=True)
        return int(field.stdout) * 1024 if field.returncode == 0 else None
    if not path.name.endswith(".tar.gz"):
        return None
    with tarfile.open(path) as archive:
        return sum(member.size for member in archive if member.isfile())


def build(version: str, repo: str, published: str, folder: Path, notes: dict, min_version: str) -> dict:
    assets = {asset["name"]: asset for asset in rm.assets_from_dir(folder)}
    base = f"https://github.com/{repo}/releases/download/v{version}/"

    def entry(name: str, size: int | None = None) -> dict:
        asset = assets.get(name)
        if asset is None:
            raise rm.ManifestError(f"{name} is not in {folder}")
        found = {"name": name, "url": base + name, "size": asset["size"], "sha256": asset["sha256"]}
        size = size if size is not None else installed_size(folder / name)
        return found if size is None else {**found, "installedSize": size}

    files = []
    for file_id, pattern in FILES.items():
        names = [name for name in assets if re.fullmatch(pattern.replace("{V}", re.escape(version)), name)]
        if names:
            files.append({"id": file_id, **entry(names[0])})
        elif file_id in REQUIRED:
            raise rm.ManifestError(f"the release has no {file_id} package of {version}")

    def engine(name: str) -> dict:
        signed = f"nautaz-engine-{name}-{version}-{PLATFORM}.signed.json"
        if signed not in assets:
            raise rm.ManifestError(f"{signed} is not in {folder}: a light copy could not update its engine")
        described = payload(json.loads((folder / signed).read_text(encoding="utf-8")), ENGINE_SIGNED_SCHEMA)
        found = (described["engine"], described["nautazVersion"], described["platform"])
        if found != (name, version, PLATFORM):
            raise rm.ManifestError(f"{signed} is for {found[0]} and Nautaz {found[1]} ({found[2]})")
        components = []
        for component in described["components"]:
            archive = component["archive"]
            size = sum(file["size"] for file in component["files"])
            if (name, component["role"]) == ("firefox", "runtime"):
                file = {**mozilla_file(), "installedSize": size}
            else:
                file = entry(archive["file"], size)
            if (file["name"], file["size"], file["sha256"]) != (archive["file"], archive["size"], archive["sha256"]):
                raise rm.ManifestError(f"{archive['file']} is not the file that {signed} describes")
            part = f"{component['role']}-{component['contentSha256'][:32]}"
            components.append({"role": component["role"], "id": part, **file})
        return {
            "engine": name,
            "platform": PLATFORM,
            "version": described["version"],
            "descriptor": entry(signed),
            "components": components,
        }

    return {
        "schema": SCHEMA,
        "product": "nautaz",
        "version": version,
        "publishedAt": published,
        "notes": {lang: notes[lang] for lang in ("en", "es")},
        "minCompatibleVersion": min_version,
        "files": files,
        "engines": [engine(name) for name in ENGINES],
    }


def check(document: dict, folder: Path) -> dict:
    """The release, after comparing each of its files with the ones in `folder`."""
    signed = document.get("schema") == SIGNED_SCHEMA
    release = payload(document, SIGNED_SCHEMA) if signed else document
    if release.get("schema") != SCHEMA:
        raise rm.ManifestError(f"schema {release.get('schema')!r} is not {SCHEMA}")
    mozilla = mozilla_file()
    listed = list(release["files"])
    for engine in release["engines"]:
        listed += [engine["descriptor"], *engine["components"]]
        if signed:
            descriptor = json.loads((folder / engine["descriptor"]["name"]).read_text(encoding="utf-8"))
            if descriptor["keyId"] != document["keyId"]:
                raise rm.ManifestError("the engine is signed with another key than the release")
    for file in listed:
        if not file["url"].startswith("https://github.com/"):
            # Of the only other origin: exactly the pinned file.
            if {key: file[key] for key in mozilla} != mozilla:
                raise rm.ManifestError(f"{file['url']} is not the file of {firefox_pin.PIN.name}")
            continue
        path = folder / file["name"]
        if not path.is_file():
            raise rm.ManifestError(f"{file['name']} is not in {folder}")
        if (path.stat().st_size, rm.sha256_of(path)) != (file["size"], file["sha256"]):
            raise rm.ManifestError(f"{file['name']} is not the file that latest.signed.json describes")
        if not file["url"].endswith(f"/v{release['version']}/{file['name']}"):
            raise rm.ManifestError(f"{file['url']} is not of version {release['version']}")
    return release


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Write or check latest.signed.json of a Nautaz release.")
    sub = parser.add_subparsers(dest="command", required=True)
    make = sub.add_parser("build", help="the latest.signed.json to sign, from the packaged files")
    make.add_argument("--version", required=True)
    make.add_argument("--dir", required=True, type=Path)
    make.add_argument("--repo", required=True, help="OWNER/NAME")
    make.add_argument("--published", required=True, help="ISO 8601 UTC")
    make.add_argument("--min-compatible", default=MIN_COMPATIBLE, help="oldest version that may update to it")
    make.add_argument("--out", required=True, type=Path)
    verify = sub.add_parser("check", help="compare a latest.signed.json with the packaged files")
    verify.add_argument("path", type=Path)
    verify.add_argument("--dir", required=True, type=Path)
    args = parser.parse_args(argv)
    root = Path(__file__).resolve().parent.parent
    try:
        if args.command == "build":
            notes = rm.notes_links(args.repo, f"v{args.version}", root)
            release = build(args.version, args.repo, args.published, args.dir, notes, args.min_compatible)
            text = json.dumps(release, indent=2, ensure_ascii=False) + "\n"
            args.out.write_text(text, encoding="utf-8")
            print(f"Wrote {args.out}: sign it with `nautaz update sign-release`")
        else:
            release = check(json.loads(args.path.read_text(encoding="utf-8")), args.dir)
            print(f"OK: {args.path} describes the files of Nautaz {release['version']}")
    except (rm.ManifestError, KeyError, OSError, ValueError) as error:
        print(f"update_manifest: {error!r}" if isinstance(error, KeyError) else f"update_manifest: {error}",
              file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
