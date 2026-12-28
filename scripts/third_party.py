#!/usr/bin/env python3
"""Third-party inventory for a Nautaz build: CycloneDX SBOM and license report.

    python3 scripts/third_party.py sbom     --features cef-engine,recording --cef-dir DIR --out sbom.cdx.json
    python3 scripts/third_party.py licenses --features cef-engine,recording --cef-dir DIR --out THIRD_PARTY_LICENSES.md
    python3 scripts/third_party.py check    --features cef-engine,recording   # exit 1 on crates without license metadata

Offline and dependency-free (Python 3.10 stdlib + `cargo metadata --locked --offline`). The crate
set is the normal-dependency closure of the `nautaz` package for the target triple and features,
as resolved by Cargo (build-only and dev-only dependencies are not shipped and are excluded).
Native components that Cargo does not see are added explicitly: CEF/Chromium (from the CEF
distribution directory) and, with `recording`, libvpx and libwebm.

Output is deterministic for the same inputs: timestamps come from SOURCE_DATE_EPOCH (or the
last git commit) and the serial number is a UUIDv5 of the content.
"""
import argparse
import hashlib
import json
import os
import pathlib
import re
import subprocess
import sys
import uuid

ROOT = pathlib.Path(__file__).resolve().parent.parent
LICENSE_FILE_RE = re.compile(r"^(LICEN[CS]E|COPYING|NOTICE|COPYRIGHT|UNLICENSE)([-_.].*)?$", re.I)
# Components linked statically by `shiguredo_libvpx` / compiled by `webm-sys` (see
# THIRD_PARTY_NOTICES.md and docs/adr-grabacion-f31.md). Versions are pinned by Cargo.lock.
RECORDING_NATIVE = [
    {
        "name": "libvpx",
        "version": "1.16.0",
        "supplier": "The WebM Project",
        "license": "BSD-3-Clause",
        "via": "shiguredo_libvpx",
        "url": "https://chromium.googlesource.com/webm/libvpx",
        "note": "Static library; BSD-3-Clause plus the Google WebM patent grant (THIRD_PARTY_NOTICES.md).",
    },
    {
        "name": "libwebm",
        "version": "bundled-in-webm-sys-2.2.1",
        "supplier": "The WebM Project",
        "license": "BSD-3-Clause",
        "via": "webm-sys",
        "url": "https://chromium.googlesource.com/webm/libwebm",
        "note": "C++ sources compiled by webm-sys; BSD-3-Clause plus the Google WebM patent grant.",
    },
]


def run(cmd, **kw):
    return subprocess.run(cmd, check=True, capture_output=True, text=True, cwd=ROOT, **kw).stdout


def source_date_epoch():
    if os.environ.get("SOURCE_DATE_EPOCH"):
        return int(os.environ["SOURCE_DATE_EPOCH"])
    try:
        return int(run(["git", "log", "-1", "--format=%ct"]).strip())
    except (subprocess.CalledProcessError, FileNotFoundError, ValueError):
        return 0


