#!/usr/bin/env python3
"""Unit tests of release_manifest.py, update_manifest.py and release_notes.py.

    python3 -B -m unittest discover -s scripts -p 'test_release_tools.py'
"""

from __future__ import annotations

import base64
import hashlib
import io
import json
import shutil
import subprocess
import sys
import tarfile
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import firefox_pin as fp  # noqa: E402
import release_manifest as rm  # noqa: E402
import release_notes as rn  # noqa: E402
import update_manifest as um  # noqa: E402

REPO = "GustavoGutierrez/nautaz"
NOTES = {"release": "https://x/r", "en": "https://x/en", "es": "https://x/es"}


def asset(name: str, size: int = 10) -> dict:
    return {"name": name, "size": size, "sha256": hashlib.sha256(name.encode()).hexdigest()}


def release(version: str = "0.3.0", mac: bool = True) -> list[dict]:
    names = [
        f"nautaz_{version}_amd64.deb",
        f"nautaz-{version}-x86_64.AppImage",
        f"nautaz-{version}-linux-x86_64.tar.gz",
        f"Nautaz-{version}-Setup-x64.exe",
        f"nautaz-{version}-windows-x64.zip",
        f"nautaz-{version}-sbom.cdx.json",
        f"nautaz-{version}-THIRD_PARTY_LICENSES.md",
    ]
    if mac:
        names.append(f"Nautaz-{version}-macos-arm64.dmg")
    return [asset(n) for n in names] + [asset(n + ".sha256") for n in names[:3]]


