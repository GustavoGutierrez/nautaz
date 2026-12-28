#!/usr/bin/env python3
"""Specs 055/056: the light base package and the separate Chromium engine (Linux x86_64).

    python3 scripts/package_linux_engines.py --out-dir DIR [--sign-key KEY.json]
    python3 scripts/package_linux_engines.py --out-dir DIR --full-bundle nautaz-<V>-linux-x86_64.tar.gz \\
        --base-binary target/base/nautaz

Writes to DIR:

    nautaz-base-<V>-linux-x86_64.tar.gz               one executable, with the window and no engine
    nautaz-engine-chromium-runtime-<CEF>-<content>-linux-x86_64.tar.gz   the CEF files
    nautaz-engine-chromium-adapter-<V>-linux-x86_64.tar.gz               Nautaz linked to CEF
    nautaz-engine-chromium-<V>-linux-x86_64.engine.json   `nautaz.engine/v1`: that exact pair
    nautaz-engine-chromium-<V>-linux-x86_64.signed.json   the signed descriptor (--sign-key)

The runtime has nothing of Nautaz (no version, commit or date), so with the same CEF every
Nautaz version writes the same file and users only download the adapter.

Without inputs it compiles twice, once per executable: `cargo build --release --locked
--features window` (the base) and `scripts/package-linux.sh` (the full bundle, whose files the engine reuses).
`package-linux.sh` itself and what it writes to dist/ do not change.

The key is one made with `nautaz update keygen`; it is only read by `nautaz engines sign`.
Deterministic for the same inputs (sorted entries, uid/gid 0, SOURCE_DATE_EPOCH).
"""
import argparse
import hashlib
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tarfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
PLATFORM = "linux-x86_64"
CONTRACT_VERSION = 1
BUNDLE_LIB = "lib/nautaz"
ENTRYPOINT = "bin/nautaz"  # in the adapter
LIBRARY_DIR = "lib"  # in the runtime
BASE_FEATURES = "window"
ICON_SIZES = (16, 22, 24, 32, 48, 64, 128, 256, 512)
# Sections of THIRD_PARTY_NOTICES.md about code that the base executable contains.
BASE_NOTICES = ("Canopy Ruler", "SQLite")


def die(message):
    sys.exit(f"package_linux_engines: {message}")


def run(command, **options):
    print("==", " ".join(map(str, command)), file=sys.stderr)
    return subprocess.run([str(part) for part in command], check=True, cwd=ROOT, **options)


def output(command):
    return subprocess.run(command, check=True, cwd=ROOT, capture_output=True, text=True).stdout.strip()


def sha256(path):
    with open(path, "rb") as handle:
        return hashlib.file_digest(handle, "sha256").hexdigest() if hasattr(hashlib, "file_digest") \
            else hashlib.sha256(handle.read()).hexdigest()


def needs_cef(binary):
    return "libcef" in output(["readelf", "-d", str(binary)])


def copy(source, target, mode):
    target.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(source, target)
    target.chmod(mode)


def write(target, text, mode=0o644):
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_text(text)
    target.chmod(mode)


def files_of(folder):
    return sorted(path for path in folder.rglob("*") if path.is_file())


def entry(folder, path):
    item = {"path": path.relative_to(folder).as_posix(), "size": path.stat().st_size, "sha256": sha256(path)}
    if path.stat().st_mode & 0o100:
        item["executable"] = True
    return item


def make_tar(folder, prefix, target, epoch):
    """Deterministic .tar.gz of the regular files of `folder`, under `prefix`; returns `target`."""
    def clean(info):
        info.uid = info.gid = 0
        info.uname = info.gname = ""
        info.mtime = epoch
        return info

    with open(target, "wb") as out:
        gzip = subprocess.Popen(["gzip", "-n", "-6"], stdin=subprocess.PIPE, stdout=out)
        with tarfile.open(fileobj=gzip.stdin, mode="w|", format=tarfile.GNU_FORMAT) as tar:
            for path in files_of(folder):
                tar.add(path, prefix + path.relative_to(folder).as_posix(), filter=clean)
        gzip.stdin.close()
        if gzip.wait() != 0:
            die("gzip failed")
    return target


