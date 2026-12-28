#!/usr/bin/env python3
"""Print the bilingual notes of a Nautaz release (English first, then Spanish).

The notes of every version are written by hand before the release, in two
changelogs that keep the same entries in the same order:

- CHANGELOG.md     English  (Keep a Changelog, `## [X.Y.Z] - YYYY-MM-DD`)
- CHANGELOG.es.md  Spanish  (same format)

This script takes the entry of one version from each file and adds a short
"Downloads" block in both languages. The release workflow uses its output as the
GitHub release body (`gh release create --notes-file`), and fails before
publishing when either changelog has no entry for the version (`--check`, run by
the `version` job on the pull request to main).

    python3 scripts/release_notes.py 0.3.0 --repo GustavoGutierrez/nautaz > notes.md
    python3 scripts/release_notes.py 0.3.0 --check
"""

from __future__ import annotations

import argparse
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
FILES = {"en": "CHANGELOG.md", "es": "CHANGELOG.es.md"}

DOWNLOADS = {
    "en": """### Downloads

- **Linux x86_64** (Ubuntu 20.04 or newer, glibc 2.31+): `.deb` (recommended: `sudo apt install ./nautaz_{v}_amd64.deb`), AppImage and `tar.gz`.
{preview}- Every package has a `.sha256` file (`sha256sum -c`); the SBOM (CycloneDX) and the license report are attached.{latest}""",
    "es": """### Descargas

- **Linux x86_64** (Ubuntu 20.04 o posterior, glibc 2.31+): `.deb` (recomendado: `sudo apt install ./nautaz_{v}_amd64.deb`), AppImage y `tar.gz`.
{preview}- Cada paquete lleva su `.sha256` (`sha256sum -c`); se adjuntan el SBOM (CycloneDX) y el informe de licencias.{latest}""",
}

# Spec 034 (0.5.0 on): the engine runs on Windows; on macOS as a service only.
PLATFORMS_0_5 = {
    "en": "- **Windows x86_64**: per-user installer (`Nautaz-{v}-Setup-x64.exe`, recommended) and portable zip. The browser engine runs: window (`nautaz.exe`), `nautaz-cli serve` and `--service`. Unsigned: SmartScreen warns on first run.\n- **macOS Apple Silicon** (preview): `.dmg` with an ad hoc signature, not notarized. The engine runs as a service (`Nautaz.app/Contents/MacOS/Nautaz serve`); the desktop window is not enabled yet.\n",
    "es": "- **Windows x86_64**: instalador por usuario (`Nautaz-{v}-Setup-x64.exe`, recomendado) y zip portátil. El motor del navegador funciona: ventana (`nautaz.exe`), `nautaz-cli serve` y `--service`. Sin firmar: SmartScreen avisa la primera vez.\n- **macOS Apple Silicon** (vista previa): `.dmg` con firma ad hoc, sin notarizar. El motor funciona como servicio (`Nautaz.app/Contents/MacOS/Nautaz serve`); la ventana todavía no está activada.\n",
}

# Spec 055, E16 (0.12.0 on): the .deb has no browser inside.
DEB_LIGHT = {
    "en": "- **The `.deb` has no browser inside since 0.12.0.** After installing it, or updating from an earlier `.deb`, install Chromium from the window or with `nautaz engines install chromium`. Your settings and profiles are kept. The AppImage and the full `tar.gz` still include it.\n",
    "es": "- **El `.deb` ya no lleva navegador dentro desde la 0.12.0.** Después de instalarlo, o de actualizar desde un `.deb` anterior, instala Chromium desde la ventana o con `nautaz engines install chromium`. Tus ajustes y perfiles se conservan. El AppImage y el `tar.gz` completo lo siguen incluyendo.\n",
}

# Specs 055 and 059 (0.11.0 on): the light package, whose Chromium is a separate download.
LIGHT = {
    "en": "- **Linux x86_64, light** (`nautaz-base-{v}-linux-x86_64.tar.gz`): without a browser engine. Unpack it, run `bin/nautaz update setup` and then `nautaz engines install chromium`. The `nautaz-engine-chromium-*` files are what that command downloads; there is no need to fetch them by hand.\n",
    "es": "- **Linux x86_64, ligera** (`nautaz-base-{v}-linux-x86_64.tar.gz`): sin motor de navegador. Extráela, ejecuta `bin/nautaz update setup` y después `nautaz engines install chromium`. Los archivos `nautaz-engine-chromium-*` son los que descarga ese comando; no hace falta bajarlos a mano.\n",
}

# Windows and macOS packages exist since 0.2.0 (spec 028); 0.2.0-0.4.x had no engine there.
PREVIEW = {
    "en": "- **Windows x86_64** and **macOS Apple Silicon**: unsigned **preview** packages. The browser engine is not enabled there yet and answers `UNSUPPORTED_PLATFORM` (spec 034); the `cli`, `mcp`, `gherkin` and `update verify` clients do work.\n",
    "es": "- **Windows x86_64** y **macOS Apple Silicon**: paquetes de **vista previa** sin firmar. El motor del navegador todavía no está activado ahí y responde `UNSUPPORTED_PLATFORM` (spec 034); los clientes `cli`, `mcp`, `gherkin` y `update verify` sí funcionan.\n",
}

