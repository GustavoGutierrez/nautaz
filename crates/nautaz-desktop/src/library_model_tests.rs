use super::*;
use serde_json::json;

fn project(extra: Value) -> Project {
    let mut value = json!({
        "id": "p1", "name": "Shop", "folder": "/w/shop", "valid": true, "missing": false,
        "baseUrl": "http://localhost:3000/", "lastUsedAt": null,
        "problems": [], "problemsTruncated": false,
        "suites": [
            {"id": "smoke", "features": ["a.feature", "b.feature"], "scenarios": 4, "tags": ["@smoke"]},
            {"id": "full", "features": ["c.feature"], "scenarios": 1, "tags": []},
        ],
        "viewports": [{"id": "mobile", "width": 390, "height": 844}],
        "secrets": {"needed": [], "missing": []},
    });
    for (name, field) in extra.as_object().unwrap() {
        value[name] = field.clone();
    }
    Project::parse(&value).unwrap()
}

const READY: WindowFacts = WindowFacts {
    browser: true,
    socket: true,
    running: false,
};

#[test]
fn n07_a_project_says_what_it_has() {
    let shop = project(json!({}));
    assert_eq!(shop.summary(Locale::En), "2 suites · 5 scenarios");
    assert_eq!(shop.viewports, ["mobile (390 × 844)"]);
    assert_eq!(shop.state(), K::ProjectReady);
    let gone = project(json!({"valid": false, "missing": true}));
    assert_eq!(gone.state(), K::ProjectMissing);
}

#[test]
fn n08_a_run_is_blocked_by_the_first_thing_to_fix() {
    let shop = project(json!({}));
    assert_eq!(shop.blocked(READY), None);
    let no_engine = WindowFacts {
        browser: false,
        ..READY
    };
    assert_eq!(shop.blocked(no_engine), Some(K::WhyEngine));
    let secret = project(json!({"secrets": {"needed": ["PASSWORD"], "missing": ["PASSWORD"]}}));
    assert_eq!(secret.blocked(no_engine), Some(K::WhyEngine));
    assert_eq!(secret.blocked(READY), Some(K::WhySecrets));
    let bad = project(json!({"valid": false}));
    assert_eq!(bad.blocked(no_engine), Some(K::WhyInvalid));
    let facts = WindowFacts {
        socket: false,
        ..READY
    };
    assert_eq!(shop.blocked(facts), Some(K::WhySocket));
    let facts = WindowFacts {
        running: true,
        ..READY
    };
    assert_eq!(bad.blocked(facts), Some(K::WhyRunning));
}

#[test]
fn n08_only_a_run_that_says_so_passed() {
    let start = || {
        let mut run = Run::new(&project(json!({})));
        run.apply(&json!({"event": "started", "cells": 2}));
        run.apply(&json!({"event": "cellStarted", "cell": "smoke@mobile"}));
        run
    };
    let mut run = start();
    assert_eq!(run.headline(Locale::En), "Running: 0 / 2");
    assert_eq!(run.detail(Locale::En).as_deref(), Some("smoke@mobile"));
    run.apply(&json!({"event": "cellFinished", "cell": "smoke@mobile", "exit": 0}));
    assert_eq!((run.done, run.current.len()), (1, 0));
    // The process died: every cell so far passed and it is still not a pass.
    run.ended();
    assert_eq!(run.phase, Phase::Interrupted);
    assert!(!run.active());

    let mut run = start();
    run.apply(&json!({"event": "finished", "result": {
        "result": "passed", "report": "abc", "exit": 0, "tests": {"passed": 3, "failed": 0},
    }}));
    run.ended();
    assert!(
        matches!(&run.phase, Phase::Finished { result: ResultKind::Passed, report: Some(id), .. } if id == "abc")
    );
    assert_eq!(run.detail(Locale::En).as_deref(), Some("3 passed"));
    // An odd answer is not a pass.
    let mut run = start();
    run.apply(&json!({"event": "finished", "result": {"result": "PASSED"}}));
    assert_eq!(run.headline(Locale::En), tr_lib(Locale::En, K::RunUnknown));

    let mut run = Run::new(&project(json!({})));
    run.apply(&json!({"event": "refused", "error": {
        "code": "PROJECT_SECRETS_MISSING", "message": "m", "details": {"missing": ["PASSWORD"]},
    }}));
    assert_eq!(run.headline(Locale::En), tr_lib(Locale::En, K::RunRefused));
    assert!(
        run.detail(Locale::En)
            .unwrap()
            .ends_with("NAUTAZ_SECRET_PASSWORD")
    );
}

