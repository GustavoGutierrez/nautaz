#!/usr/bin/env python3
"""Write latest.json, the public download index of a Nautaz release.

Every GitHub release carries a `latest.json` asset, so

    https://github.com/GustavoGutierrez/nautaz/releases/latest/download/latest.json

always describes the newest published version: which version it is, when it was
published, where its release notes are and, for each package, its system,
architecture, format, URL, size and SHA-256, whether it is the recommended
package of its system and whether that system is stable or a preview.

It is the same idea as Gafira's latest.json (a manifest of the latest installers
by key, with size and SHA-256), but it is NOT signed and nothing installs from
it: it feeds the download section of nautaz.dev and anyone who wants to script a
download. Updates of an installed Nautaz go through the signed manifest
`nautaz.update/v1` (F46, `nautaz update verify|apply`), which this file does not
replace. A download picked from latest.json is still checked with its SHA-256.

The release workflow (release-linux.yml, job `publish`) builds it from the
packaged files:

    python3 scripts/release_manifest.py build --version 0.3.0 --dir dist \\
        --repo GustavoGutierrez/nautaz --published 2026-12-07T00:04:04Z --out dist/latest.json

For a release that is already published (the fallback copy of the website, or a
release that predates this script), read its assets from GitHub with `gh`:

    python3 scripts/release_manifest.py github --tag v0.3.0 --notes-ref main \\
        --repo GustavoGutierrez/nautaz --out website/data/latest.fallback.json

`check` validates a file against the schema.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import re
import subprocess
import sys
from pathlib import Path

SCHEMA = "nautaz.latest/v1"
PAGE = "https://nautaz.dev/#download"
VERSION_RE = r"\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?"
SHA256_RE = re.compile(r"^[0-9a-f]{64}$")

# Engine status per system. Spec 034 (0.5.0): the browser engine runs on Windows (window,
# serve, --service); on macOS it runs as a service only, the desktop window is not enabled yet.
STABLE = "stable"
PREVIEW = "preview"

# The packages of a release, in the order the index lists them, by the names the
# release workflow gives them. `recommended` marks the one package per system a
# download page offers first.
PACKAGES = [
    {
        "id": "linux-deb-x86_64",
        "os": "linux",
        "arch": "x86_64",
        "kind": "deb",
        "pattern": r"nautaz_(?P<v>{V})_amd64\.deb",
        "recommended": True,
        "status": STABLE,
        "required": True,
    },
    {
        "id": "linux-appimage-x86_64",
        "os": "linux",
        "arch": "x86_64",
        "kind": "appimage",
        "pattern": r"nautaz-(?P<v>{V})-x86_64\.AppImage",
        "recommended": False,
        "status": STABLE,
        "required": True,
    },
    {
        "id": "linux-tar-x86_64",
        "os": "linux",
        "arch": "x86_64",
        "kind": "tar.gz",
        "pattern": r"nautaz-(?P<v>{V})-linux-x86_64\.tar\.gz",
        "recommended": False,
        "status": STABLE,
        "required": True,
    },
    {
        "id": "windows-setup-x64",
        "os": "windows",
        "arch": "x86_64",
        "kind": "setup",
        "pattern": r"Nautaz-(?P<v>{V})-Setup-x64\.exe",
        "recommended": True,
        "status": STABLE,
        "required": True,
    },
    {
        "id": "windows-zip-x64",
        "os": "windows",
        "arch": "x86_64",
        "kind": "zip",
        "pattern": r"nautaz-(?P<v>{V})-windows-x64\.zip",
        "recommended": False,
        "status": STABLE,
        "required": True,
    },
    {
        # The macOS job may fail without blocking a release (release-linux.yml).
        "id": "macos-dmg-arm64",
        "os": "macos",
        "arch": "arm64",
        "kind": "dmg",
        "pattern": r"Nautaz-(?P<v>{V})-macos-arm64\.dmg",
        "recommended": True,
        "status": PREVIEW,
        "required": False,
    },
]

# Supply-chain documents attached to every release.
EXTRAS = [
    {"id": "sbom", "kind": "cyclonedx", "pattern": r"nautaz-(?P<v>{V})-sbom\.cdx\.json"},
    {"id": "licenses", "kind": "markdown", "pattern": r"nautaz-(?P<v>{V})-THIRD_PARTY_LICENSES\.md"},
]

PLATFORMS = {
    "linux": {"status": STABLE, "engine": "supported"},
    "windows": {"status": STABLE, "engine": "supported"},
    "macos": {"status": PREVIEW, "engine": "service", "reason": "desktop window not enabled yet"},
}


class ManifestError(Exception):
    """A release that cannot be described."""


def _match(pattern: str, name: str, version: str) -> bool:
    return re.fullmatch(pattern.format(V=re.escape(version)), name) is not None


def read_sidecar(text: str, name: str) -> str | None:
    """The SHA-256 a `sha256sum` line gives for `name` (text or `*binary` mode)."""
    for line in text.splitlines():
        parts = line.split()
        if len(parts) == 2 and parts[1].lstrip("*") == name and SHA256_RE.match(parts[0].lower()):
            return parts[0].lower()
    return None


def changelog_anchor(heading: str) -> str:
    """GitHub's anchor of a Markdown heading: `[0.3.0] - 2026-12-06` -> `030---2026-12-06`."""
    text = heading.strip().lstrip("#").strip().lower()
    text = re.sub(r"[^\w\- ]", "", text)
    return text.replace(" ", "-")


