#!/usr/bin/env python3
"""F46 E2E (spec 004): signed update verify / apply / rollback with real Linux bundles.

Usage:
    env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s3_update.py dist/nautaz-<V>-linux-x86_64.tar.gz

Local only: nothing is fetched from the network. A throwaway ed25519 key pair is generated at
run time with `nautaz update keygen`; no private key exists in the repository. From the one
real bundle it derives versions 0.1.0, 0.2.0, a broken 0.3.0 (libcef.so removed, so the bundled
health check cannot start CEF) and a 0.3.0 that requires 0.2.5, then checks:

- verify: valid signature, tampered artifact (size and same-size byte flip), unknown key,
  tampered payload, platform mismatch;
- apply: fresh install and upgrade with the real bundled health check (headless CEF, sandbox
  on), signed downgrade refused, incompatible version refused, broken release rolled back
  automatically, interrupted-apply journal recovered;
- rollback: manual rollback to `previous`, healthy afterwards;
- no helper process survives.

No third-party Python dependencies.
"""
import gzip
import io
import json
import os
import pathlib
import shutil
import subprocess
import sys
import tarfile
import tempfile
import time

results = {"PASS": 0, "FAIL": 0}


def check(label, ok, detail=""):
    status = "PASS" if ok else "FAIL"
    results[status] += 1
    print(f"{status} {label}" + (f"  [{detail}]" if detail and not ok else ""), flush=True)
    return ok


def run(argv, **kw):
    proc = subprocess.run(argv, capture_output=True, text=True, **kw)
    reply = None
    for line in proc.stdout.splitlines():
        try:
            reply = json.loads(line)
        except ValueError:
            pass
    return proc.returncode, reply, proc.stderr


def error_code(reply):
    return (reply or {}).get("error", {}).get("code")


