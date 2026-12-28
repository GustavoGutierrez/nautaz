#!/usr/bin/env python3
"""Spec 057 phases 2 and 3 E2E: `nautaz projects` and `nautaz reports` with no browser engine
(real binary WITHOUT CEF, isolated folders, no network, a fake `xdg-open`).

  N07  add, create, list, validate and remove projects: only the path, a name and the last use
       are kept (0600), an existing file is never overwritten, removing touches no file.
  N08  without an engine or a socket a run is refused with the reason and writes nothing;
       missing secrets are named and never shown.
  N09  runs and evidence are listed with date, project, result, engine and size, and filtered;
       a truncated, foreign, moved or linked-out entry is shown as what it is.
  N10  text of a report comes out inert.
  N11  `open` hands only the report's own page to the system, never one that a link leads to.

    cargo build --locked && env -u DISPLAY -u WAYLAND_DISPLAY \\
        python3 examples/e2e_s3_library057.py $PWD/target/debug/nautaz
"""
import json
import os
import pathlib
import shutil
import stat
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from e2e_s3_canopy import Results  # noqa: E402

CI = pathlib.Path(__file__).resolve().parent / "ci"
SECRET = "s3cret-Value-9"
HOSTILE = "\x1b[31m<script>alert(1)</script>\u202egnp.exe\u2066"
STARTED = 1_796_724_900_000  # 2026-12-08T10:15:00Z


def tree(folder):
    """Every file with its content's size and time: what «nothing changed» means here."""
    return {str(path.relative_to(folder)): (path.lstat().st_size, path.lstat().st_mtime_ns)
            for path in sorted(folder.rglob("*")) if not path.is_dir() or path.is_symlink()}


def write_project(folder, base_url="http://127.0.0.1:9", suites=("smoke", "known-failure"), viewports=("desktop",)):
    """The example project of `examples/ci`, with the suites asked for."""
    shutil.copytree(CI / "features", folder / "features")
    profile = folder / "nautaz.project.json"
    profile.write_text(json.dumps({
        "schema": "nautaz.project/v1", "name": "shop", "baseUrl": base_url,
        "suites": [{"id": suite, "features": [f"features/{suite}.feature"]} for suite in suites],
        "viewports": list(viewports), "artifactsDir": "qa-out", "stepTimeoutMs": 2000,
        "concurrency": 1, "evidence": "always",
    }, indent=2))
    return profile


def write_run(project, name, status="passed", exit=0, started=STARTED, hostile="", engine=True):
    """A finished run as `nautaz gherkin --project` leaves it."""
    folder = project / "qa-out/shop" / name
    folder.mkdir(parents=True)
    failed = status == "failed"
    summary = {
        "schema": "nautaz.project-run/v1", "project": "shop", "runId": name, "dir": "/etc",
        "startedAt": started, "durationMs": 4200, "exit": exit, "status": status,
        "cells": [{"id": "smoke-desktop", "suite": "smoke", "viewport": {"id": "desktop", "width": 1280, "height": 800},
                   "exit": exit, "status": status, "features": []}],
        "report": "report.html", "ctrf": "ctrf-report.json",
        "tests": {"tests": 2, "passed": 1 if failed else 2, "failed": 1 if failed else 0},
    }
    if engine:
        summary["engine"] = {"name": "chromium", "version": "154.0.34"}
    (folder / "summary.json").write_text(json.dumps(summary))
    tests = [{"name": "The cart opens", "status": "passed", "duration": 800}]
    tests.append({"name": "Paying confirms the order" + hostile, "status": "failed" if failed else "passed",
                  "duration": 900, **({"message": "Expected «Order confirmed»" + hostile} if failed else {})})
    (folder / "ctrf-report.json").write_text(json.dumps({"results": {"tests": tests}}))
    (folder / "report.html").write_text(f"<!doctype html><title>{name}</title>")
    return folder


def write_evidence(artifacts, name="0b5f7a52-6b1e-4a51-9d0e-6b1f0f3f2a11"):
    folder = artifacts / "evidence" / name
    folder.mkdir(parents=True)
    ops = [("navigate", True, None), ("fill", True, None), ("click", False, "TARGET_OBSCURED")]
    (folder / "timeline.json").write_text(json.dumps({
        "schema": "nautaz.evidence/v1", "session": name, "startedAt": STARTED + 86_400_000,
        "stoppedAt": STARTED + 86_409_000, "counts": {"entries": 3},
        "entries": [{"seq": seq, "tMs": seq * 700, "kind": "command", "op": op, "ok": ok, "code": why}
                    for seq, (op, ok, why) in enumerate(ops, 1)]}))
    (folder / "report.html").write_text("<!doctype html><title>evidence</title>")
    return folder