def iso(epoch):
    import datetime

    return datetime.datetime.fromtimestamp(epoch, datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def lock_checksums():
    """name@version -> sha256 from Cargo.lock (registry crates only)."""
    sums, name, version = {}, None, None
    for line in (ROOT / "Cargo.lock").read_text().splitlines():
        if line == "[[package]]":
            name = version = None
        elif line.startswith("name = "):
            name = line.split('"')[1]
        elif line.startswith('version = "'):
            version = line.split('"')[1]
        elif line.startswith("checksum = ") and name and version:
            sums[f"{name}@{version}"] = line.split('"')[1]
    return sums


def metadata(features, target, package=None):
    cmd = ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", target]
    if os.environ.get("NAUTAZ_SBOM_OFFLINE", "1") == "1":
        cmd.append("--offline")
    if features:
        cmd += ["--features", features]
    if package:
        # `resolve.root` is then that member of the workspace, with its own dependencies.
        cmd += ["--manifest-path", str(ROOT / "crates" / package / "Cargo.toml")]
    return json.loads(run(cmd))


def closure(meta):
    """Normal-dependency closure of the root package: (root_id, {id: [dep ids]})."""
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    root = meta["resolve"]["root"]
    graph, stack = {}, [root]
    while stack:
        pid = stack.pop()
        if pid in graph:
            continue
        deps = sorted(
            d["pkg"]
            for d in nodes[pid]["deps"]
            if any(k["kind"] is None for k in d["dep_kinds"])
        )
        graph[pid] = deps
        stack.extend(deps)
    return root, graph


def purl(pkg):
    if (pkg.get("source") or "").startswith("registry+"):
        return f"pkg:cargo/{pkg['name']}@{pkg['version']}"
    return None


def license_files(pkg):
    """License-like files shipped in the crate source (sorted, deduplicated)."""
    directory = pathlib.Path(pkg["manifest_path"]).parent
    found = set()
    if pkg.get("license_file"):
        candidate = directory / pkg["license_file"]
        if candidate.is_file():
            found.add(candidate)
    if directory.is_dir():
        for entry in directory.iterdir():
            if entry.is_file() and LICENSE_FILE_RE.match(entry.name):
                found.add(entry)
    return sorted(found)


def cef_info(cef_dir):
    if not cef_dir:
        return None
    cef_dir = pathlib.Path(cef_dir)
    archive = json.loads((cef_dir / "archive.json").read_text())
    version_h = (cef_dir / "include" / "cef_version.h").read_text()
    cef_version = re.search(r'#define CEF_VERSION "([^"]+)"', version_h).group(1)
    chrome = ".".join(
        re.search(rf"#define CHROME_VERSION_{part} (\d+)", version_h).group(1)
        for part in ("MAJOR", "MINOR", "BUILD", "PATCH")
    )
    header = (cef_dir / "include" / "cef_app.h").read_text().splitlines()
    license_lines = []
    for line in header:
        if not line.startswith("//"):
            break
        if line.startswith("// ----"):
            break
        license_lines.append(line[3:] if line.startswith("// ") else line[2:])
    libcef = cef_dir / "libcef.so"
    return {
        "dir": cef_dir,
        "archive": archive,
        "version": cef_version,
        "chromium": chrome,
        "license_text": "\n".join(license_lines).strip() + "\n",
        "libcef_sha256": sha256(libcef) if libcef.is_file() else None,
    }


def sha256(path):
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        for block in iter(lambda: handle.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()


def inventory(args):
    meta = metadata(args.features, args.target, args.package)
    packages = {p["id"]: p for p in meta["packages"]}
    members = set(meta["workspace_members"])
    root, graph = closure(meta)
    crates = sorted(
        (packages[pid] for pid in graph if pid not in members),
        key=lambda p: (p["name"], p["version"]),
    )
    first_party = sorted(
        (packages[pid] for pid in graph if pid in members), key=lambda p: p["name"]
    )
    features = [f for f in (args.features or "").split(",") if f]
    native = RECORDING_NATIVE if "recording" in features else []
    return {
        "root": packages[root],
        "graph": graph,
        "packages": packages,
        "crates": crates,
        "first_party": first_party,
        "cef": cef_info(args.cef_dir),
        "native": native,
        "features": features,
    }


def sbom(args):
    inv = inventory(args)
    sums = lock_checksums()
    root = inv["root"]
    ref = lambda p: purl(p) or f"nautaz-workspace:{p['name']}@{p['version']}"  # noqa: E731
    components = []
    for pkg in inv["first_party"]:
        if pkg["id"] == root["id"]:
            continue
        components.append({
            "type": "library",
            "bom-ref": ref(pkg),
            "name": pkg["name"],
            "version": pkg["version"],
            "scope": "required",
            "properties": [{"name": "nautaz:first-party", "value": "true"}],
        })
    for pkg in inv["crates"]:
        component = {
            "type": "library",
            "bom-ref": ref(pkg),
            "name": pkg["name"],
            "version": pkg["version"],
            "scope": "required",
        }
        if purl(pkg):
            component["purl"] = purl(pkg)
        if pkg.get("license"):
            component["licenses"] = [{"expression": pkg["license"]}]
        checksum = sums.get(f"{pkg['name']}@{pkg['version']}")
        if checksum:
            component["hashes"] = [{"alg": "SHA-256", "content": checksum}]
        if pkg.get("repository"):
            component["externalReferences"] = [{"type": "vcs", "url": pkg["repository"]}]
        components.append(component)
    dependencies = [
        {"ref": ref(inv["packages"][pid]), "dependsOn": [ref(inv["packages"][d]) for d in deps]}
        for pid, deps in sorted(inv["graph"].items())
    ]
    cef = inv["cef"]
    if cef:
        cef_ref = f"pkg:generic/cef@{cef['version']}"
        hashes = [{"alg": "SHA-1", "content": cef["archive"]["sha1"]}]
        components.append({
            "type": "framework",
            "bom-ref": cef_ref,
            "name": "cef",
            "version": cef["version"],
            "supplier": {"name": "Chromium Embedded Framework authors"},
            "description": f"CEF binary distribution {cef['archive']['name']} ({cef['archive']['type']})",
            "licenses": [{"license": {"id": "BSD-3-Clause"}}],
            "hashes": hashes,
            "externalReferences": [{"type": "website", "url": "https://bitbucket.org/chromiumembedded/cef"}],
            "properties": [{"name": "nautaz:libcef.so.sha256", "value": cef["libcef_sha256"] or "unknown"}],
        })
        components.append({
            "type": "framework",
            "bom-ref": f"pkg:generic/chromium@{cef['chromium']}",
            "name": "chromium",
            "version": cef["chromium"],
            "supplier": {"name": "The Chromium Authors"},
            "description": "Chromium inside libcef.so; per-component notices in CREDITS.html",
            "licenses": [{"expression": "BSD-3-Clause AND LicenseRef-Chromium-CREDITS"}],
        })
        dependencies.append({"ref": cef_ref, "dependsOn": [f"pkg:generic/chromium@{cef['chromium']}"]})
        cef_sys = [ref(p) for p in inv["crates"] if p["name"] == "cef-dll-sys"]
        for dep in dependencies:
            if dep["ref"] in cef_sys:
                dep["dependsOn"].append(cef_ref)
    for item in inv["native"]:
        item_ref = f"pkg:generic/{item['name']}@{item['version']}"
        components.append({
            "type": "library",
            "bom-ref": item_ref,
            "name": item["name"],
            "version": item["version"],
            "supplier": {"name": item["supplier"]},
            "description": item["note"],
            "licenses": [{"license": {"id": item["license"]}}],
            "externalReferences": [{"type": "vcs", "url": item["url"]}],
        })
        via = [ref(p) for p in inv["crates"] if p["name"] == item["via"]]
        for dep in dependencies:
            if dep["ref"] in via:
                dep["dependsOn"].append(item_ref)
    epoch = source_date_epoch()
    bom = {
        "bomFormat": "CycloneDX",
        "specVersion": "1.5",
        "version": 1,
        "metadata": {
            "timestamp": iso(epoch),
            "tools": {"components": [{"type": "application", "name": "scripts/third_party.py"}]},
            "component": {
                "type": "application",
                "bom-ref": ref(root),
                "name": root["name"],
                "version": args.version or root["version"],
                "properties": [
                    {"name": "nautaz:features", "value": ",".join(inv["features"]) or "default"},
                    {"name": "nautaz:target", "value": args.target},
                ],
            },
        },
        "components": components,
        "dependencies": dependencies,
    }
    body = json.dumps(bom, indent=2, sort_keys=True)
    bom["serialNumber"] = "urn:uuid:" + str(uuid.uuid5(uuid.NAMESPACE_URL, hashlib.sha256(body.encode()).hexdigest()))
    write(args.out, json.dumps(bom, indent=2, sort_keys=True) + "\n")
    print(f"sbom: {len(components)} components ({len(inv['crates'])} crates)", file=sys.stderr)


def licenses(args):
    inv = inv_check = inventory(args)
    texts = {}  # sha256 -> (text, [crate labels])
    rows = []
    for pkg in inv["crates"]:
        label = f"{pkg['name']} {pkg['version']}"
        files = license_files(pkg)
        names = []
        for path in files:
            text = path.read_text(errors="replace").strip() + "\n"
            digest = hashlib.sha256(text.encode()).hexdigest()
            texts.setdefault(digest, [text, []])[1].append(f"{label} ({path.name})")
            names.append(f"[{path.name}](#t-{digest[:12]})")
        rows.append(
            f"| `{pkg['name']}` | {pkg['version']} | {pkg.get('license') or '**sin metadato**'} | "
            f"{pkg.get('repository') or ''} | {', '.join(names) or '—'} |"
        )
    out = [
        "# Licencias de terceros",
        "",
        f"Generado por `scripts/third_party.py licenses` para `{inv['root']['name']}` "
        f"{args.version or inv['root']['version']}, objetivo `{args.target}`, features "
        f"`{','.join(inv['features']) or 'default'}`. Inventario: cierre de dependencias normales de "
        "Cargo (sin dependencias de build ni de desarrollo) más los componentes nativos.",
        "",
        "Los textos se reproducen tal como vienen en el código fuente de cada crate; los textos idénticos "
        "aparecen una sola vez con la lista de crates que los incluyen.",
        "",
        "## Componentes nativos",
        "",
    ]
    cef = inv["cef"]
    if cef:
        out += [
            f"- **CEF** {cef['version']} (`{cef['archive']['name']}`, sha1 `{cef['archive']['sha1']}`): "
            "BSD-3-Clause, texto abajo.",
            f"- **Chromium** {cef['chromium']}, dentro de `libcef.so`: avisos de cada componente en "
            "`CREDITS.html` (copiado sin cambios de la distribución CEF).",
        ]
    for item in inv["native"]:
        out.append(f"- **{item['name']}** {item['version']} (vía `{item['via']}`): {item['license']}. {item['note']}")
    if inv["native"]:
        out.append("- Textos LICENSE/PATENTS de libvpx y libwebm y la nota MPL-2.0 de `webm`/`webm-sys`: `THIRD_PARTY_NOTICES.md`.")
    if cef:
        out += ["", "### CEF — licencia (de `include/cef_app.h`)", "", "```", cef["license_text"].rstrip(), "```"]
    out += [
        "",
        f"## Crates Rust ({len(inv['crates'])})",
        "",
        "| Crate | Versión | Licencia (SPDX) | Repositorio | Textos |",
        "| --- | --- | --- | --- | --- |",
        *rows,
        "",
        f"## Textos de licencia ({len(texts)} distintos)",
        "",
    ]
    for digest, (text, users) in sorted(texts.items(), key=lambda kv: kv[1][1][0]):
        out += [
            f'<a id="t-{digest[:12]}"></a>',
            f"### {users[0]}",
            "",
            "Incluido por: " + ", ".join(users),
            "",
            "```text",
            text.replace("```", "ʼʼʼ").rstrip(),
            "```",
            "",
        ]
    write(args.out, "\n".join(out) + "\n")
    missing_text = sum(1 for pkg in inv_check["crates"] if not license_files(pkg))
    print(f"licenses: {len(inv['crates'])} crates, {len(texts)} distinct texts, {missing_text} crates without a license file", file=sys.stderr)


def check(args):
    inv = inventory(args)
    missing = [f"{p['name']} {p['version']}" for p in inv["crates"] if not p.get("license")]
    for name in missing:
        print(f"missing license metadata: {name}", file=sys.stderr)
    print(f"check: {len(inv['crates'])} crates, {len(missing)} without license metadata", file=sys.stderr)
    return 1 if missing else 0


def write(path, text):
    if path in (None, "-"):
        sys.stdout.write(text)
    else:
        pathlib.Path(path).write_text(text)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("command", choices=["sbom", "licenses", "check"])
    parser.add_argument("--features", default="cef-engine")
    parser.add_argument("--package", help="a crate of crates/ instead of `nautaz`")
    parser.add_argument("--target", default="x86_64-unknown-linux-gnu")
    parser.add_argument("--cef-dir", help="CEF distribution directory (archive.json, include/)")
    parser.add_argument("--version", help="product version override (bundle VERSION)")
    parser.add_argument("--out", default="-")
    args = parser.parse_args()
    if args.command == "sbom":
        sbom(args)
    elif args.command == "licenses":
        licenses(args)
    else:
        sys.exit(check(args))


if __name__ == "__main__":
    main()
