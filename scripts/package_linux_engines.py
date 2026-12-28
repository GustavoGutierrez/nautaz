#!/usr/bin/env python3
"""Specs 047/055/056: the .deb, the light base package and the separate engines (Linux x86_64).

    python3 scripts/package_linux_engines.py --out-dir DIR [--sign-key KEY.json]
    python3 scripts/package_linux_engines.py --out-dir DIR --full-bundle nautaz-<V>-linux-x86_64.tar.gz \\
        --base-binary target/base/nautaz
    python3 scripts/package_linux_engines.py --out-dir DIR --base-only [--base-binary FILE]

Writes to DIR:

    nautaz-base-<V>-linux-x86_64.tar.gz               one executable, with the window and no engine
    nautaz_<V>_amd64.deb                              the same files in /opt/nautaz, for the system
    nautaz-engine-chromium-runtime-<CEF>-<content>-linux-x86_64.tar.gz   the CEF files
    nautaz-engine-chromium-adapter-<V>-linux-x86_64.tar.gz               Nautaz linked to CEF
    nautaz-engine-chromium-<V>-linux-x86_64.engine.json   `nautaz.engine/v1`: that exact pair
    nautaz-engine-chromium-<V>-linux-x86_64.signed.json   the signed descriptor (--sign-key)

With --firefox-archive (Mozilla's own file, the one of packaging/engines/firefox.json, which
`scripts/firefox_pin.py fetch DIR` downloads) also:

    nautaz-engine-firefox-adapter-<V>-linux-x86_64.tar.gz   our executor; Firefox is not inside
    nautaz-engine-firefox-<V>-linux-x86_64.engine.json      Mozilla's archive, file by file, and it

Mozilla's archive is the runtime as it is: never repacked, copied to DIR nor published by us.

The runtime of Chromium has nothing of Nautaz (no version, commit or date), so with the same CEF every
Nautaz version writes the same file and users only download the adapter.

Without inputs it compiles twice, once per executable: `cargo build --release --locked
--features window` (the base) and `scripts/package-linux.sh` (the full bundle, whose files the engine reuses).
--base-only writes the first two and nothing about engines.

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

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))

import firefox_pin  # noqa: E402

ROOT = pathlib.Path(__file__).resolve().parent.parent
PLATFORM = "linux-x86_64"
CONTRACT_VERSION = 1
BUNDLE_LIB = "lib/nautaz"
ENTRYPOINT = "bin/nautaz"  # in the adapter
LIBRARY_DIR = "lib"  # in the runtime
BASE_FEATURES = "window"
# `nautaz_protocol::EXECUTOR_CONTRACT`, the agreement with an engine in its own process.
EXECUTOR_CONTRACT = 1
FIREFOX_EXECUTOR = "nautaz-firefox-executor"
FIREFOX_LICENSE = "https://www.mozilla.org/MPL/2.0/"
ICON_SIZES = (16, 22, 24, 32, 48, 64, 128, 256, 512)
# Sections of THIRD_PARTY_NOTICES.md about code that the base executable contains.
MAX_DEB_BYTES = 35_000_000  # spec 055, E16
PROFILE = "opt.nautaz.lib.nautaz.nautaz"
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


def third_party(command, target, version, features, package=None):
    target.parent.mkdir(parents=True, exist_ok=True)
    of = ["--package", package] if package else []
    run([sys.executable, "scripts/third_party.py", command, "--features", features, *of, "--version", version, "--out", target],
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
    copy(ROOT / "packaging/linux/deb/apparmor-profile", meta / "apparmor" / PROFILE, 0o644)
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


def package_deb(base, stage, out_dir, version, epoch):
    """The Debian package: the files of nautaz-base in /opt/nautaz. No engine, nothing setuid."""
    source, root = ROOT / "packaging/linux/deb", stage / "deb"
    shutil.copytree(base, root / "opt/nautaz")
    (root / "usr/bin").mkdir(parents=True)
    for name in ("nautaz", "nautaz-healthcheck"):
        (root / "usr/bin" / name).symlink_to(f"/opt/nautaz/bin/{name}")
    shutil.copytree(base / "share/icons", root / "usr/share/icons")
    copy(base / "share/applications/nautaz.desktop", root / "usr/share/applications/nautaz.desktop", 0o644)
    write(root / "usr/share/doc/nautaz/copyright", (
        f"Nautaz {version}. Copyright (c) 2026 Ing. Gustavo Gutierrez. PolyForm Strict License 1.0.0: uso no "
        "comercial; uso comercial con licencia aparte (/opt/nautaz/share/doc/nautaz/LICENSE). Avisos y licencias "
        "de terceros: /opt/nautaz/share/doc/nautaz/\n"))
    lines = (source / "recommends").read_text().splitlines()
    fields = {
        "VERSION": version,
        "MAINTAINER": os.environ.get("NAUTAZ_DEB_MAINTAINER") or "Nautaz Maintainers <release@nautaz.invalid>",
        "INSTALLED_SIZE": str(sum(path.stat().st_size for path in files_of(root)) // 1024 + 1),
        "RECOMMENDS": ", ".join(line for line in lines if line and not line.startswith("#")),
    }
    control = (source / "control.in").read_text()
    write(root / "DEBIAN/control", re.sub(r"@(\w+)@", lambda match: fields[match[1]], control))
    for script in ("preinst", "postinst", "postrm"):
        copy(source / script, root / "DEBIAN" / script, 0o755)
    for path in (root, *root.rglob("*")):
        if path.is_dir():
            path.chmod(0o755)
        os.utime(path, (epoch, epoch), follow_symlinks=False)
    target = out_dir / f"nautaz_{version}_amd64.deb"
    run(["dpkg-deb", "--root-owner-group", "-Zgzip", "-z9", "--build", root, target], stdout=subprocess.DEVNULL)
    if target.stat().st_size > MAX_DEB_BYTES:
        die(f"{target.name} has {target.stat().st_size} bytes, more than {MAX_DEB_BYTES}")
    return target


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


def summary(tar, part):
    return {
        "path": str(tar), "size": tar.stat().st_size, "sha256": part["archive"]["sha256"],
        "contentSha256": part["contentSha256"], "installedSize": sum(item["size"] for item in part["files"]),
    }


def pair_id(runtime, adapter):
    """Names the content, so another build of the same versions is another folder."""
    return hashlib.sha256((runtime["contentSha256"] + adapter["contentSha256"]).encode()).hexdigest()[:12]


def mozilla_runtime(archive, pin):
    """Mozilla's archive described as a component, after checking that it is the pinned one."""
    firefox_pin.check(archive, pin)
    files, ini = [], ""
    with tarfile.open(archive, "r:xz") as tar:
        for member in tar:
            if member.isdir():
                continue
            if not member.isreg():
                die(f"{archive.name}: {member.name} is not a regular file")
            data = tar.extractfile(member).read()
            item = {"path": member.name, "size": len(data), "sha256": hashlib.sha256(data).hexdigest()}
            if member.mode & 0o100:
                item["executable"] = True
            files.append(item)
            if member.name == "firefox/application.ini":
                ini = data.decode()
    found = tuple(re.search(rf"(?m)^{name}=(.+)$", ini) for name in ("Version", "BuildID"))
    if tuple(match and match[1].strip() for match in found) != (pin["version"], pin["buildId"]):
        die(f"{archive.name} is not the version and build of {firefox_pin.PIN.name}")
    files.sort(key=lambda item: item["path"])
    return {
        "role": "runtime",
        "contentSha256": content_sha256(files),
        "archive": {"file": archive.name, "size": pin["size"], "sha256": pin["sha256"], "format": "tar.xz"},
        "files": files,
        # Mozilla's archive has no licence file: the notices are inside, in about:license.
        "licenses": [],
        "licenseUrl": FIREFOX_LICENSE,
    }


