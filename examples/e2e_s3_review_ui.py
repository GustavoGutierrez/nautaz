#!/usr/bin/env python3
"""Spec 043 window E2E: the inspector's «Accesibilidad» and «Comparar» tabs, the review
simulations and the «Viewports» previews (real CEF, desktop window, local fixtures).

  V1  a defective page in a review group of three viewports: «Auditar» in each panel gives
      the same findings (ids and fingerprints) as the protocol `audit`; results per panel.
  V2  a second run gives the same findings and fingerprints (stable).
  V3  filters by status, rule and text; coverage and the WCAG-EM disclaimer are reported.
  V4  selecting a row highlights its element with Canopy (a frame finding cannot).
  V5  «Proponer comprobación» gives a typed `audit` step; running it fails on the defect and
      passes after the fix (same row, fixed page).
  V6  «Abrir evidencia»: without a session it says so; with one it exports and opens the
      report (dryRun).
  V7  simulations: site preference vs rendering, each removable without touching the rest.
  V8  «Comparar» on the group: style values per space with the differences, notFound and
      ambiguous with the matches; align; proposed style check.
  V9  «Viewports» previews share one proportional scale.
  V10 a valid fixture yields zero `fail` in the three viewports (false-positive rate).
  Screenshots (--shots DIR): light ES and dark EN of both tabs, simulations and Viewports.

Usage:
  export LD_LIBRARY_PATH=$PWD/target/debug
  DISPLAY=:1 python3 examples/e2e_s3_review_ui.py $PWD/target/debug/nautaz --shots DIR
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
from e2e_s3_canopy import App, Results, own_window, wait_for  # noqa: E402
import e2e_s3_audit043 as audit_fixture  # noqa: E402
import e2e_s3_review043c as review_fixture  # noqa: E402


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    parser.add_argument("--shots", default=None)
    parser.add_argument("--monitor", default=None)
    options = parser.parse_args()
    binary = str(pathlib.Path(options.binary).resolve())
    shots = pathlib.Path(options.shots) if options.shots else None
    if shots:
        shots.mkdir(parents=True, exist_ok=True)
    work = pathlib.Path(tempfile.mkdtemp(prefix="nautaz-e2e-043review-"))
    home = work / "home"
    home.mkdir()
    env = dict(os.environ, LD_LIBRARY_PATH=str(pathlib.Path(binary).parent), HOME=str(home),
               XDG_CONFIG_HOME=str(home / ".config"), XDG_DATA_HOME=str(home / ".local/share"),
               NAUTAZ_ARTIFACTS=str(work / "artifacts"), NAUTAZ_CONFIG_DIR=str(work / "config"),
               NAUTAZ_PROFILE=str(work / "profile"))
    xauth = pathlib.Path(os.environ.get("XAUTHORITY") or pathlib.Path.home() / ".Xauthority")
    if xauth.exists():
        env["XAUTHORITY"] = str(xauth)
    env.pop("NAUTAZ_THEME", None)
    frame_holder = [""]
    frames = audit_fixture.serve(frame_holder)
    server = audit_fixture.serve(frame_holder)
    frame_holder[0] = f"http://127.0.0.1:{frames.server_address[1]}"
    base = f"http://127.0.0.1:{server.server_address[1]}"
    shop_server = review_fixture.serve()
    shop = f"http://127.0.0.1:{shop_server.server_address[1]}"
    r = Results()
    app = App(binary, work, env, window=True, monitor=options.monitor)
    wid = None
    panels_report = {}

    def capture(name):
        if shots and wid:
            time.sleep(1.5)
            subprocess.run(["import", "-window", wid, str(shots / name)], check=False)
            print("shot:", shots / name, flush=True)

    def review(params=None):
        return app.stdin("ui.review", params or {}, timeout=120)

    def wait_loaded(spaces):
        for space in spaces:
            app.call("wait", {"space": space, "condition": {"kind": "load"}, "timeoutMs": 30000}, timeout=40)
        time.sleep(0.8)

    def ids(audit):
        return sorted(row["findingId"] for row in (audit or {}).get("rows", []))

    try:
        if not r.check("V0 window ready on its own socket", app.wait_ready()):
            print((work / "nautaz.err").read_text()[-3000:])
            return 1
        wid = own_window(app.process.pid) if shots else None
        app.stdin("ui.settings", {"locale": "es", "theme": "light"})
        app.stdin("ui.view", {"inspector": {"open": True, "height": 430}})
        sec = review()["result"]["section"]
        r.check("V0 nothing audited yet; disclaimer present",
                sec["audit"] is None and "WCAG-EM" in sec["disclaimer"], sec)

        created = app.stdin("ui.group", {"create": True}, timeout=90)
        group = created["result"]["group"]
        members = [m["space"] for m in group["members"]]
        app.call("group", {"action": "navigate", "group": group["id"], "url": f"{base}/defect"})
        wait_loaded(members)

        # V1: «Auditar» per panel = protocol audit.
        first = {}
        for space, name in zip(members, ["mobile", "tablet", "desktop"]):
            review({"space": space, "tab": "accessibility"})
            reply = review({"space": space, "audit": True})
            section = (reply.get("result") or {}).get("section") or {}
            audit = section.get("audit") or {}
            protocol = app.call("audit", {"space": space, "limit": 200})
            same = ids(audit) == sorted(f["findingId"] for f in protocol["findings"])
            r.check(f"V1 {name}: the tab lists the protocol's findings ({len(ids(audit))})",
                    reply.get("ok") and same and audit["counts"]["fail"] == protocol["summary"]["fail"],
                    {"tab": ids(audit), "protocol": [f["findingId"] for f in protocol["findings"]]})
            first[space] = ids(audit)
            panels_report[name] = {"counts": audit.get("counts"), "viewport": audit.get("viewport"),
                                   "coverage": audit.get("coverage")}
            if name == "mobile":
                capture("review-accessibility-light-es.png")
        r.check("V1 the overflow failure depends on the viewport (mobile has it, desktop not)",
                any(i.startswith("overflow.document") for i in first[members[0]])
                and not any(i.startswith("overflow.document") for i in first[members[2]]), first)
        r.check("V3 coverage: the cross-origin iframe is listed as not audited (partial)",
                panels_report["mobile"]["coverage"]["uncovered"] >= 1
                and panels_report["mobile"]["coverage"]["partial"] is True, panels_report["mobile"])

        # V2: second run, same ids.
        again = {s: ids(review({"space": s, "audit": True})["result"]["section"]["audit"]) for s in members}
        r.check("V2 a second run gives the same findings and fingerprints in the three panels",
                again == first, {"first": first, "again": again})

        # V3: filters.
        mobile = members[0]
        review({"space": mobile, "tab": "accessibility"})
        sec = review({"space": mobile, "filter": {"status": "fail", "rule": "img.alt", "text": ""}})["result"]["section"]
        rows = {row["findingId"]: row for row in sec["audit"]["rows"]}
        visible = sec["audit"]["visible"]
        r.check("V3 status + rule filters keep only failing img.alt rows",
                visible and all(rows[i]["rule"] == "img.alt" and rows[i]["status"] == "fail" for i in visible)
                and all(rows[i]["wcag"] == "1.1.1" for i in visible), visible)
        word = next(row["locator"] for row in rows.values() if row["rule"] == "form.label")
        sec = review({"space": mobile, "filter": {"status": "all", "rule": None, "text": word.upper()}})["result"]["section"]
        r.check("V3 text filter by locator/summary (case-insensitive)",
                sec["audit"]["visible"] and all(word.lower() in (rows[i]["locator"] + rows[i]["summary"]).lower()
                                                 for i in sec["audit"]["visible"]),
                {"word": word, "visible": sec["audit"]["visible"]})
        review({"space": mobile, "filter": {"status": "all", "rule": None, "text": ""}})

        # V4: highlight.
        target = next(row for row in rows.values() if row["highlightable"] and row["status"] == "fail")
        reply = review({"space": mobile, "select": target["findingId"]})
        status = app.call("canopy", {"space": mobile, "action": "status"})
        r.check("V4 selecting a row highlights its element (Canopy highlight active)",
                reply.get("ok") and reply["result"]["section"]["selected"] == target["findingId"]
                and "drawings" in status.get("active", []), status)
        capture("review-selected-light-es.png")
        framed = next((row for row in rows.values() if "››" in row["locator"]), None)
        if framed:
            reply = review({"space": mobile, "select": framed["findingId"]})
            r.check("V4 a finding inside a frame is not highlighted (says so)",
                    reply.get("ok") and reply["result"].get("highlighted") is False, reply)

        # V5: propose + run check on the shop fixture (defect, then fixed).
        loose = app.call("space.create", {"viewport": {"width": 1024, "height": 700}})["space"]
        app.call("navigate", {"space": loose, "url": f"{shop}/shop"})
        wait_loaded([loose])
        review({"space": loose, "tab": "accessibility"})
        sec = review({"space": loose, "audit": True})["result"]["section"]
        alt = next(row for row in sec["audit"]["rows"] if row["rule"] == "img.alt" and row["status"] == "fail")
        proposed = review({"space": loose, "propose": alt["findingId"]})
        check = (proposed.get("result") or {}).get("check") or {}
        r.check("V5 «Proponer comprobación» gives a typed audit step with assert and a scope",
                check.get("op") == "audit" and check.get("assert") is True and check.get("scope")
                and check.get("rules") == ["img.alt"], check)
        reply = review({"space": loose, "runCheck": alt["findingId"]})
        state = reply["result"]["section"]["checks"].get(alt["findingId"]) if reply.get("result") else None
        if state is None:
            state = (reply.get("error") or {}).get("section", {}).get("checks", {}).get(alt["findingId"])
        r.check("V5 the check fails while the defect is there (EXPECT_FAILED)",
                isinstance(state, dict) and "fails" in state, reply)
        capture("review-proposed-light-es.png")
        app.call("navigate", {"space": loose, "url": f"{shop}/shop?fixed=1"})
        wait_loaded([loose])
        reply = review({"space": loose, "runCheck": alt["findingId"]})
        r.check("V5 the same check passes after the fix",
                reply.get("ok") and reply["result"]["section"]["checks"].get(alt["findingId"]) == "passes", reply)
        app.call("navigate", {"space": loose, "url": f"{shop}/shop"})
        wait_loaded([loose])

        # V6: evidence.
        reply = review({"space": loose, "openEvidence": True, "dryRun": True})
        notice = ((reply.get("error") or {}).get("section") or {}).get("notice") or ""
        r.check("V6 without an evidence session it says how to start one",
                (reply.get("error") or {}).get("code") == "NO_EVIDENCE" and "evidence start" in notice, reply)
        app.call("evidence", {"space": loose, "action": "start"})
        review({"space": loose, "audit": True})
        reply = review({"space": loose, "openEvidence": True, "dryRun": True})
        opened = (reply.get("result") or {}).get("opened")
        r.check("V6 with a session it exports and opens the report (dryRun)",
                reply.get("ok") and opened and pathlib.Path(opened).exists()
                and opened.endswith(".html"), reply)
        app.call("evidence", {"space": loose, "action": "stop"})

        # V7: simulations.
        review({"space": mobile, "tab": "accessibility"})
        reply = review({"space": mobile, "simulate": {"field": "colorScheme", "value": "dark"}})
        reply = review({"space": mobile, "simulate": {"field": "visionDeficiency", "value": "achromatopsia"}})
        sims = {s["field"]: s for s in reply["result"]["section"]["simulations"]}
        r.check("V7 two simulations on, each with what it changes",
                sims["colorScheme"]["value"] == "dark" and sims["colorScheme"]["kind"] == "sitePreference"
                and "@media" in sims["colorScheme"]["kindText"]
                and sims["visionDeficiency"]["value"] == "achromatopsia"
                and sims["visionDeficiency"]["kind"] == "rendering"
                and sims["forcedColors"]["kind"] == "rendering", sims)
        capture("review-simulations-light-es.png")
        reply = review({"space": mobile, "simulate": {"field": "colorScheme", "value": None}})
        sims = {s["field"]: s for s in reply["result"]["section"]["simulations"]}
        emulation = app.call("status", {"space": mobile}).get("emulation", {})
        r.check("V7 removing one keeps the other (window and protocol agree)",
                sims["colorScheme"]["value"] is None and sims["visionDeficiency"]["value"] == "achromatopsia"
                and emulation.get("colorScheme") is None and emulation.get("visionDeficiency") == "achromatopsia",
                {"sims": {k: v["value"] for k, v in sims.items()}, "emulation": emulation})
        review({"space": mobile, "simulate": {"field": "visionDeficiency", "value": None}})

        # V8: compare.
        review({"space": mobile, "tab": "compare"})
        reply = review({"space": mobile, "compare": {"read": "style", "selector": ".cta",
                                                      "properties": ["font-size", "padding-left"]}})
        cmp = (reply.get("result") or {}).get("section", {}).get("compare") or {}
        diff = {d["field"]: d["values"] for d in cmp.get("differences", [])}
        r.check("V8 style per space on the group: font-size differs on desktop",
                reply.get("ok") and [s["space"] for s in cmp["spaces"]] == members
                and diff.get("font-size") == ["16px", "16px", "20px"], cmp)
        r.check("V8 the base space's values become a proposed style check",
                (cmp.get("proposedCheck") or {}).get("expect", {}).get("font-size") == "16px", cmp.get("proposedCheck"))
        capture("review-compare-light-es.png")
        reply = review({"space": mobile, "compare": {"read": "style", "selector": "img", "properties": ["width"]}})
        cmp = reply["result"]["section"]["compare"]
        r.check("V8 an ambiguous selector shows its matches in every space",
                all(s["status"] == "ambiguous" and len(s["matches"]) >= 2 and s["total"] >= 3 for s in cmp["spaces"]), cmp)
        reply = review({"space": mobile, "compare": {"read": "style", "selector": ".desktop-only", "properties": ["color"]}})
        cmp = reply["result"]["section"]["compare"]
        r.check("V8 notFound where the element does not exist",
                [s["status"] for s in cmp["spaces"]] == ["notFound", "notFound", "ok"], cmp)
        capture("review-compare-states-light-es.png")
        reply = review({"space": mobile, "compare": {"read": "align", "from": "h2.title", "to": "#city",
                                                      "axis": "x", "mode": "start", "tolerance": 1}})
        cmp = (reply.get("result") or {}).get("section", {}).get("compare") or {}
        r.check("V8 align comparison runs in each space",
                reply.get("ok") and cmp.get("read") == "align" and len(cmp.get("spaces", [])) == 3, cmp)

        # V9: Viewports previews.
        sec = app.stdin("ui.group", {}, timeout=60)["result"]["section"]
        scale = sec["preview"]["scale"]
        r.check("V9 one preview scale fits the largest preset in the cell",
                0 < scale < 1 and 1180 * scale <= sec["preview"]["box"][1] + 0.01, sec["preview"])
        app.stdin("ui.view", {"prefs": {"open": True, "section": "viewports"}})
        time.sleep(0.5)
        capture("review-viewports-light-es.png")
        app.stdin("ui.view", {"prefs": {"open": False}})

        # V10: valid fixture.
        app.call("group", {"action": "navigate", "group": group["id"], "url": f"{base}/valid"})
        wait_loaded(members)
        fails = {}
        reviews = {}
        for space in members:
            audit = review({"space": space, "audit": True})["result"]["section"]["audit"]
            fails[space] = audit["counts"]["fail"]
            reviews[space] = audit["counts"]["review"]
        r.check("V10 valid fixture: 0 fail in the three viewports (false positives 0)",
                all(v == 0 for v in fails.values()), {"fail": fails, "review": reviews})
        panels_report["valid"] = {"fail": list(fails.values()), "review": list(reviews.values())}

        # Dark EN.
        app.call("group", {"action": "navigate", "group": group["id"], "url": f"{base}/defect"})
        wait_loaded(members)
        app.stdin("ui.settings", {"locale": "en", "theme": "dark"})
        review({"space": mobile, "tab": "accessibility"})
        sec = review({"space": mobile, "audit": True})["result"]["section"]
        r.check("V3 English disclaimer", "do not prove WCAG conformance" in sec["disclaimer"], sec["disclaimer"])
        review({"space": mobile, "simulate": {"field": "forcedColors", "value": "active"}})
        rows = sec["audit"]["rows"]
        pick = next(row for row in rows if row["highlightable"] and row["status"] == "fail")
        review({"space": mobile, "select": pick["findingId"]})
        if pick.get("check"):
            review({"space": mobile, "propose": pick["findingId"]})
        capture("review-accessibility-dark-en.png")
        review({"space": mobile, "simulate": {"field": "forcedColors", "value": None}})
        review({"space": mobile, "tab": "compare"})
        review({"space": mobile, "compare": {"read": "style", "selector": ".cta",
                                              "properties": ["font-size", "padding-left"]}})
        capture("review-compare-dark-en.png")
        app.stdin("ui.view", {"prefs": {"open": True, "section": "viewports"}})
        time.sleep(0.5)
        capture("review-viewports-dark-en.png")
        app.stdin("ui.view", {"prefs": {"open": False}})
    finally:
        app.stop()
        for s in (server, frames, shop_server):
            s.shutdown()
        shutil.rmtree(work, ignore_errors=True)
    print("panels:", json.dumps(panels_report))
    print(f"\n{r.passed} PASS / {r.failed} FAIL")
    return 0 if r.failed == 0 else 1


if __name__ == "__main__":
    sys.exit(main())