def changelog_heading(path: Path, version: str) -> str | None:
    if not path.is_file():
        return None
    for line in path.read_text(encoding="utf-8").splitlines():
        if line.startswith(f"## [{version}]"):
            return line
    return None


def notes_links(repo: str, tag: str, root: Path, ref: str | None = None) -> dict:
    """Release page plus the changelog entry of the version in each language.

    The changelogs are read at `ref` (the tag by default; releases older than the
    changelogs need a branch that has them).
    """
    version = tag[1:]
    links = {"release": f"https://github.com/{repo}/releases/tag/{tag}"}
    for lang, file in (("en", "CHANGELOG.md"), ("es", "CHANGELOG.es.md")):
        url = f"https://github.com/{repo}/blob/{ref or tag}/{file}"
        heading = changelog_heading(root / file, version)
        links[lang] = f"{url}#{changelog_anchor(heading)}" if heading else url
    return links


def manifest_of(version: str, repo: str, published: str, assets: list[dict], notes: dict) -> dict:
    """The index of one release.

    `assets` holds the release's files as {name, size, sha256, url?}; a missing url
    is the standard download URL of the tag.
    """
    if not re.fullmatch(VERSION_RE, version):
        raise ManifestError(f"{version!r} is not a version X.Y.Z")
    if not re.fullmatch(r"[\w.-]+/[\w.-]+", repo):
        raise ManifestError(f"{repo!r} is not OWNER/NAME")
    tag = f"v{version}"
    base = f"https://github.com/{repo}/releases/download/{tag}/"

    def entry(asset: dict) -> dict:
        size = int(asset["size"])
        if size <= 0:
            raise ManifestError(f"{asset['name']} is empty")
        digest = (asset.get("sha256") or "").lower()
        if not SHA256_RE.match(digest):
            raise ManifestError(f"{asset['name']} has no SHA-256")
        url = asset.get("url") or base + asset["name"]
        if not url.startswith("https://"):
            raise ManifestError(f"{url} is not HTTPS")
        return {"name": asset["name"], "url": url, "size": size, "sha256": digest}

    files = []
    for package in PACKAGES:
        found = [a for a in assets if _match(package["pattern"], a["name"], version)]
        if not found:
            if package["required"]:
                raise ManifestError(f"the release has no {package['id']} package of {version}")
            continue
        files.append(
            {
                "id": package["id"],
                "os": package["os"],
                "arch": package["arch"],
                "kind": package["kind"],
                **entry(found[0]),
                "recommended": package["recommended"],
                "status": package["status"],
            }
        )
    extras = []
    for extra in EXTRAS:
        found = [a for a in assets if _match(extra["pattern"], a["name"], version)]
        if found:
            extras.append({"id": extra["id"], "kind": extra["kind"], **entry(found[0])})

    present = {f["os"] for f in files}
    return {
        "schema": SCHEMA,
        "product": "nautaz",
        "version": version,
        "tag": tag,
        "published": published,
        "notes": notes,
        "page": PAGE,
        "platforms": {os: dict(info) for os, info in PLATFORMS.items() if os in present},
        "files": files,
        "extras": extras,
    }