def package_firefox(executor, archive, stage, out_dir, version, epoch, build):
    if needs_cef(executor):
        die(f"{executor} is linked to CEF")
    pin = firefox_pin.load()
    runtime = mozilla_runtime(archive, pin)
    folder, share = stage / "firefox-adapter", ROOT / "packaging/engines"
    entrypoint = f"bin/{FIREFOX_EXECUTOR}"
    copy(executor, folder / entrypoint, 0o755)
    copy(ROOT / "LICENSE", folder / "share/LICENSE", 0o644)
    copy(share / "FIREFOX.md", folder / "share/FIREFOX.md", 0o644)
    copy(share / "firefox.json", folder / "share/firefox.json", 0o644)
    third_party("licenses", folder / "share/THIRD_PARTY_LICENSES.md", version, "", "nautaz-firefox")
    third_party("sbom", folder / "share/sbom.cdx.json", version, "", "nautaz-firefox")
    prefix = "nautaz-engine-firefox"
    adapter_tar, adapter = component(
        "adapter", folder, out_dir / f"{prefix}-adapter-{version}-{PLATFORM}.tar.gz", epoch,
        [f"share/{file}" for file in ("FIREFOX.md", "LICENSE", "THIRD_PARTY_LICENSES.md")])
    descriptor = {
        "schema": "nautaz.engine/v1",
        "engine": "firefox",
        "version": pin["version"],
        "nautazVersion": version,
        "buildId": f"{pin['version']}-nautaz{version}-{pair_id(runtime, adapter)}",
        # What the browser says of itself in the greeting of the executor.
        "engineBuild": pin["buildId"],
        "platform": PLATFORM,
        "contractVersion": EXECUTOR_CONTRACT,
        "execution": "executor",
        "modes": ["headless"],
        "entrypoint": entrypoint,
        # Firefox finds its own libraries; the executor starts `<runtime>/firefox/firefox`.
        "libraryDir": ".",
        "components": [runtime, adapter],
        "provenance": {"build": build, "firefox": pin, "sourceDateEpoch": epoch},
    }
    path = out_dir / f"{prefix}-{version}-{PLATFORM}.engine.json"
    path.write_text(json.dumps(descriptor, indent=2) + "\n")
    return path, {"runtime": summary(archive, runtime), "adapter": summary(adapter_tar, adapter)}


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

    descriptor = {
        "schema": "nautaz.engine/v1",
        "engine": "chromium",
        "version": cef,
        "nautazVersion": version,
        "buildId": f"{short}-nautaz{version}-{pair_id(runtime, adapter)}",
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
    return path, {"runtime": summary(runtime_tar, runtime), "adapter": summary(adapter_tar, adapter)}


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--out-dir", type=pathlib.Path, required=True)
    parser.add_argument("--base-binary", type=pathlib.Path, help="executable of the `window` build (else it is compiled)")
    parser.add_argument("--base-only", action="store_true", help="only nautaz-base and the .deb")
    parser.add_argument("--full-bundle", type=pathlib.Path, help="full .tar.gz of the same version (else it is built)")
    parser.add_argument("--firefox-archive", type=pathlib.Path, help="Mozilla's archive; also packages Firefox")
    parser.add_argument("--firefox-executor", type=pathlib.Path, help=f"the {FIREFOX_EXECUTOR} (else it is compiled)")
    parser.add_argument("--sign-key", type=pathlib.Path)
    args = parser.parse_args()
    if args.firefox_executor and not args.firefox_archive:
        die("--firefox-executor needs --firefox-archive")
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
        build = {
            "command": f"cargo build --release --locked --features {BASE_FEATURES}", "features": [BASE_FEATURES],
            "commit": output(["git", "rev-parse", "HEAD"]),
            "dirty": bool(output(["git", "status", "--porcelain", "--untracked-files=no"])),
            "rustc": output(["rustc", "--version"]),
        }
        base_tar, base_folder = package_base(base, stage, out_dir, version, build, epoch)
        deb = package_deb(base_folder, stage, out_dir, version, epoch)
        result = {
            "version": version,
            "base": {"path": str(base_tar), "size": base_tar.stat().st_size, "sha256": sha256(base_tar),
                     "installedSize": sum(path.stat().st_size for path in files_of(base_folder))},
            "deb": {"path": str(deb), "size": deb.stat().st_size, "sha256": sha256(deb)},
        }
        if args.base_only:
            print(json.dumps(result))
            return
        executor = args.firefox_executor
        if args.firefox_archive and not executor:
            run(["cargo", "build", "--release", "--locked", "-p", "nautaz-firefox"])
            executor = release / FIREFOX_EXECUTOR
        if args.full_bundle:
            full = args.full_bundle.resolve()
        else:
            full_dir = stage / "full"
            run(["scripts/package-linux.sh", "--no-appimage", "--out-dir", full_dir],
                stdout=subprocess.DEVNULL)
            full = full_dir / f"nautaz-{version}-{PLATFORM}.tar.gz"
        run(["tar", "-xzf", full, "--no-same-owner", "-C", stage])
        bundle = stage / f"nautaz-{version}-{PLATFORM}"
        if not bundle.is_dir():
            die(f"{full.name} is not the full bundle of Nautaz {version}")

        descriptor, parts = package_engine(bundle, stage, out_dir, version, epoch)

        def sign(descriptor):
            if not args.sign_key:
                return None
            signed = out_dir / descriptor.name.replace(".engine.json", ".signed.json")
            run([base, "engines", "sign", descriptor, "--key", args.sign_key.resolve(), "--out", signed],
                stdout=subprocess.DEVNULL)
            return str(signed)

        firefox = None
        if args.firefox_archive:
            command = "cargo build --release --locked -p nautaz-firefox"
            path, pieces = package_firefox(executor, args.firefox_archive.resolve(), stage, out_dir, version, epoch,
                                           {**build, "command": command, "features": []})
            firefox = {**pieces, "descriptor": str(path), "signedDescriptor": sign(path)}
        result.update({
            **parts,
            "descriptor": str(descriptor),
            "signedDescriptor": sign(descriptor),
            "firefox": firefox,
        })
    finally:
        shutil.rmtree(stage, ignore_errors=True)
    print(json.dumps(result))


if __name__ == "__main__":
    main()