def derive(source_dir, work, version, drop=()):
    """Re-label the extracted bundle as `version` (VERSION, top dir, SHA256SUMS) and tar it."""
    name = f"nautaz-{version}-linux-x86_64"
    path = work / f"{name}{'-' + '-'.join(d.replace('/', '_') for d in drop) if drop else ''}.tar.gz"
    version_bytes = f"{version}\n".encode()
    import hashlib

    sums = (source_dir / "SHA256SUMS").read_text().splitlines()
    sums = [
        (hashlib.sha256(version_bytes).hexdigest() + "  VERSION") if line.endswith("  VERSION") else line
        for line in sums
        if not any(line.endswith("  " + d) for d in drop)
    ]
    sums_bytes = ("\n".join(sums) + "\n").encode()
    with open(path, "wb") as raw, gzip.GzipFile(fileobj=raw, mode="wb", compresslevel=1, mtime=0) as gz:
        with tarfile.open(fileobj=gz, mode="w", format=tarfile.GNU_FORMAT) as tar:
            for item in sorted(source_dir.rglob("*")):
                rel = item.relative_to(source_dir).as_posix()
                if rel in drop:
                    continue
                arcname = f"{name}/{rel}"
                info = tar.gettarinfo(str(item), arcname)
                info.uid = info.gid = 0
                info.uname = info.gname = ""
                if rel == "VERSION":
                    info.size = len(version_bytes)
                    tar.addfile(info, io.BytesIO(version_bytes))
                elif rel == "SHA256SUMS":
                    info.size = len(sums_bytes)
                    tar.addfile(info, io.BytesIO(sums_bytes))
                elif item.is_file():
                    with open(item, "rb") as handle:
                        tar.addfile(info, handle)
                else:
                    tar.addfile(info)
    return path


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    tarball = pathlib.Path(sys.argv[1]).resolve()
    if os.getuid() == 0:
        sys.exit("run as a normal user")
    work = pathlib.Path(tempfile.mkdtemp(prefix="nautaz-e2e-update-"))
    os.chmod(work, 0o700)
    env = {k: v for k, v in os.environ.items() if k not in ("DISPLAY", "WAYLAND_DISPLAY", "LD_LIBRARY_PATH")} | {"NAUTAZ_NO_UPDATE_CHECK": "1"}
    env["TMPDIR"] = str(work)
    try:
        source = work / "source"
        source.mkdir()
        with tarfile.open(tarball) as tar:
            tar.extractall(source)  # trusted: our own package under test
        bundle = next(source.iterdir())
        nautaz = str(bundle / "bin" / "nautaz")

        def update(*args):
            return run([nautaz, "update", *args], env=env, cwd=work)

        t0 = time.monotonic()
        v1 = derive(bundle, work, "0.1.0")
        v2 = derive(bundle, work, "0.2.0")
        broken = derive(bundle, work, "0.3.0", drop=("lib/nautaz/libcef.so",))
        print(f"derived 3 bundles in {time.monotonic() - t0:.1f}s", flush=True)

        code, reply, _ = update("keygen", "--out", str(work / "release"))
        check("keygen writes a throwaway key pair (secret 0600)", code == 0
              and (os.stat(work / "release.key.json").st_mode & 0o777) == 0o600, reply)
        update("keygen", "--out", str(work / "attacker"))
        pub = str(work / "release.pub.json")
        counter = iter(range(1000))

        def signed(artifact, version, min_compatible, key="release", platform=None):
            manifest = work / f"manifest-{next(counter):03d}-{version}-{key}.json"
            extra = ["--platform", platform] if platform else []
            code, reply, err = update("manifest", "--artifact", str(artifact), "--version", version,
                                      "--min-compatible", min_compatible, "--out", str(manifest), *extra)
            assert code == 0, (reply, err)
            envelope = work / f"{manifest.name}.signed.json"
            code, reply, err = update("sign", str(manifest), "--key", str(work / f"{key}.key.json"),
                                      "--out", str(envelope))
            assert code == 0, (reply, err)
            return envelope

        s1 = signed(v1, "0.1.0", "0.1.0")
        s2 = signed(v2, "0.2.0", "0.1.0")
        s3 = signed(broken, "0.3.0", "0.2.0")

        # --- verify ---------------------------------------------------------------------
        code, reply, _ = update("verify", str(s1), str(v1), "--pubkey", pub)
        check("verify: valid signature and artifact", code == 0 and reply["result"]["decision"] == "install", reply)
        code, reply, _ = update("verify", str(s2), str(v2), "--pubkey", pub, "--installed", "0.2.0")
        check("verify: same version is upToDate", code == 0 and reply["result"]["decision"] == "upToDate", reply)

        appended = work / "appended.tar.gz"
        shutil.copy(v1, appended)
        with open(appended, "ab") as handle:
            handle.write(b"\0")
        code, reply, _ = update("verify", str(s1), str(appended), "--pubkey", pub)
        check("verify: appended byte -> ARTIFACT_SIZE_MISMATCH", code == 1 and error_code(reply) == "ARTIFACT_SIZE_MISMATCH", reply)

        flipped = work / "flipped.tar.gz"
        data = bytearray(v1.read_bytes())
        data[len(data) // 2] ^= 0x01
        flipped.write_bytes(data)
        del data
        code, reply, _ = update("verify", str(s1), str(flipped), "--pubkey", pub)
        check("verify: same-size byte flip -> ARTIFACT_HASH_MISMATCH", code == 1 and error_code(reply) == "ARTIFACT_HASH_MISMATCH", reply)

        rogue = signed(v1, "0.1.0", "0.1.0", key="attacker")
        code, reply, _ = update("verify", str(rogue), str(v1), "--pubkey", pub)
        check("verify: signed by an untrusted key -> UNKNOWN_KEY", code == 1 and error_code(reply) == "UNKNOWN_KEY", reply)
        code, reply, _ = update("verify", str(rogue), str(v1), "--pubkey", pub, "--pubkey", str(work / "attacker.pub.json"))
        check("verify: repeated --pubkey accepts a rotated key", code == 0, reply)

        envelope = json.loads(s1.read_text())
        import base64

        payload = json.loads(base64.b64decode(envelope["payload"]))
        payload["artifact"]["sha256"] = "0" * 64
        envelope["payload"] = base64.b64encode(json.dumps(payload).encode()).decode()
        forged = work / "forged.json"
        forged.write_text(json.dumps(envelope))
        code, reply, _ = update("verify", str(forged), str(v1), "--pubkey", pub)
        check("verify: tampered payload -> BAD_SIGNATURE", code == 1 and error_code(reply) == "BAD_SIGNATURE", reply)

        mac = signed(v1, "0.1.0", "0.1.0", platform="macos-aarch64")
        code, reply, _ = update("verify", str(mac), str(v1), "--pubkey", pub)
        check("verify: other platform -> UPDATE_WRONG_PLATFORM", code == 1 and error_code(reply) == "UPDATE_WRONG_PLATFORM", reply)

        if shutil.which("unshare") and subprocess.run(["unshare", "-r", "-n", "true"], capture_output=True).returncode == 0:
            code, reply, _ = run(["unshare", "-r", "-n", nautaz, "update", "verify", str(s1), str(v1), "--pubkey", pub], env=env)
            check("verify works inside an empty network namespace", code == 0, reply)

        # --- apply ----------------------------------------------------------------------
        root = work / "install"

        def link(name):
            target = root / name
            return os.readlink(target) if target.is_symlink() else None

        def versions():
            return sorted(p.name for p in (root / "versions").iterdir() if not p.name.startswith("."))

        def apply(envelope, artifact, *extra):
            return update("apply", str(envelope), str(artifact), "--pubkey", pub, "--root", str(root),
                          "--health-timeout-secs", "90", *extra)

        t0 = time.monotonic()
        code, reply, err = apply(s1, v1)
        check("apply 0.1.0 (fresh): installed, bundled health check passed",
              code == 0 and reply["result"]["outcome"] == "installed" and reply["result"]["health"] == "passed",
              (reply, err[-600:]))
        print(f"  apply+health {time.monotonic() - t0:.1f}s", flush=True)
        check("current -> versions/0.1.0", link("current") == "versions/0.1.0", link("current"))

        code, reply, err = apply(s2, v2)
        check("apply 0.2.0: installed with previous 0.1.0",
              code == 0 and reply["result"]["outcome"] == "installed" and reply["result"]["previous"] == "0.1.0",
              (reply, err[-600:]))
        check("current -> 0.2.0, previous -> 0.1.0, both kept side by side",
              link("current") == "versions/0.2.0" and link("previous") == "versions/0.1.0" and versions() == ["0.1.0", "0.2.0"],
              (link("current"), link("previous"), versions()))

        before = (link("current"), link("previous"), versions())
        code, reply, _ = apply(s1, v1)
        check("apply signed 0.1.0 over 0.2.0 -> UPDATE_DOWNGRADE", code == 1 and error_code(reply) == "UPDATE_DOWNGRADE", reply)
        code, reply, _ = apply(s2, v2)
        check("apply 0.2.0 again -> upToDate, nothing touched",
              code == 0 and reply["result"]["outcome"] == "upToDate", reply)
        needs = signed(v2, "0.3.0", "0.2.5")
        code, reply, _ = apply(needs, v2)
        check("apply 0.3.0 requiring 0.2.5 over 0.2.0 -> UPDATE_INCOMPATIBLE",
              code == 1 and error_code(reply) == "UPDATE_INCOMPATIBLE", reply)
        code, reply, _ = apply(s1, flipped)
        check("apply with a tampered artifact -> ARTIFACT_HASH_MISMATCH", code == 1 and error_code(reply) == "ARTIFACT_HASH_MISMATCH", reply)
        check("refused updates left links and versions unchanged", (link("current"), link("previous"), versions()) == before)

        t0 = time.monotonic()
        code, reply, err = apply(s3, broken)
        check("apply broken 0.3.0: health check fails -> UPDATE_ROLLED_BACK (exit 1)",
              code == 1 and error_code(reply) == "UPDATE_ROLLED_BACK" and reply["result"]["outcome"] == "rolledBack",
              (reply, err[-600:]))
        print(f"  failed health + rollback {time.monotonic() - t0:.1f}s", flush=True)
        check("after rollback: current -> 0.2.0, previous -> 0.1.0, 0.3.0 removed",
              (link("current"), link("previous"), versions()) == before, (link("current"), link("previous"), versions()))
        code = subprocess.run([str(root / "current" / "bin" / "nautaz-healthcheck")], env=env, capture_output=True).returncode
        check("current (0.2.0) is healthy after the automatic rollback", code == 0)

        # Interrupted apply: a journal left behind blocks updates until `rollback` recovers.
        journal = root / ".update-journal.json"
        journal.write_text(json.dumps({"schema": "nautaz.update.journal/v1", "fromCurrent": "versions/0.2.0",
                                       "fromPrevious": "versions/0.1.0", "to": "0.3.0"}))
        code, reply, _ = apply(s3, broken)
        check("journal present -> UPDATE_INTERRUPTED", code == 1 and error_code(reply) == "UPDATE_INTERRUPTED", reply)
        code, reply, _ = update("rollback", "--root", str(root))
        check("rollback recovers the interrupted apply", code == 0 and reply["result"]["outcome"] == "recovered"
              and not journal.exists() and link("current") == "versions/0.2.0", reply)

        # --- manual rollback ------------------------------------------------------------
        code, reply, _ = update("rollback", "--root", str(root))
        check("manual rollback 0.2.0 -> 0.1.0", code == 0 and reply["result"]["outcome"] == "rolledBack"
              and reply["result"]["to"] == "0.1.0" and link("current") == "versions/0.1.0" and link("previous") is None, reply)
        code = subprocess.run([str(root / "current" / "bin" / "nautaz-healthcheck")], env=env, capture_output=True).returncode
        check("0.1.0 is healthy after the manual rollback", code == 0)
        code, reply, _ = update("rollback", "--root", str(root))
        check("second rollback without previous -> ROLLBACK_UNAVAILABLE", code == 1 and error_code(reply) == "ROLLBACK_UNAVAILABLE", reply)
        code, reply, _ = update("status", "--root", str(root))
        check("status reports current 0.1.0 and both version dirs",
              code == 0 and reply["result"]["current"]["version"] == "0.1.0" and reply["result"]["versions"] == ["0.1.0", "0.2.0"], reply)

        time.sleep(0.5)
        leftovers = subprocess.run(["pgrep", "-f", str(work)], capture_output=True, text=True).stdout.split()
        check("no process from the test bundles survives", not leftovers, leftovers)
    finally:
        shutil.rmtree(work, ignore_errors=True)
    print(f"[s3-update] PASS {results['PASS']} / FAIL {results['FAIL']}")
    sys.exit(1 if results["FAIL"] else 0)


if __name__ == "__main__":
    main()