class ManifestTests(unittest.TestCase):
    def build(self, assets, version="0.3.0"):
        return rm.manifest_of(version, REPO, "2026-12-07T00:04:04Z", assets, NOTES)

    def test_full_release_lists_every_package_once_with_one_recommended_per_system(self):
        manifest = self.build(release())
        self.assertEqual(rm.validate(manifest), [])
        self.assertEqual(
            [f["id"] for f in manifest["files"]],
            [
                "linux-deb-x86_64",
                "linux-appimage-x86_64",
                "linux-tar-x86_64",
                "windows-setup-x64",
                "windows-zip-x64",
                "macos-dmg-arm64",
            ],
        )
        recommended = {f["os"]: f["kind"] for f in manifest["files"] if f["recommended"]}
        self.assertEqual(recommended, {"linux": "deb", "windows": "setup", "macos": "dmg"})
        self.assertEqual(
            manifest["files"][0]["url"],
            "https://github.com/GustavoGutierrez/nautaz/releases/download/v0.3.0/nautaz_0.3.0_amd64.deb",
        )
        self.assertEqual([e["id"] for e in manifest["extras"]], ["sbom", "licenses"])

    def test_windows_is_stable_macos_is_a_service_only_preview(self):
        # Spec 034 (0.5.0): the engine runs on Windows; macOS runs it as a service only.
        manifest = self.build(release())
        status = {f["os"]: f["status"] for f in manifest["files"]}
        self.assertEqual(status, {"linux": "stable", "windows": "stable", "macos": "preview"})
        self.assertEqual(manifest["platforms"]["windows"]["engine"], "supported")
        self.assertEqual(manifest["platforms"]["macos"]["engine"], "service")
        self.assertEqual(manifest["platforms"]["linux"]["engine"], "supported")

    def test_release_without_macos_is_still_valid(self):
        manifest = self.build(release(mac=False))
        self.assertEqual(rm.validate(manifest), [])
        self.assertNotIn("macos", manifest["platforms"])

    def test_missing_required_package_fails(self):
        assets = [a for a in release() if not a["name"].endswith(".deb")]
        with self.assertRaises(rm.ManifestError):
            self.build(assets)

    def test_packages_of_another_version_do_not_count(self):
        with self.assertRaises(rm.ManifestError):
            self.build(release("0.2.0"))

    def test_bad_digest_or_size_fails(self):
        assets = release()
        assets[0]["sha256"] = "abc"
        with self.assertRaises(rm.ManifestError):
            self.build(assets)
        assets = release()
        assets[0]["size"] = 0
        with self.assertRaises(rm.ManifestError):
            self.build(assets)

    def test_validate_reports_a_second_recommended_package(self):
        manifest = self.build(release())
        manifest["files"][1]["recommended"] = True
        self.assertTrue(any("recommended" in p for p in rm.validate(manifest)))

    def test_sidecar_in_text_and_binary_mode(self):
        digest = "a" * 64
        self.assertEqual(rm.read_sidecar(f"{digest}  f.deb\n", "f.deb"), digest)
        self.assertEqual(rm.read_sidecar(f"{digest} *f.exe\n", "f.exe"), digest)
        self.assertIsNone(rm.read_sidecar(f"{digest}  other\n", "f.exe"))

    def test_changelog_anchor_matches_github(self):
        self.assertEqual(rm.changelog_anchor("## [0.3.0] - 2026-12-06"), "030---2026-12-06")

    def test_assets_from_dir_checks_the_sidecars(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            (folder / "nautaz_0.3.0_amd64.deb").write_bytes(b"deb")
            good = hashlib.sha256(b"deb").hexdigest()
            (folder / "nautaz_0.3.0_amd64.deb.sha256").write_text(f"{good}  nautaz_0.3.0_amd64.deb\n")
            (folder / "latest.json").write_text("{}")
            assets = rm.assets_from_dir(folder)
            self.assertEqual(assets, [{"name": "nautaz_0.3.0_amd64.deb", "size": 3, "sha256": good}])
            (folder / "nautaz_0.3.0_amd64.deb.sha256").write_text(f"{'0' * 64}  nautaz_0.3.0_amd64.deb\n")
            with self.assertRaises(rm.ManifestError):
                rm.assets_from_dir(folder)

    def test_fallback_copy_of_the_website_is_valid(self):
        path = Path(__file__).resolve().parent.parent / "website" / "data" / "latest.fallback.json"
        if path.is_file():
            self.assertEqual(rm.validate(json.loads(path.read_text(encoding="utf-8"))), [])


CHANGELOG = """# Changelog

## [Unreleased]

## [0.5.0] - 2026-12-07

Engine on Windows.

## [0.2.0] - 2026-12-06

Two features,
wrapped over two lines.

### Added

- One thing that is
  wrapped.
  - nested

## [0.1.5] - 2026-11-20

First.

[0.2.0]: https://example.invalid
"""


class NotesTests(unittest.TestCase):
    def test_entry_and_previous_version(self):
        body, previous = rn.entry(CHANGELOG, "0.2.0")
        self.assertTrue(body.startswith("Two features,"))
        self.assertEqual(previous, "0.1.5")
        self.assertEqual(rn.entry(CHANGELOG, "0.1.5"), ("First.", None))
        with self.assertRaises(rn.NotesError):
            rn.entry(CHANGELOG, "9.9.9")

    def test_unwrap_joins_paragraphs_and_bullets_but_keeps_nested_items(self):
        body, _ = rn.entry(CHANGELOG, "0.2.0")
        self.assertEqual(
            rn.unwrap(body),
            "Two features, wrapped over two lines.\n\n### Added\n\n- One thing that is wrapped.\n  - nested",
        )

    def test_unwrap_keeps_code_blocks_line_by_line(self):
        block = "Run this:\n\n```bash\nnautaz engines install chromium\nnautaz engines list\n```\n\n"
        self.assertEqual(rn.unwrap(block + "After\nit."), block + "After it.")

    def notes(self, version: str, es: str | None = CHANGELOG, latest: bool = False) -> str:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "CHANGELOG.md").write_text(CHANGELOG)
            if es is not None:
                (root / "CHANGELOG.es.md").write_text(es)
            return rn.notes(version, REPO, "0123456789abcdef", "desktop", latest, root=root)

    def test_english_first_then_spanish_with_demoted_headings(self):
        text = self.notes("0.2.0", latest=True)
        english, spanish = text.split("\n---\n")
        self.assertIn("### Added", english)
        self.assertIn("## Español", spanish)
        self.assertIn("#### Added", spanish)
        self.assertIn("compare/v0.1.5...v0.2.0", english)
        self.assertIn("`0123456789ab`", english)
        self.assertIn("UNSUPPORTED_PLATFORM", english)
        self.assertIn("latest.json", english)

    def test_from_0_5_0_windows_runs_the_engine_and_macos_as_a_service(self):
        text = self.notes("0.5.0", latest=True)
        english, spanish = text.split("\n---\n")
        self.assertNotIn("UNSUPPORTED_PLATFORM", english)
        self.assertIn("Windows x86_64", english)
        self.assertIn("serve", english)
        self.assertIn("ventana", spanish)

    def test_from_0_12_0_the_notes_say_first_that_the_deb_has_no_browser(self):
        changelog = CHANGELOG.replace("## [0.5.0]", "## [0.12.0] - 2027-01-02\n\nLight.\n\n## [0.11.0] - 2026-12-27\n\nX.\n\n## [0.5.0]")
        with tempfile.TemporaryDirectory() as tmp:
            for name in rn.FILES.values():
                (Path(tmp) / name).write_text(changelog)
            text = rn.notes("0.12.0", REPO, root=Path(tmp))
            older = rn.notes("0.11.0", REPO, root=Path(tmp))
        for part in text.split("\n---\n"):
            self.assertIn("nautaz engines install chromium", part)
            self.assertLess(part.index("0.12.0.**"), part.index("nautaz-base"))
        self.assertNotIn("0.12.0", older)

    def test_releases_before_0_2_0_mention_no_windows_or_macos(self):
        text = self.notes("0.1.5")
        self.assertNotIn("Windows", text)
        self.assertNotIn("compare/", text)
        self.assertNotIn("latest.json", text)

    def test_missing_spanish_entry_fails(self):
        with self.assertRaises(rn.NotesError):
            self.notes("0.2.0", es="# Registro\n\n## [0.1.5] - 2026-11-20\n\nPrimera.\n")
        with self.assertRaises(rn.NotesError):
            self.notes("0.2.0", es=None)

    def test_repository_changelogs_have_every_published_version(self):
        root = Path(__file__).resolve().parent.parent
        for version in ("0.1.5", "0.2.0", "0.3.0"):
            rn.notes(version, REPO, root=root)