def write_opener(folder):
    """An `xdg-open` that only notes what it was given. The user's browser never opens."""
    folder.mkdir()
    opener = folder / "xdg-open"
    opener.write_text(f"#!/bin/sh\nprintf '%s\\n' \"$@\" >> '{folder}/opened'\n")
    opener.chmod(0o755)
    return folder / "opened"


def opened(log):
    return log.read_text().splitlines() if log.exists() else []


def main():
    binary = str(pathlib.Path(sys.argv[1]).resolve())
    work = pathlib.Path(tempfile.mkdtemp(prefix="nautaz-e2e-library-"))
    r, daemons = Results(), []
    try:
        body(binary, work, r, daemons)
    except Exception as error:  # noqa: BLE001 - recorded as a FAIL, never hidden
        import traceback

        traceback.print_exc()
        r.check(f"script completed without exception ({type(error).__name__})", False, str(error))
    finally:
        for daemon in daemons:
            daemon.terminate()
            daemon.wait(20)
        shutil.rmtree(work, ignore_errors=True)
    print(f"\n{r.passed} passed, {r.failed} failed")
    return 1 if r.failed else 0


def body(binary, work, r, daemons):
    home, artifacts, shop = work / "home", work / "artifacts", work / "Tienda Ñandú"
    for folder in (home, shop):
        folder.mkdir()
    (work / "run").mkdir(mode=0o700)
    log = write_opener(work / "bin")
    env = {"PATH": f"{work / 'bin'}:{os.environ['PATH']}", "NAUTAZ_NO_UPDATE_CHECK": "1",
           "HOME": str(home), "XDG_RUNTIME_DIR": str(work / "run"),
           "NAUTAZ_ARTIFACTS": str(artifacts), "LANG": "C.UTF-8"}
    registry = home / ".config/nautaz/projects.json"

    def nautaz(*argv, **extra):
        done = subprocess.run([binary, *map(str, argv)], capture_output=True, text=True, timeout=60, cwd=work,
                              stdin=subprocess.DEVNULL, env={**env, **extra})
        lines = done.stdout.strip().splitlines()
        return done.returncode, json.loads(lines[-1]) if lines else None, done.stderr

    def result(*argv, **extra):
        code, reply, err = nautaz(*argv, **extra)
        assert code == 0 and reply["ok"], (argv, code, reply, err)
        return reply["result"]

    def refused(label, wanted, *argv, exit=None, **extra):
        code, reply, err = nautaz(*argv, **extra)
        error = (reply or {}).get("error") or {}
        r.check(label, code == exit if exit is not None else code != 0, (code, reply, err))
        r.check(f"{label}: {wanted}", error.get("code") == wanted, (code, reply, err))
        return error

    # --- empty ---------------------------------------------------------------------------------
    r.check("N07 no projects yet, and nothing is written", result("projects", "list")["projects"] == []
            and tree(home) == {})
    r.check("N09 no reports yet", result("reports", "list")["reports"] == [] and not artifacts.exists())

    # --- projects (N07) ------------------------------------------------------------------------
    profile = write_project(shop)
    before = tree(shop)
    added = result("projects", "add", shop, "--name", "Tienda")
    r.check("N07 a folder is added by its profile", added["added"] is True and added["id"], added)
    r.check("N07 adding it again finds it", result("projects", "add", profile)["added"] is False)
    stored = json.loads(registry.read_text())
    r.check("N07 projects.json keeps only path, name and last use", stored["schema"] == "nautaz.projects/v1"
            and stat.S_IMODE(registry.stat().st_mode) == 0o600
            and set(stored["projects"][0]) <= {"id", "profile", "name", "addedAt", "lastUsedAt"}, stored)
    listed = result("projects", "list")["projects"][0]
    r.check("N07 it is listed with what its file says", listed["name"] == "Tienda" and listed["valid"] is True
            and [suite["id"] for suite in listed["suites"]] == ["smoke", "known-failure"]
            and listed["engine"] == "chromium", listed)
    r.check("N08 the secrets it needs are named", listed["secrets"] == {"needed": ["PASSWORD"], "missing": ["PASSWORD"]},
            listed["secrets"])
    good = profile.read_text()
    profile.write_text(good.replace('"desktop"', '"watch"'))
    code, reply, _ = nautaz("projects", "validate", "Tienda")
    r.check("N07 a problem says where it is", code == 1
            and reply["result"]["problems"][0]["location"] == "viewports[0]", reply)
    profile.write_text(good[:40])
    code, reply, _ = nautaz("projects", "validate", shop)
    r.check("N07 broken JSON says the line", code == 1 and "line" in json.dumps(reply), reply)
    r.check("N07 a broken project is still listed", result("projects", "list")["projects"][0]["valid"] is False)
    profile.write_text(good)
    r.check("N07 valid again", nautaz("projects", "validate", "Tienda")[0] == 0)
    refused("N07 creating over a profile", "PROJECT_EXISTS", "projects", "init", shop)
    r.check("N07 and the file is intact", profile.read_text() == good)
    fresh = work / "fresh"
    fresh.mkdir()
    made = result("projects", "init", fresh, "--base-url", "http://127.0.0.1:9")
    r.check("N07 a first profile is created, valid and registered", len(made["created"]) == 2
            and nautaz("projects", "validate", fresh)[0] == 0 and len(result("projects", "list")["projects"]) == 2, made)

    # --- running without an engine (N08) ---------------------------------------------------------
    before = tree(shop)
    sock = work / "n.sock"
    refused("N08 without a Nautaz to run in", "SOCKET_CONNECT", "projects", "run", "Tienda", "--socket", sock,
            "--connect-timeout", "0", exit=3)
    daemons.append(subprocess.Popen([binary, "serve", "--headless", "--socket", str(sock)], env=env, cwd=work,
                                    stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL))
    end = time.monotonic() + 20
    while nautaz("cli", "capabilities", "--socket", sock)[0] != 0 and time.monotonic() < end:
        time.sleep(0.05)
    error = refused("N08 without an engine it does not run", "ENGINE_NOT_INSTALLED", "projects", "run", "Tienda",
            "--socket", sock, exit=3, NAUTAZ_SECRET_PASSWORD=SECRET)
    r.check("N08 it names the engine", error["details"]["engine"] == "chromium", error)
    r.check("N08 nothing was started or written", tree(shop) == before
            and nautaz("cli", "space.list", "--socket", sock)[1]["result"] == []
            and "lastUsedAt" not in json.dumps(json.loads(registry.read_text())).replace('"lastUsedAt": null', ""))
    r.check("N08 no secret value is stored", not [path for path in work.rglob("*") if path.is_file()
            and SECRET.encode() in path.read_bytes()])
    r.check("N12 the socket has no projects or reports", all(
        nautaz("cli", method, "--socket", sock)[0] != 0 for method in ("projects", "reports")))

    # --- reports (N09, N10) ----------------------------------------------------------------------
    write_run(shop, "20261208T101500Z-12-0000")
    write_run(shop, "20261209T101500Z-12-0000", "failed", 1, STARTED + 86_400_000, HOSTILE, engine=False)
    write_run(shop, "20261210T101500Z-12-0000", "failed", 5, STARTED + 2 * 86_400_000)
    runs = shop / "qa-out/shop"
    (runs / "20261211T101500Z-12-0000").mkdir()
    for name, text in (("20261212T101500Z-12-0000", '{"schema": "nautaz.project-run/v1", "pro'),
                       ("20261213T101500Z-12-0000", '{"schema": "nautaz.project-run/v9"}')):
        (runs / name).mkdir()
        (runs / name / "summary.json").write_text(text)
    outside = work / "outside"
    outside.mkdir()
    (outside / "summary.json").write_text((runs / "20261208T101500Z-12-0000/summary.json").read_text())
    (outside / "report.html").write_text("outside")
    (runs / "20261214T101500Z-12-0000").symlink_to(outside)
    write_evidence(artifacts)
    listing = result("reports", "list")
    rows = {row["name"]: row for row in listing["reports"]}
    r.check("N09 everything is listed", len(rows) == 8 and listing["truncated"] is False, listing)
    row = rows["20261208T101500Z-12-0000"]
    r.check("N09 date, project, result, engine and size", row["date"] == "2026-12-08T10:15:00Z" and row["project"] == "Tienda"
            and row["result"] == "passed" and row["engine"] == {"name": "chromium", "version": "154.0.34"} and row["bytes"] > 0, row)
    r.check("N09 an engine nobody recorded is not guessed", rows["20261209T101500Z-12-0000"]["engine"] is None)
    r.check("N09 a cancelled run is not a pass", rows["20261210T101500Z-12-0000"]["result"] == "cancelled")
    states = [rows[f"202612{day}T101500Z-12-0000"]["state"] for day in (11, 12, 13, 14)]
    r.check("N09 what cannot be read says why", len(set(states)) == 4 and "ok" not in states, states)
    r.check("N09 a link that leaves the folder is not followed", states[3] == "refused"
            and rows["20261214T101500Z-12-0000"]["result"] == "unknown", rows["20261214T101500Z-12-0000"])
    ids = lambda *args: [row["name"][:8] for row in result("reports", "list", *args)["reports"]]  # noqa: E731
    r.check("N09 filter by project", len(ids("--project", "Tienda")) == 7 and len(ids("--project", "fresh")) == 0)
    r.check("N09 filter by result", ids("--result", "failed") == ["20261209"], ids("--result", "failed"))
    r.check("N09 filter by date", ids("--since", "2026-12-09", "--until", "2026-12-10", "--project", "Tienda")
            == ["20261210", "20261209"])
    cut = result("reports", "list", "--limit", "2")
    r.check("N09 a cut list says so", len(cut["reports"]) == 2 and cut["truncated"] is True and cut["truncatedBy"])
    shown = result("reports", "show", rows["20261209T101500Z-12-0000"]["id"])
    text = json.dumps(shown["failures"], ensure_ascii=False)
    r.check("N10 text of a report is inert", "Paying confirms" in text
            and not any(c in text for c in "\x1b\u202e\u2066") and "\\u001b" not in text, text)
    evidence = next(row for row in rows.values() if row["kind"] == "evidence")
    steps = result("reports", "show", evidence["id"])["steps"]
    r.check("N10 evidence shows its steps", [step["op"] for step in steps] == ["navigate", "fill", "click"]
            and steps[2]["code"] == "TARGET_OBSCURED", steps)

    # --- opening (N11) -----------------------------------------------------------------------------
    refused("N11 without a desktop it says so", "NO_DESKTOP_SESSION", "reports", "open", row["id"])
    desktop = {"DISPLAY": ":does-not-exist"}
    result("reports", "open", row["id"], **desktop)
    r.check("N11 the system opens the report's own page", opened(log)
            == [str(runs / "20261208T101500Z-12-0000/report.html")], opened(log))
    linked = runs / "20261210T101500Z-12-0000/report.html"
    linked.unlink()
    linked.symlink_to(outside / "report.html")
    for label, wanted in (("a page that is a link", rows["20261210T101500Z-12-0000"]["id"]),
                          ("a folder that is a link", rows["20261214T101500Z-12-0000"]["id"]),
                          ("a path", str(outside / "report.html")), ("a relative path", "../../outside")):
        code, reply, _ = nautaz("reports", "open", wanted, **desktop)
        r.check(f"N11 {label} is not opened", code != 0 and not reply["ok"], reply)
    r.check("N11 nothing else was opened", len(opened(log)) == 1, opened(log))

    # --- removing (N07) ------------------------------------------------------------------------------
    before = tree(shop)
    removed = result("projects", "remove", "Tienda")
    r.check("N07 removing says that files were not touched", "not" in json.dumps(removed) and tree(shop) == before, removed)
    r.check("N09 its reports are no longer looked for", all(row["kind"] == "evidence"
            for row in result("reports", "list")["reports"]))
    registry.write_text("{ broken")
    listing = result("projects", "list")
    r.check("N07 an unreadable projects.json is explained", listing["projects"] == [] and listing["problem"], listing)
    result("projects", "add", shop)
    kept = [path for path in registry.parent.iterdir() if path != registry and path.name.startswith("projects.json")]
    r.check("N07 and kept aside when a new one is written", [path.read_text() for path in kept] == ["{ broken"], kept)


if __name__ == "__main__":
    sys.exit(main())