def base_notices():
    text = (ROOT / "THIRD_PARTY_NOTICES.md").read_text()
    sections = re.split(r"(?m)^(?=## )", text)[1:]
    kept = [section for section in sections if section[3:].startswith(BASE_NOTICES)]
    if len(kept) != len(BASE_NOTICES):
        die(f"THIRD_PARTY_NOTICES.md no longer has the sections {BASE_NOTICES}")
    return "# Avisos de terceros — paquete base\n\nSolo lo que contiene este paquete.\n\n" + "".join(kept)


def third_party(command, target, version, features):
    target.parent.mkdir(parents=True, exist_ok=True)
    run([sys.executable, "scripts/third_party.py", command, "--features", features, "--version", version, "--out", target],
        stdout=subprocess.DEVNULL)
    target.chmod(0o644)


def package_base(binary, stage, out_dir, version, build, epoch):
    if needs_cef(binary):
        die(f"{binary} is linked to CEF; the base needs `--features {BASE_FEATURES}` alone")
    name = f"nautaz-base-{version}-{PLATFORM}"
    folder = stage / name
    docs, meta, linux = folder / "share/doc/nautaz", folder / "share/nautaz", ROOT / "packaging/linux/base"
    copy(binary, folder / "bin/nautaz", 0o755)
    copy(linux / "nautaz-healthcheck", folder / "bin/nautaz-healthcheck", 0o755)
    copy(linux / "LEEME.md", docs / "LEEME.md", 0o644)
    copy(linux / "ATTRIBUTION.md", docs / "ATTRIBUTION.md", 0o644)
    copy(ROOT / "LICENSE", docs / "LICENSE", 0o644)
    copy(ROOT / "docs/manual-marca/assets/OFL-Manrope.txt", docs / "OFL-Manrope.txt", 0o644)
    copy(linux / "nautaz.desktop", folder / "share/applications/nautaz.desktop", 0o644)
    icons, assets = folder / "share/icons/hicolor", ROOT / "docs/manual-marca/assets"
    for size in ICON_SIZES:
        copy(assets / f"nautaz-icono-{size}.png", icons / f"{size}x{size}/apps/nautaz.png", 0o644)
    copy(assets / "nautaz-icono.svg", icons / "scalable/apps/nautaz.svg", 0o644)
    write(docs / "THIRD_PARTY_NOTICES.md", base_notices())
    write(folder / "VERSION", version + "\n")
    third_party("licenses", docs / "THIRD_PARTY_LICENSES.md", version, BASE_FEATURES)
    third_party("sbom", meta / "sbom.cdx.json", version, BASE_FEATURES)
    write(folder / "BUNDLE-MANIFEST.json", json.dumps({
        "schema": "nautaz.bundle/v1", "product": "nautaz", "variant": "base", "version": version,
        "platform": PLATFORM, "sourceDateEpoch": epoch, "build": build, "engines": [],
        "files": [entry(folder, path) for path in files_of(folder)],
    }, indent=2) + "\n")
    sums = [f"{sha256(path)}  {path.relative_to(folder).as_posix()}\n" for path in files_of(folder)]
    write(folder / "SHA256SUMS", "".join(sums))
    target = out_dir / f"{name}.tar.gz"
    make_tar(folder, f"{name}/", target, epoch)
    return target, folder


def content_sha256(files):
    """The component's identity, as `descriptor::content_sha256` in crates/nautaz-engines."""
    lines = (f"{item['path']}\0{item['size']}\0{item['sha256']}\0{'x' if item.get('executable') else '-'}\n"
             for item in sorted(files, key=lambda item: item["path"].encode()))
    return hashlib.sha256("".join(lines).encode()).hexdigest()


def cef_license(bundle):
    text = (bundle / "share/doc/nautaz/THIRD_PARTY_LICENSES.md").read_text()
    found = re.search(r"### CEF — licencia [^\n]*\n\n```\n(.*?)\n```", text, re.S)
    return found.group(1) + "\n" if found else die("the bundle's licences lack the one of CEF")


