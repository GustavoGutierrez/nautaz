#!/usr/bin/env python3
"""Spec 057 phases 2 to 4 window E2E: «Inicio», «Proyectos» and «Informes», from a window with
no engine to a real run on the engine it installs.

Needs the folder `scripts/package_linux_engines.py` wrote. Opens the base's window on the
existing DISPLAY (never Xephyr), with an isolated HOME, its own socket, keys made for this run
and a fake `xdg-open`; it drives the `ui.projects` and `ui.reports` hooks (the same paths as
the buttons): add a project → run refused, nothing written → read and open old reports →
install Chromium → restart → run it, one passing and one failing → its report → cancel a run →
close during a run → remove the project → remove the engine: reports can still be read.

    python3 scripts/package_linux_engines.py --out-dir DIR
    python3 examples/e2e_s3_library_ui.py DIR --monitor DP-0 [--shots SHOTS]
"""
import argparse
import json
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from e2e_s3_canopy import Results, own_window, wait_for  # noqa: E402
from e2e_s3_engines055 import Packages, unpack_base  # noqa: E402
from e2e_s3_engines_ui import Window as EnginesWindow, resize  # noqa: E402
from e2e_s3_library057 import (HOSTILE, SECRET, STARTED, opened, tree, write_evidence, write_opener,  # noqa: E402
                               write_project, write_run)
from e2e_s3_replay044b import start_fixture  # noqa: E402

DAY = 86_400_000


class Window(EnginesWindow):
    def hook(self, page, **params):
        """The answer of a hook once nothing is being read or done."""
        reply = self.stdin(f"ui.{page}", params)
        if not reply["ok"]:
            return reply["error"]
        done = wait_for(lambda: (lambda s: s if s["loaded"] and not s["busy"] else None)(
            self.stdin(f"ui.{page}", {})["result"]), 30)
        assert done, self.stdin(f"ui.{page}", {})
        return done

    def projects(self, **params):
        return self.hook("projects", **params)

    def reports(self, **params):
        return self.hook("reports", **params)

    def view(self, **params):
        return self.stdin("ui.view", params)["result"]

    def run_until(self, wanted, timeout=120):
        """The run once `wanted(run)`; every state it had meanwhile."""
        seen, end = [], time.monotonic() + timeout
        while time.monotonic() < end:
            run = self.stdin("ui.projects", {})["result"]["run"]
            if not seen or seen[-1] != run["text"]:
                seen.append(run["text"])
            if wanted(run):
                return run, seen
            time.sleep(0.03)
        raise TimeoutError(seen)


def runners(sock):
    """Processes of a project run against `sock`."""
    out = subprocess.run(["pgrep", "-af", f"projects run .*{sock}"], capture_output=True, text=True).stdout
    return out.splitlines()


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("packages", type=pathlib.Path)
    parser.add_argument("--monitor")
    parser.add_argument("--shots", type=pathlib.Path)
    parser.add_argument("--base-binary", type=pathlib.Path, help="another base executable of the same version")
    options = parser.parse_args()
    if not os.environ.get("DISPLAY"):
        raise SystemExit("needs DISPLAY (the window opens on the existing display)")
    if options.shots:
        options.shots.mkdir(parents=True, exist_ok=True)
    work = pathlib.Path(tempfile.mkdtemp(prefix="nautaz-e2e-library-ui-"))
    r, windows = Results(), []
    fixture, base = start_fixture(work)
    try:
        body(options, work, base, r, windows)
    except Exception as error:  # noqa: BLE001 - recorded as a FAIL, never hidden
        import traceback

        traceback.print_exc()
        r.check(f"script completed without exception ({type(error).__name__})", False, str(error))
    finally:
        for window in windows:
            window.stop()
        fixture.terminate()
        if r.failed:
            print((work / "nautaz.err").read_text(errors="replace")[-3000:], file=sys.stderr)
        subprocess.run(["chmod", "-R", "u+w", work], check=False)
        shutil.rmtree(work, ignore_errors=True)
    print(f"\n{r.passed} passed, {r.failed} failed")
    return 1 if r.failed else 0