# Releases that carry latest.json (scripts/release_manifest.py).
LATEST = {
    "en": "\n- `latest.json` lists every package with its system, size and SHA-256.",
    "es": "\n- `latest.json` lista cada paquete con su sistema, tamaño y SHA-256.",
}

BUILT = {
    "en": "Built from commit `{commit}` with features `{features}`.",
    "es": "Compilado desde el commit `{commit}` con las features `{features}`.",
}

COMPARE = {"en": "Full changelog", "es": "Cambios completos"}


class NotesError(Exception):
    pass


def entries(text: str) -> list[tuple[str, str, str]]:
    """(version, heading line, body) of every `## [X.Y.Z]` entry, newest first."""
    found = []
    current = None
    lines: list[str] = []
    for line in text.splitlines():
        head = re.match(r"^## \[([^\]]+)\]", line)
        if head:
            if current:
                found.append((current[0], current[1], "\n".join(lines).strip()))
            current = (head.group(1), line)
            lines = []
        elif line.startswith("[") and "]: http" in line:
            continue  # link reference definitions at the bottom
        elif current:
            lines.append(line)
    if current:
        found.append((current[0], current[1], "\n".join(lines).strip()))
    return found


def entry(text: str, version: str) -> tuple[str, str | None]:
    """The body of `version` and the version released just before it."""
    listed = [e for e in entries(text) if e[0] != "Unreleased"]
    for index, (v, _, body) in enumerate(listed):
        if v == version:
            if not body:
                raise NotesError(f"the entry of {version} is empty")
            previous = listed[index + 1][0] if index + 1 < len(listed) else None
            return body, previous
    raise NotesError(f"no entry [{version}]")


def _numbers(version: str) -> tuple[int, ...]:
    return tuple(int(n) for n in re.match(r"(\d+)\.(\d+)\.(\d+)", version).groups())


def _platforms(lang: str, version: str) -> str:
    numbers = _numbers(version)
    if numbers >= (0, 5, 0):
        light = LIGHT[lang].format(v=version) if numbers >= (0, 11, 0) else ""
        if numbers >= (0, 12, 0):
            light = DEB_LIGHT[lang] + light
        return light + PLATFORMS_0_5[lang].format(v=version)
    return PREVIEW[lang] if numbers >= (0, 2, 0) else ""


def notes(
    version: str,
    repo: str | None,
    commit: str | None = None,
    features: str | None = None,
    latest_json: bool = False,
    root: Path = ROOT,
) -> str:
    if not re.fullmatch(r"\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?", version):
        raise NotesError(f"{version!r} is not a version X.Y.Z")
    parts = []
    for lang, file in FILES.items():
        path = root / file
        if not path.is_file():
            raise NotesError(f"{file} does not exist")
        try:
            body, previous = entry(path.read_text(encoding="utf-8"), version)
        except NotesError as error:
            raise NotesError(f"{file}: {error}") from None
        downloads = DOWNLOADS[lang].format(
            v=version,
            preview=_platforms(lang, version),
            latest=LATEST[lang] if latest_json else "",
        )
        section = [unwrap(body), "", downloads]
        if commit and features:
            section += ["", BUILT[lang].format(commit=commit[:12], features=features)]
        if repo and previous:
            section += ["", f"**{COMPARE[lang]}**: https://github.com/{repo}/compare/v{previous}...v{version}"]
        parts.append("\n".join(section))
    english, spanish = parts
    return f"{english}\n\n---\n\n## Español\n\n{_demote(spanish)}\n"


def unwrap(text: str) -> str:
    """Joins hard-wrapped lines: GitHub shows every newline of a release body as a line break."""
    out: list[str] = []
    code = False
    for line in text.splitlines():
        stripped = line.strip()
        fence = stripped.startswith("```")
        if code or fence:
            code = code != fence
            out.append(line)
            continue
        starts_block = not stripped or stripped.startswith(("#", "- ", "* ", "|", ">")) or re.match(
            r"\d+\. ", stripped
        )
        if out and out[-1].strip() and not out[-1].lstrip().startswith(("#", "```")) and not starts_block:
            out[-1] = out[-1].rstrip() + " " + stripped
        else:
            out.append(line)
    return "\n".join(out)


def _demote(text: str) -> str:
    """Spanish headings one level below its `## Español` title."""
    return re.sub(r"^(#{2,5}) ", lambda m: "#" + m.group(1) + " ", text, flags=re.M)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Bilingual release notes of a Nautaz version.")
    parser.add_argument("version")
    parser.add_argument("--repo", help="OWNER/NAME, for the compare link")
    parser.add_argument("--commit", help="the commit the packages were built from")
    parser.add_argument("--features", help="the Cargo features of the published bundle")
    parser.add_argument("--latest-json", action="store_true", help="the release carries latest.json")
    parser.add_argument("--check", action="store_true", help="only check both entries exist")
    parser.add_argument("--out", help="write here instead of stdout")
    args = parser.parse_args(argv)
    try:
        text = notes(args.version, args.repo, args.commit, args.features, args.latest_json)
    except NotesError as error:
        print(f"release_notes: {error} (write it before releasing: docs/release-linux.md)", file=sys.stderr)
        return 1
    if args.check:
        print(f"OK: CHANGELOG.md and CHANGELOG.es.md have [{args.version}]")
    elif args.out:
        Path(args.out).write_text(text, encoding="utf-8")
    else:
        sys.stdout.write(text)
    return 0


if __name__ == "__main__":
    sys.exit(main())