def validate(manifest: dict) -> list[str]:
    """Problems of a latest.json; empty when it is valid."""
    problems = []
    if manifest.get("schema") != SCHEMA:
        problems.append(f"schema is not {SCHEMA}")
    version = manifest.get("version", "")
    if not re.fullmatch(VERSION_RE, str(version)):
        problems.append("version is not X.Y.Z")
    if manifest.get("tag") != f"v{version}":
        problems.append("tag is not v<version>")
    if not re.fullmatch(r"\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z", str(manifest.get("published", ""))):
        problems.append("published is not an ISO 8601 UTC time")
    for key in ("release", "en", "es"):
        if not str(manifest.get("notes", {}).get(key, "")).startswith("https://"):
            problems.append(f"notes.{key} is not an HTTPS URL")
    files = manifest.get("files", [])
    ids = [f.get("id") for f in files]
    if len(ids) != len(set(ids)):
        problems.append("repeated file ids")
    for f in files + manifest.get("extras", []):
        name = f.get("name", "?")
        if not str(f.get("url", "")).startswith("https://"):
            problems.append(f"{name}: url is not HTTPS")
        if not isinstance(f.get("size"), int) or f["size"] <= 0:
            problems.append(f"{name}: size is not a positive integer")
        if not SHA256_RE.match(str(f.get("sha256", ""))):
            problems.append(f"{name}: sha256 is not 64 hex digits")
    for os_name in {f.get("os") for f in files}:
        recommended = [f for f in files if f.get("os") == os_name and f.get("recommended")]
        if len(recommended) != 1:
            problems.append(f"{os_name}: {len(recommended)} recommended packages, expected 1")
        status = manifest.get("platforms", {}).get(os_name, {}).get("status")
        if status not in (STABLE, PREVIEW):
            problems.append(f"{os_name}: platform status missing")
        if any(f.get("status") != status for f in files if f.get("os") == os_name):
            problems.append(f"{os_name}: file status differs from the platform status")
    if "linux" not in {f.get("os") for f in files}:
        problems.append("no Linux package")
    return problems


def sha256_of(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


def assets_from_dir(folder: Path) -> list[dict]:
    """The files of `folder` with their size and SHA-256; a `.sha256` next to a file must agree."""
    assets = []
    for path in sorted(folder.iterdir()):
        if not path.is_file() or path.name.endswith(".sha256") or path.name in ("latest.json", "latest.signed.json"):
            continue
        digest = sha256_of(path)
        sidecar = path.with_name(path.name + ".sha256")
        if sidecar.is_file():
            said = read_sidecar(sidecar.read_text(encoding="utf-8"), path.name)
            if said != digest:
                raise ManifestError(f"{sidecar.name} does not match {path.name}")
        assets.append({"name": path.name, "size": path.stat().st_size, "sha256": digest})
    return assets


def assets_from_github(repo: str, tag: str) -> tuple[list[dict], str]:
    """The assets and publication time of a published release, through `gh api`."""
    out = subprocess.run(
        ["gh", "api", f"repos/{repo}/releases/tags/{tag}"],
        check=True,
        capture_output=True,
        text=True,
    ).stdout
    release = json.loads(out)
    assets = []
    for asset in release["assets"]:
        digest = asset.get("digest") or ""
        assets.append(
            {
                "name": asset["name"],
                "size": asset["size"],
                "url": asset["browser_download_url"],
                "sha256": digest.removeprefix("sha256:"),
            }
        )
    return assets, release["published_at"]


def write(manifest: dict, out: str) -> None:
    problems = validate(manifest)
    if problems:
        raise ManifestError("; ".join(problems))
    target = Path(out)
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_text(json.dumps(manifest, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    print(f"Wrote {out}: Nautaz {manifest['version']}, {len(manifest['files'])} packages")


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Write or check latest.json of a Nautaz release.")
    sub = parser.add_subparsers(dest="command", required=True)
    build = sub.add_parser("build", help="from the packaged files of a folder (release workflow)")
    build.add_argument("--version", required=True)
    build.add_argument("--dir", required=True)
    build.add_argument("--repo", required=True, help="OWNER/NAME")
    build.add_argument("--published", required=True, help="ISO 8601 UTC, e.g. 2026-12-07T00:04:04Z")
    build.add_argument("--out", required=True)
    github = sub.add_parser("github", help="from a release already published on GitHub (needs gh)")
    github.add_argument("--tag", required=True)
    github.add_argument("--repo", required=True)
    github.add_argument("--out", required=True)
    github.add_argument("--notes-ref", help="branch or tag whose changelogs to link (default: the tag)")
    check = sub.add_parser("check", help="validate a latest.json")
    check.add_argument("path")
    args = parser.parse_args(argv)
    root = Path(__file__).resolve().parent.parent
    try:
        if args.command == "build":
            assets = assets_from_dir(Path(args.dir))
            notes = notes_links(args.repo, f"v{args.version}", root)
            write(manifest_of(args.version, args.repo, args.published, assets, notes), args.out)
        elif args.command == "github":
            if not re.fullmatch(f"v{VERSION_RE}", args.tag):
                raise ManifestError(f"{args.tag} is not a tag vX.Y.Z")
            assets, published = assets_from_github(args.repo, args.tag)
            notes = notes_links(args.repo, args.tag, root, args.notes_ref)
            write(manifest_of(args.tag[1:], args.repo, published, assets, notes), args.out)
        else:
            problems = validate(json.loads(Path(args.path).read_text(encoding="utf-8")))
            if problems:
                raise ManifestError("; ".join(problems))
            print(f"OK: {args.path}")
    except ManifestError as error:
        print(f"release_manifest: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