def body(options, work, base, r, windows):
    packages = options.packages.resolve()
    bundle = unpack_base(packages, work / "base")
    binary = options.base_binary.resolve() if options.base_binary else bundle / "bin/nautaz"
    home, shop, artifacts = work / "home", work / "Tienda Ñandú", work / "artifacts"
    home.mkdir()
    shop.mkdir()
    (work / "run").mkdir(mode=0o700)
    log = write_opener(work / "bin")
    env = {key: os.environ[key] for key in ("DISPLAY", "XAUTHORITY", "LANG") if key in os.environ} | {"NAUTAZ_NO_UPDATE_CHECK": "1"}
    env |= {"HOME": str(home), "XDG_RUNTIME_DIR": str(work / "run"), "NAUTAZ_ARTIFACTS": str(artifacts),
            "PATH": f"{work / 'bin'}:{os.environ['PATH']}"}

    def nautaz(*argv):
        done = subprocess.run([str(binary), *argv], capture_output=True, text=True, timeout=120,
                              stdin=subprocess.DEVNULL, env=env)
        lines = done.stdout.strip().splitlines()
        return done.returncode, json.loads(lines[-1]) if lines else None, done.stderr

    def start(**extra):
        app = Window(binary, work, {**env, **extra}, options.monitor, options.shots)
        windows.append(app)
        r.check("the window opens", app.wait_ready())
        app.settle()
        return app

    made = Packages(packages, work, nautaz)
    engine, key = made.make("engine"), f"{made.key}.pub.json"

    # --- «Inicio» without an engine (N13) -------------------------------------------------------
    app = start()
    home_page = app.view()["library"]
    r.check("N13 with no space open the window starts at «Inicio»", home_page["page"] == "home" and all(
        home_page["home"][door] for door in ("agents", "projects", "reports", "engines")), home_page)
    r.check("N13 opening it wrote nothing", tree(home) == {}, tree(home))
    for theme, locale in (("light", "es"), ("dark", "en")):
        app.look(theme, locale)
        app.shot(f"01-home-{theme}-{locale}")
        state = app.projects(open=True)
        app.shot(f"02-projects-empty-{theme}-{locale}")
        r.check(f"N07 no projects yet ({locale})", state["projects"] == [] and state["failure"] is None, state)
        state = app.reports(open=True)
        app.shot(f"03-reports-empty-{theme}-{locale}")
        r.check(f"N09 no reports yet ({locale})", state["reports"] == [] and state["failure"] is None, state)
        app.reports(back=True)
        r.check("N13 back leads to «Inicio»", app.view()["library"]["page"] == "home")

    # --- a project (N07) -------------------------------------------------------------------------
    app.look("light", "es")
    app.projects(form="add")
    r.check("N07 the folder is required", "message" in app.projects(submit=True))
    app.projects(set={"folder": str(work / "nowhere")})
    state = app.projects(submit=True)
    r.check("N07 a folder that is not there is explained and the form stays", state["failure"]["text"]
            and state["form"] is not None and state["projects"] == [], state)
    app.shot("04-add-failure-light-es")
    profile = write_project(shop, base)
    good = profile.read_text()
    app.projects(picked="file://" + str(shop).replace(" ", "%20"))
    state = app.projects(submit=True)
    r.check("N07 a chosen folder is added and selected", len(state["projects"]) == 1 and state["form"] is None
            and state["selected"] == state["projects"][0]["id"] and state["notice"], state)
    profile.write_text(good.replace('"desktop"', '"watch"'))
    state = app.projects(refresh=True)
    r.check("N07 a mistake in its file says where", state["projects"][0]["valid"] is False
            and state["projects"][0]["problems"][0]["location"] == "viewports[0]" and state["projects"][0]["blocked"], state)
    app.shot("05-project-invalid-light-es")
    profile.write_text(good)
    app.projects(refresh=True)
    fresh = work / "fresh"
    fresh.mkdir()
    app.projects(form="create")
    app.projects(set={"folder": str(fresh), "baseUrl": base})
    app.shot("06-create-light-es")
    state = app.projects(submit=True)
    created = tree(fresh)
    r.check("N07 a first project is created and is valid", len(state["projects"]) == 2 and len(created) == 2
            and next(p for p in state["projects"] if p["name"] == "fresh")["valid"], state)
    app.projects(form="create")
    app.projects(set={"folder": str(fresh)})
    state = app.projects(submit=True)
    r.check("N07 it never writes over one", state["failure"]["code"] == "PROJECT_EXISTS" and tree(fresh) == created, state)
    app.projects(form=False)
    state = app.projects(folder=True)
    r.check("D1 its folder opens to edit it", opened(log) == [str(fresh)] and state["failure"] is None, opened(log))

    # --- no engine: nothing runs (N08) -------------------------------------------------------------
    project = next(p["id"] for p in state["projects"] if p["name"] != "fresh")
    app.projects(select=project)
    before = tree(shop)
    refused = app.projects(run=True)
    r.check("N08 without an engine it says which one is missing", "Chromium" in refused.get("message", ""), refused)
    r.check("N08 and starts and writes nothing", app.projects()["run"] is None and tree(shop) == before
            and not runners(app.sock))
    app.shot("07-project-no-engine-light-es")
    app.look("dark", "en")
    app.shot("08-project-no-engine-dark-en")

    # --- old reports (N09 to N11) ------------------------------------------------------------------
    write_run(shop, "20261208T101500Z-12-0000")
    write_run(shop, "20261209T101500Z-12-0000", "failed", 1, STARTED + DAY, HOSTILE, engine=False)
    cut = write_run(shop, "20261210T101500Z-12-0000", "failed", 1, STARTED + 2 * DAY)
    (cut / "summary.json").write_text('{"schema": "nautaz.project-run/v1", "pro')
    evidence = write_evidence(artifacts)
    state = app.reports(open=True)
    rows = {row["name"]: row for row in state["reports"]}
    r.check("N09 runs and evidence are listed, the damaged one too", len(rows) == 4
            and rows[cut.name]["state"] != "ok", rows)
    r.check("N09 an engine nobody recorded reads as unknown", rows["20261209T101500Z-12-0000"]["engine"] is None
            and "not recorded" in rows["20261209T101500Z-12-0000"]["line"], rows["20261209T101500Z-12-0000"])
    state = app.reports(select=rows["20261209T101500Z-12-0000"]["id"])
    text = json.dumps(state["detail"], ensure_ascii=False)
    r.check("N10 the detail is inert text", "Paying confirms" in text and not any(c in text for c in "\x1b\u202e\u2066"), text)
    app.shot("09-report-failed-dark-en")
    app.look("light", "es")
    app.shot("10-report-failed-light-es")
    app.reports(select=rows[evidence.name]["id"])
    app.shot("11-evidence-light-es")
    app.reports(select=rows[cut.name]["id"])
    app.shot("12-report-damaged-light-es")
    app.reports(select=rows["20261208T101500Z-12-0000"]["id"])
    r.check("N11 nothing was opened by itself", len(opened(log)) == 1)
    state = app.reports(openReport=True)
    r.check("N11 its page opens on the person's order", opened(log)[1:]
            == [str(shop / "qa-out/shop/20261208T101500Z-12-0000/report.html")] and state["notice"], opened(log))
    state = app.reports(filter={"result": "failed"})
    r.check("N09 filter by result", [row["name"][:8] for row in state["reports"]] == ["20261209"], state["reports"])
    state = app.reports(filter={"project": next(p["id"] for p in app.projects()["projects"] if p["name"] == "fresh")})
    r.check("N09 filters that match nothing", state["reports"] == [])
    app.shot("13-reports-filtered-light-es")
    app.reports(filter={"project": None, "result": None})
    if options.shots:
        resize(own_window(app.process.pid), 720, 480)
        app.reports(select=rows["20261209T101500Z-12-0000"]["id"])
        app.shot("14-reports-narrow-light-es")
        app.reports(select=None)
        app.shot("15-reports-narrow-list-light-es")
        app.projects(open=True)
        app.shot("16-projects-narrow-light-es")
        app.view(page="home")
        app.shot("17-home-narrow-light-es")
        resize(own_window(app.process.pid), 1400, 900)

    # --- install Chromium and restart -----------------------------------------------------------------
    app.view(page="home")
    app.shot("18-home-data-light-es")
    app.engines(form=True)
    app.engines(set={"descriptor": str(engine), "key": key})
    app.do(review=True)
    state = app.do(install=True)
    r.check("Chromium is installed", state["active"] and state["restart"] == "first", state)
    app.view(prefs={"open": False})
    app.shot("19-home-restart-light-es")
    assert app.engines(restart=True)["ok"]
    ready = wait_for(lambda: app.wait_ready(5) and app.state()["browser"] is True, 60)
    if not r.check("the window restarts with it", ready):
        return
    app.settle()

    # --- secrets (N08) ----------------------------------------------------------------------------------
    app.projects(open=True)
    app.projects(select=project)
    refused = app.projects(run=True)
    r.check("N08 the missing secret is named", "PASSWORD" in refused.get("message", ""), refused)
    app.shot("20-secret-missing-light-es")
    app.stop()
    r.check("it closes cleanly", app.process.returncode == 0, app.process.returncode)
    app = start(NAUTAZ_SECRET_PASSWORD=SECRET)
    r.check("N13 the engine reads as ready", app.state()["browser"] is True)
    app.shot("21-home-engine-light-es")

    # --- a real run, one suite passing and one failing (N08) -----------------------------------------------
    old = {row["id"] for row in app.reports(open=True)["reports"]}
    app.projects(open=True)
    app.projects(select=project)
    r.check("N08 it can run", app.projects(run=True)["run"] is not None)
    r.check("N08 one at a time", "message" in app.projects(run=True))
    app.run_until(lambda run: run["phase"] != "starting")
    app.shot("22-running-light-es")
    slowest = 0.0
    while app.stdin("ui.projects", {})["result"]["run"]["active"]:
        started = time.monotonic()
        app.call("capabilities")
        slowest = max(slowest, time.monotonic() - started)
        time.sleep(0.02)
    r.check(f"N08 the window answers while it runs (worst {slowest * 1000:.0f} ms)", slowest < 1.0)
    run, _ = app.run_until(lambda run: not run["active"])
    r.check("N08 it ends as failed, with its report", run["phase"] == "finished" and run["result"] == "failed"
            and run["report"], run)
    r.check("N08 its spaces are closed", app.call("space.list") == [])
    app.shot("23-run-failed-light-es")
    app.projects(report=True)
    state = app.reports()
    row = next(row for row in state["reports"] if row["id"] == run["report"])
    r.check("N08 the report of the run is selected, new and names the engine", state["selected"] == run["report"]
            and row["id"] not in old and row["engine"], row)
    cells = state["detail"]["cells"]
    r.check("N08 one suite passed and the other failed", len(cells) == 2 and len(state["detail"]["failures"]) == 1
            and "Paying confirms" in state["detail"]["failures"][0]["title"], state["detail"])
    app.look("dark", "en")
    app.shot("24-run-report-dark-en")
    r.check("N08 no secret value is written anywhere", not [path for folder in (home, shop, artifacts, work / "nautaz.err")
            for path in ([folder] if folder.is_file() else folder.rglob("*"))
            if path.is_file() and path.stat().st_size < 1 << 22 and SECRET.encode() in path.read_bytes()])
    # Only the passing suite.
    profile.write_text(json.dumps({**json.loads(good), "suites": json.loads(good)["suites"][:1]}))
    app.projects(open=True)
    app.projects(refresh=True)
    app.projects(run=True)
    run, _ = app.run_until(lambda run: not run["active"])
    r.check("N08 and a run that passes", run["result"] == "passed" and run["report"], run)
    app.shot("25-run-passed-dark-en")

    # --- cancel (N08) ---------------------------------------------------------------------------------
    slow = [{"id": f"slow{n}", "features": ["features/known-failure.feature"]} for n in range(8)]
    profile.write_text(json.dumps({**json.loads(good), "suites": slow}))
    app.projects(refresh=True)
    app.projects(run=True)
    app.run_until(lambda run: run["done"] >= 1)
    app.projects(cancelRun=True)
    run, seen = app.run_until(lambda run: not run["active"])
    r.check("N08 a run is cancelled and says so", run["result"] == "cancelled" and run["report"], (run, seen))
    r.check("N08 nothing of it is left", app.call("space.list") == [] and not runners(app.sock), runners(app.sock))
    app.shot("26-run-cancelled-dark-en")

    # --- closing during a run (N08) ---------------------------------------------------------------------
    app.projects(run=True)
    app.run_until(lambda run: run["done"] >= 1)
    app.stop()
    r.check("N08 closing Nautaz ends the run", app.process.returncode == 0 and not runners(app.sock),
            (app.process.returncode, runners(app.sock)))
    app = start(NAUTAZ_SECRET_PASSWORD=SECRET)
    newest = max(app.reports(open=True)["reports"], key=lambda row: row["name"][:16] if row["name"][:2] == "20" else "")
    r.check("N08 and it never shows as passed", newest["status"] and newest["id"] != run["report"]
            and newest["status"] != "Passed", newest)

    # --- the page and the spaces (N13) ----------------------------------------------------------------------
    space = app.call("space.create", {"viewport": {"width": 900, "height": 600}})["space"]
    app.call("navigate", {"space": space, "url": base + "/cart"})
    app.call("wait", {"space": space, "condition": {"kind": "load"}, "timeoutMs": 20000})
    r.check("N13 a page stays while a space opens", app.view()["library"]["page"] == "reports")
    app.view(page="home")
    r.check("N13 «Inicio» is reachable with spaces open", app.view()["library"]["page"] == "home")
    app.shot("27-home-with-spaces-dark-en")
    r.check("N13 choosing a space leads back to it", app.view(select=space)["library"]["page"] == "spaces"
            and wait_for(lambda: app.view()["panels"], 5))
    app.shot("28-space-dark-en")
    app.call("space.close", {"space": space})

    # --- remove the project and the engine ---------------------------------------------------------------------
    profile.write_text(good)
    before = tree(shop)
    app.projects(open=True)
    app.projects(select=project)
    state = app.projects(remove=True)
    r.check("N07 removing asks first", state["confirm"] == project and len(state["projects"]) == 2, state)
    app.shot("29-remove-dark-en")
    state = app.projects(confirm=True)
    r.check("N07 removed from Nautaz, its files intact", len(state["projects"]) == 1 and tree(shop) == before
            and state["notice"], state)
    app.projects(form="add")
    app.projects(set={"folder": str(shop)})
    app.projects(submit=True)
    app.stop()
    # The window cannot remove the engine it runs on: from outside, once closed.
    code, reply, err = nautaz("engines", "remove", "chromium", "--yes")
    r.check("the engine is removed", code == 0, (reply, err))
    app = start()
    r.check("N13 no engine again", app.state()["browser"] is False and app.state()["missing"])
    app.look("light", "es")
    state = app.reports(open=True)
    kept = {row["id"] for row in state["reports"]}
    r.check("N09 every report is still there", old <= kept and run["report"] in kept, len(kept))
    state = app.reports(select=run["report"])
    r.check("N10 and can be read", state["detail"]["cells"], state["detail"])
    app.shot("30-reports-no-engine-light-es")
    app.stop()


if __name__ == "__main__":
    sys.exit(main())