fn report(extra: Value) -> Report {
    let mut value = json!({
        "id": "r1", "kind": "run", "state": "ok", "name": "20261208T140300Z-1-abcd",
        "project": "Shop", "startedAt": 1_796_738_580_000_u64, "dateFrom": "report",
        "durationMs": 1500, "result": "passed", "tests": {"total": 3, "passed": 3, "failed": 0},
        "engine": {"name": "chromium", "version": "154.0.7544.2"},
        "bytes": 2048, "bytesTruncated": false, "html": true, "dir": "/w/shop/runs/x",
    });
    for (name, field) in extra.as_object().unwrap() {
        value[name] = field.clone();
    }
    Report::parse(&value).unwrap()
}

#[test]
fn n10_a_report_never_guesses() {
    let ok = report(json!({}));
    assert_eq!(ok.status(), (K::Passed, Tone::Good));
    assert!(ok.line(Locale::En, 0).contains("Chromium 154 · "));
    let unknown = report(json!({"engine": null, "tests": null, "result": "unknown"}));
    assert!(unknown.line(Locale::En, 0).contains("engine not recorded"));
    let facts = unknown.facts(Locale::En, 0);
    assert!(facts.contains(&("Tests".into(), "Not recorded".into())));
    assert!(facts.contains(&("Engine".into(), "Not recorded".into())));
    // What cannot be read never shows a result, even if a row carried one.
    for (state, key) in [
        ("incomplete", K::Incomplete),
        ("unknownSchema", K::UnknownSchema),
        ("tooLarge", K::TooLarge),
        ("refused", K::Refused),
        ("unreadable", K::Unreadable),
        ("something new", K::Unreadable),
    ] {
        let bad = report(json!({"state": state, "dateFrom": "folder"}));
        assert_eq!(bad.status(), (key, Tone::Warning));
        assert!(bad.hint().is_some());
    }
    let cut = report(json!({"bytesTruncated": true}));
    assert!(cut.size(Locale::En).starts_with("Over "));
}

#[test]
fn n11_hostile_text_is_one_plain_line() {
    let odd = report(json!({"project": "a\u{202e}b\nc\u{1b}[31m\u{2066}"}));
    assert_eq!(odd.title(Locale::En), "a b c [31m ");
    let detail = Detail::parse(
        &json!({"failures": [{"name": "x\ny", "message": "<b>\u{200b}hi</b>"}], "stepsTruncated": true}),
        Locale::En,
    );
    assert_eq!(detail.failures[0].title, "x y");
    assert_eq!(detail.failures[0].note.as_deref(), Some("<b> hi</b>"));
    assert!(detail.cut);
}

#[test]
fn n09_dates_and_places_read_well() {
    assert_eq!(format_date(0, 0), "1970-01-01 00:00");
    assert_eq!(format_date(951_782_400_000, 0), "2000-02-29 00:00");
    assert_eq!(format_date(951_782_400_000, -3600), "2000-02-28 23:00");
    assert_eq!(format_date(u64::MAX, 0), "9999-12-31 23:59");
    assert_eq!(Period::All.since(5), None);
    assert_eq!(Period::Day.since(86_400_005), Some(5));
    let reports = Reports::parse(&json!({"reports": [], "truncated": true, "sources": [
        {"kind": "run", "project": "Shop", "state": "outside"},
        {"kind": "run", "project": "New", "state": "empty"},
        {"kind": "evidence", "project": null, "state": "unreadable"},
    ]}));
    assert!(reports.cut);
    let notes = reports.source_notes(Locale::En);
    assert_eq!(notes.len(), 2);
    assert!(notes[0].contains("Shop") && notes[1].contains("the evidence"));
}