class UpdateManifestTests(unittest.TestCase):
    """Spec 059 (A11): the latest.signed.json that installed copies trust."""

    VERSION = "0.12.0"

    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.dir = Path(temp.name)
        for name in (f"nautaz_{self.VERSION}_amd64.deb", f"nautaz-{self.VERSION}-x86_64.AppImage"):
            (self.dir / name).write_bytes(name.encode())
        self.tar(f"nautaz-{self.VERSION}-linux-x86_64.tar.gz")
        self.tar(f"nautaz-base-{self.VERSION}-linux-x86_64.tar.gz")
        self.engine(self.VERSION)
        self.firefox()

    def tar(self, name: str) -> dict:
        with tarfile.open(self.dir / name, "w:gz") as archive:
            member = tarfile.TarInfo("n/file")
            member.size = 5000
            archive.addfile(member, io.BytesIO(bytes(5000)))
        return {"file": name, "size": (self.dir / name).stat().st_size, "sha256": rm.sha256_of(self.dir / name)}

    def envelope(self, schema: str, payload: dict, key: str = "k") -> dict:
        data = base64.b64encode(json.dumps(payload).encode()).decode()
        return {"schema": schema, "keyId": key, "payload": data, "signature": ""}

    def engine(self, version: str):
        parts = [
            {
                "role": role,
                "contentSha256": digest * 64,
                "archive": self.tar(f"nautaz-engine-chromium-{role}.tar.gz"),
                "files": [{"path": "a", "size": 7000}, {"path": "b", "size": 1}],
            }
            for role, digest in (("runtime", "a"), ("adapter", "b"))
        ]
        payload = {
            "engine": "chromium",
            "version": "154",
            "nautazVersion": version,
            "platform": "linux-x86_64",
            "components": parts,
        }
        signed = self.envelope("nautaz.engine.signed/v1", payload)
        path = self.dir / f"nautaz-engine-chromium-{self.VERSION}-linux-x86_64.signed.json"
        path.write_text(json.dumps(signed))

    def firefox(self, **changed):
        pin = fp.load()
        mozilla = {"file": pin["file"], "size": pin["size"], "sha256": pin["sha256"], **changed}
        payload = {
            "engine": "firefox",
            "version": pin["version"],
            "nautazVersion": self.VERSION,
            "platform": "linux-x86_64",
            "components": [
                {"role": "runtime", "contentSha256": "c" * 64, "archive": mozilla, "files": [{"path": "a", "size": 9}]},
                {
                    "role": "adapter",
                    "contentSha256": "d" * 64,
                    "archive": self.tar("nautaz-engine-firefox-adapter.tar.gz"),
                    "files": [{"path": "a", "size": 1}],
                },
            ],
        }
        path = self.dir / f"nautaz-engine-firefox-{self.VERSION}-linux-x86_64.signed.json"
        path.write_text(json.dumps(self.envelope("nautaz.engine.signed/v1", payload)))

    def build(self) -> dict:
        return um.build(self.VERSION, REPO, "2026-12-28T10:00:00Z", self.dir, NOTES, "0.11.0")

    def test_every_linux_package_and_the_engine_are_listed_with_their_sizes(self):
        release = self.build()
        files = {file["id"]: file for file in release["files"]}
        self.assertEqual(list(files), um.REQUIRED)
        self.assertEqual(files["linux-base-x86_64"]["installedSize"], 5000)
        self.assertNotIn("installedSize", files["linux-deb-x86_64"])
        engine = release["engines"][0]
        self.assertEqual([c["id"] for c in engine["components"]], ["runtime-" + "a" * 32, "adapter-" + "b" * 32])
        self.assertEqual(engine["components"][0]["installedSize"], 7001)
        self.assertEqual(um.check(release, self.dir), release)

    @unittest.skipUnless(shutil.which("dpkg-deb"), "needs dpkg-deb")
    def test_the_deb_says_how_much_it_takes_installed(self):
        control = self.dir / "root" / "DEBIAN" / "control"
        control.parent.mkdir(parents=True)
        control.write_text(
            "Package: nautaz\nVersion: 1\nArchitecture: amd64\nMaintainer: n <n@n.invalid>\n"
            "Installed-Size: 40\nDescription: n\n"
        )
        package = self.dir / f"nautaz_{self.VERSION}_amd64.deb"
        subprocess.run(["dpkg-deb", "--build", control.parent.parent, package], check=True, stdout=subprocess.DEVNULL)
        shutil.rmtree(control.parent.parent)
        self.assertEqual(self.build()["files"][0]["installedSize"], 40 * 1024)

    def test_firefox_comes_from_mozilla_and_is_the_pinned_one(self):
        release = self.build()
        self.assertEqual([engine["engine"] for engine in release["engines"]], ["chromium", "firefox"])
        runtime, adapter = release["engines"][1]["components"]
        self.assertEqual(runtime["url"], fp.load()["url"])
        self.assertTrue(runtime["url"].startswith("https://archive.mozilla.org/pub/firefox/releases/"))
        self.assertEqual(runtime["installedSize"], 9)
        self.assertIn(f"/v{self.VERSION}/", adapter["url"])
        # Not among the files of the release, and nobody misses it.
        self.assertFalse((self.dir / runtime["name"]).exists())
        um.check(release, self.dir)
        for change in ({"sha256": "0" * 64}, {"size": 1}, {"url": "https://archive.mozilla.org/pub/firefox/releases/x"}):
            altered = json.loads(json.dumps(release))
            altered["engines"][1]["components"][0].update(change)
            with self.assertRaisesRegex(rm.ManifestError, "firefox.json"):
                um.check(altered, self.dir)
        self.firefox(sha256="0" * 64)
        with self.assertRaisesRegex(rm.ManifestError, "is not the file"):
            self.build()

    def test_the_pin_only_accepts_the_address_of_its_version_at_mozilla(self):
        good = json.loads(fp.PIN.read_text())
        path = self.dir / "pin.json"
        for change in ({"version": "1.0"}, {"url": good["url"].replace("mozilla.org", "evil.dev")}, {"sha256": "x"}):
            path.write_text(json.dumps({**good, **change}))
            with self.assertRaises(fp.PinError):
                fp.load(path)
        other = self.dir / good["url"].rsplit("/", 1)[1]
        other.write_bytes(b"x")
        with self.assertRaises(fp.PinError):
            fp.check(other, fp.load())

    def test_a_missing_package_or_an_engine_of_another_version_fails(self):
        self.engine("0.11.0")
        with self.assertRaisesRegex(rm.ManifestError, "0.11.0"):
            self.build()
        self.engine(self.VERSION)
        (self.dir / f"nautaz-base-{self.VERSION}-linux-x86_64.tar.gz").unlink()
        with self.assertRaisesRegex(rm.ManifestError, "linux-base-x86_64"):
            self.build()

    def test_check_finds_a_file_replaced_after_signing_and_another_key(self):
        signed = self.envelope(um.SIGNED_SCHEMA, self.build())
        um.check(signed, self.dir)
        with self.assertRaisesRegex(rm.ManifestError, "another key"):
            um.check({**signed, "keyId": "other"}, self.dir)
        (self.dir / f"nautaz_{self.VERSION}_amd64.deb").write_bytes(b"x")
        with self.assertRaisesRegex(rm.ManifestError, "amd64.deb"):
            um.check(signed, self.dir)


if __name__ == "__main__":
    unittest.main()