def runtime_sbom(bundle):
    """The CEF and Chromium entries of the bundle's SBOM, without its date or Nautaz version."""
    full = json.loads((bundle / "share/nautaz/sbom.cdx.json").read_text())
    components = [item for item in full["components"] if item["type"] == "framework"]
    refs = {item["bom-ref"] for item in components}
    if sorted(item["name"] for item in components) != ["cef", "chromium"]:
        die("the bundle's SBOM does not have exactly CEF and Chromium as frameworks")
    return json.dumps({
        "bomFormat": "CycloneDX", "specVersion": full["specVersion"], "version": 1, "components": components,
        "dependencies": [item for item in full["dependencies"] if item["ref"] in refs],
    }, indent=2, sort_keys=True) + "\n"


def component(role, folder, target, epoch, licenses):
    files = [entry(folder, path) for path in files_of(folder)]
    content = content_sha256(files)
    target = make_tar(folder, "", target.with_name(target.name.replace("@", content[:12])), epoch)
    return target, {
        "role": role,
        "contentSha256": content,
        "archive": {"file": target.name, "size": target.stat().st_size, "sha256": sha256(target)},
        "files": files,
        "licenses": licenses,
    }


def package_engine(bundle, stage, out_dir, version, epoch):
    manifest = json.loads((bundle / "BUNDLE-MANIFEST.json").read_text())
    cef = manifest["cef"]["version"] or die("the bundle does not say its CEF version")
    short, features = cef.split("+")[0], manifest["build"]["features"]
    executable, docs = bundle / BUNDLE_LIB / "nautaz", bundle / "share/doc/nautaz"
    if not needs_cef(executable):
        die("the bundle's executable is not linked to CEF")
    prefix = "nautaz-engine-chromium"

    folder = stage / "runtime"
    shutil.copytree(bundle / BUNDLE_LIB, folder / LIBRARY_DIR, ignore=lambda _, names: {"nautaz"} & set(names))
    copy(docs / "CREDITS.html", folder / "share/CREDITS.html", 0o644)
    copy(bundle / "share/nautaz/cef-archive.json", folder / "share/cef-archive.json", 0o644)
    write(folder / "share/CEF-LICENSE.txt", cef_license(bundle))
    write(folder / "share/sbom.cdx.json", runtime_sbom(bundle))
    runtime_tar, runtime = component(
        "runtime", folder, out_dir / f"{prefix}-runtime-{short}-@-{PLATFORM}.tar.gz", 0,
        ["share/CEF-LICENSE.txt", "share/CREDITS.html"])

    folder = stage / "adapter"
    copy(executable, folder / ENTRYPOINT, 0o755)
    own = ("ATTRIBUTION.md", "LICENSE", "THIRD_PARTY_NOTICES.md")
    for file in own:
        copy(docs / file, folder / "share" / file, 0o644)
    # The executable carries CEF's own C++ wrapper.
    write(folder / "share/CEF-LICENSE.txt", cef_license(bundle))
    third_party("licenses", folder / "share/THIRD_PARTY_LICENSES.md", version, ",".join(features))
    third_party("sbom", folder / "share/sbom.cdx.json", version, ",".join(features))
    adapter_tar, adapter = component(
        "adapter", folder, out_dir / f"{prefix}-adapter-{version}-{PLATFORM}.tar.gz", epoch,
        [f"share/{file}" for file in (*own, "CEF-LICENSE.txt", "THIRD_PARTY_LICENSES.md")])

    pair = hashlib.sha256((runtime["contentSha256"] + adapter["contentSha256"]).encode()).hexdigest()
    descriptor = {
        "schema": "nautaz.engine/v1",
        "engine": "chromium",
        "version": cef,
        "nautazVersion": version,
        # Names the content, so another build of the same versions is another folder.
        "buildId": f"{short}-nautaz{version}-{pair[:12]}",
        "platform": PLATFORM,
        "contractVersion": CONTRACT_VERSION,
        "modes": ["headless"] + (["desktop"] if "desktop" in features else []),
        "entrypoint": ENTRYPOINT,
        "libraryDir": LIBRARY_DIR,
        "components": [runtime, adapter],
        "provenance": {"build": manifest["build"], "cef": manifest["cef"], "sourceDateEpoch": epoch},
    }
    path = out_dir / f"{prefix}-{version}-{PLATFORM}.engine.json"
    path.write_text(json.dumps(descriptor, indent=2) + "\n")
    parts = {"runtime": (runtime_tar, runtime), "adapter": (adapter_tar, adapter)}
    return path, {role: {
        "path": str(tar), "size": tar.stat().st_size, "sha256": part["archive"]["sha256"],
        "contentSha256": part["contentSha256"], "installedSize": sum(item["size"] for item in part["files"]),
    } for role, (tar, part) in parts.items()}


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--out-dir", type=pathlib.Path, required=True)
    parser.add_argument("--base-binary", type=pathlib.Path, help="executable of the `window` build (else it is compiled)")
    parser.add_argument("--full-bundle", type=pathlib.Path, help="full .tar.gz of the same version (else it is built)")
    parser.add_argument("--sign-key", type=pathlib.Path)
    args = parser.parse_args()
    if os.uname().sysname != "Linux" or os.uname().machine != "x86_64":
        die("only Linux x86_64 is packaged here")
    if os.getuid() == 0:
        die("do not package as root")
    os.umask(0o022)
    epoch = int(os.environ.get("SOURCE_DATE_EPOCH") or output(["git", "log", "-1", "--format=%ct"]))
    os.environ["SOURCE_DATE_EPOCH"] = str(epoch)
    metadata = json.loads(output(["cargo", "metadata", "--no-deps", "--format-version", "1", "--locked"]))
    version = next(p["version"] for p in metadata["packages"] if p["name"] == "nautaz")
    release = pathlib.Path(os.environ.get("CARGO_TARGET_DIR") or ROOT / "target") / "release"

    args.out_dir.mkdir(parents=True, exist_ok=True)
    out_dir = args.out_dir.resolve()
    stage = out_dir / "engines-stage"
    if stage.exists():
        shutil.rmtree(stage)
    stage.mkdir()
    try:
        base = stage / "nautaz-base"
        if args.base_binary:
            shutil.copy2(args.base_binary, base)
        else:
            # Copied aside at once: the next build writes the same target/release/nautaz.
            run(["cargo", "build", "--release", "--locked", "--features", BASE_FEATURES])
            shutil.copy2(release / "nautaz", base)
        if args.full_bundle:
            full = args.full_bundle.resolve()
        else:
            full_dir = stage / "full"
            run(["scripts/package-linux.sh", "--no-deb", "--no-appimage", "--out-dir", full_dir],
                stdout=subprocess.DEVNULL)
            full = full_dir / f"nautaz-{version}-{PLATFORM}.tar.gz"
        run(["tar", "-xzf", full, "--no-same-owner", "-C", stage])
        bundle = stage / f"nautaz-{version}-{PLATFORM}"
        if not bundle.is_dir():
            die(f"{full.name} is not the full bundle of Nautaz {version}")

        build = {
            "command": f"cargo build --release --locked --features {BASE_FEATURES}", "features": [BASE_FEATURES],
            "commit": output(["git", "rev-parse", "HEAD"]),
            "dirty": bool(output(["git", "status", "--porcelain", "--untracked-files=no"])),
            "rustc": output(["rustc", "--version"]),
        }
        base_tar, base_folder = package_base(base, stage, out_dir, version, build, epoch)
        descriptor, parts = package_engine(bundle, stage, out_dir, version, epoch)
        signed = None
        if args.sign_key:
            signed = out_dir / descriptor.name.replace(".engine.json", ".signed.json")
            run([base, "engines", "sign", descriptor, "--key", args.sign_key.resolve(), "--out", signed],
                stdout=subprocess.DEVNULL)
        result = {
            "version": version,
            "base": {"path": str(base_tar), "size": base_tar.stat().st_size, "sha256": sha256(base_tar),
                     "installedSize": sum(path.stat().st_size for path in files_of(base_folder))},
            **parts,
            "descriptor": str(descriptor),
            "signedDescriptor": signed and str(signed),
        }
    finally:
        shutil.rmtree(stage, ignore_errors=True)
    print(json.dumps(result))


if __name__ == "__main__":
    main()
