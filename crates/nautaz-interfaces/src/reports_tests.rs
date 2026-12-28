use super::*;

/// A folder of its own, removed at the end.
pub(crate) struct Temp(pub PathBuf);

impl Temp {
    pub fn new() -> Self {
        use std::sync::atomic::{AtomicU32, Ordering};
        static N: AtomicU32 = AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!(
            "nautaz-reports-test-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&path).unwrap();
        Self(std::fs::canonicalize(path).unwrap())
    }

    pub fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const PROFILE: &str = r#"{"schema":"nautaz.project/v1","name":"shop","artifactsDir":"out",
  "suites":[{"id":"a","features":["features/gone.feature"]}]}"#;

fn project(temp: &Temp) -> Source {
    let profile = temp.write("shop/nautaz.project.json", PROFILE);
    Source::project(&projects::Entry {
        id: "p1".into(),
        profile,
        name: "Shop".into(),
        last_used_at: None,
    })
}

fn summary(started: u64, status: &str, exit: i32) -> Value {
    json!({
        "schema": PROJECT_RUN_SCHEMA, "project": "shop", "runId": "x", "dir": "/etc",
        "startedAt": started, "durationMs": 1500, "exit": exit, "status": status,
        "cells": [{"id": "a", "suite": "a", "status": status, "features": []}],
        "report": "report.html", "tests": {"tests": 1, "passed": 1, "failed": 0},
    })
}

const RUN: &str = "20261208T101500Z-12-0000";

fn run_with(temp: &Temp, name: &str, text: &str) {
    temp.write(&format!("shop/out/shop/{name}/summary.json"), text);
}

fn rows(sources: &[Source], filter: &Filter) -> Vec<Value> {
    list(sources, filter)["reports"].as_array().unwrap().clone()
}

fn only(sources: &[Source]) -> Value {
    let rows = rows(sources, &Filter::default());
    assert_eq!(rows.len(), 1, "{rows:?}");
    rows[0].clone()
}

#[test]
fn n09_dates_read_both_ways() {
    assert_eq!(run_date(RUN), Some(1_796_724_900_000));
    assert_eq!(rfc3339_utc(1_796_724_900_000), "2026-12-08T10:15:00Z");
    assert_eq!(parse_date("1970-01-02", false).unwrap(), 86_400_000);
    assert_eq!(parse_date("1970-01-01", true).unwrap(), 86_399_999);
    assert_eq!(
        parse_date("2024-02-29T00:00:01Z", false).unwrap(),
        1_709_164_801_000
    );
    for bad in [
        "",
        "2025-02-29",
        "2026-13-01",
        "2026-1-1",
        "+026-01-01",
        "yesterday",
        "2026-01-01T10:00",
        "2026-01-01T24:00:00Z",
    ] {
        assert_eq!(
            parse_date(bad, false).unwrap_err().code,
            "INVALID_ARGUMENT",
            "{bad}"
        );
    }
    for bad in [
        "20261208T101500Z",
        "20261208T101500Z-12",
        "x-20261208T101500Z-1-0000",
        "20261299T101500Z-1-0000",
        "é0261208T101500Z-1-0000",
    ] {
        assert_eq!(run_date(bad), None, "{bad}");
    }
}

#[test]
fn n09_a_run_passes_only_when_all_of_it_did() {
    let temp = Temp::new();
    let result = |value: Value| {
        run_with(&temp, RUN, &value.to_string());
        only(&[project(&temp)])["result"].clone()
    };
    assert_eq!(result(summary(5, "passed", 0)), "passed");
    assert_eq!(result(summary(5, "failed", 1)), "failed");
    assert_eq!(result(summary(5, "failed", EXIT_CANCELLED)), "cancelled");
    // It contradicts itself.
    assert_eq!(result(summary(5, "passed", 1)), "unknown");
    let mut partial = summary(5, "passed", 0);
    partial["cells"][0]["status"] = json!("notRun");
    assert_eq!(result(partial.clone()), "unknown");
    partial["cells"] = json!([]);
    assert_eq!(result(partial), "unknown");
}

#[test]
fn n09_entries_that_cannot_be_read_are_listed_as_what_they_are() {
    let temp = Temp::new();
    let whole = summary(1, "passed", 0).to_string();
    run_with(&temp, RUN, &whole);
    run_with(&temp, "20261208T101501Z-12-0000", &whole[..whole.len() / 2]);
    run_with(
        &temp,
        "20261208T101502Z-12-0000",
        r#"{"schema":"nautaz.project-run/v9","cells":7}"#,
    );
    run_with(
        &temp,
        "20261208T101503Z-12-0000",
        r#"{"schema":"nautaz.project-run/v1","cells":7}"#,
    );
    run_with(&temp, "20261208T101504Z-12-0000", "");
    temp.write("shop/out/shop/20261208T101505Z-12-0000/a/smoke.json", "{}");
    std::fs::create_dir_all(
        temp.0
            .join("shop/out/shop/20261208T101506Z-12-0000/summary.json"),
    )
    .unwrap();
    let big = temp.write("shop/out/shop/20261208T101507Z-12-0000/summary.json", "");
    std::fs::File::options()
        .write(true)
        .open(big)
        .unwrap()
        .set_len(MAX_SUMMARY + 1)
        .unwrap();
    // Not reports.
    temp.write("shop/out/shop/notes/readme.txt", "x");
    temp.write("shop/out/shop/file", "x");
    // Renamed by hand, still a report.
    run_with(
        &temp,
        "before the change",
        &summary(9, "failed", 1).to_string(),
    );
    let found = list(&[project(&temp)], &Filter::default());
    let mut states: Vec<(String, String)> = found["reports"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            (
                row["name"].as_str().unwrap().into(),
                row["state"].as_str().unwrap().into(),
            )
        })
        .collect();
    states.sort();
    let states: Vec<&str> = states.iter().map(|(_, state)| state.as_str()).collect();
    assert_eq!(
        states,
        [
            "ok",
            "unreadable",
            "unknownSchema",
            "unreadable",
            "unreadable",
            "incomplete",
            "unreadable",
            "tooLarge",
            "ok"
        ]
    );
    assert_eq!(found["truncated"], false);
    for row in found["reports"].as_array().unwrap() {
        if row["state"] != "ok" {
            assert_eq!(row["result"], "unknown", "{row}");
            assert_eq!(row["dateFrom"], "folder");
        }
        // None of them is an error to look at.
        assert_eq!(
            show(&[project(&temp)], row["id"].as_str().unwrap()).unwrap()["state"],
            row["state"]
        );
    }
}

#[test]
fn n09_the_engine_is_only_what_the_report_says() {
    let temp = Temp::new();
    let mut run = summary(5, "passed", 0);
    run_with(&temp, RUN, &run.to_string());
    assert_eq!(only(&[project(&temp)])["engine"], Value::Null);
    run["engine"] = json!({"name": "chromium"});
    run_with(&temp, RUN, &run.to_string());
    assert_eq!(only(&[project(&temp)])["engine"]["name"], "chromium");

    let id = "0f0e0d0c-0b0a-4908-8706-050403020100";
    let timeline = json!({"schema": EVIDENCE_SCHEMA, "startedAt": 10, "stoppedAt": 30, "counts": {"entries": 2},
        "entries": [{"kind": "command", "op": "click", "ok": false, "code": "NO_MATCH", "tMs": 4, "args": {"a": [1]}},
                    {"kind": "console", "tMs": 5}]});
    temp.write(
        &format!("evidence/{id}/timeline.json"),
        &timeline.to_string(),
    );
    let evidence = [Source::evidence(&temp.0.join("evidence"))];
    let row = only(&evidence);
    assert_eq!(
        (&row["result"], &row["engine"], &row["durationMs"]),
        (&json!("unknown"), &Value::Null, &json!(20))
    );
    let ctrf = json!({"results": {"summary": {"tests": 2, "passed": 1, "failed": 1}},
        "extra": {"nautaz.engine": {"name": "cef", "chromium": "154.0.1"}}});
    temp.write(
        &format!("evidence/{id}/ctrf-report.json"),
        &ctrf.to_string(),
    );
    let row = only(&evidence);
    assert_eq!(row["result"], "failed");
    assert_eq!(
        row["engine"],
        json!({"name": "chromium", "version": "154.0.1"})
    );
    let detail = show(&evidence, row["id"].as_str().unwrap()).unwrap();
    assert_eq!(
        detail["steps"],
        json!([{"atMs": 4, "op": "click", "ok": false, "code": "NO_MATCH"}])
    );
}

#[test]
fn n09_filters_limits_and_order() {
    let temp = Temp::new();
    for (second, status, exit) in [(1, "passed", 0), (2, "failed", 1), (3, "passed", 0)] {
        let name = format!("20261208T10150{second}Z-12-0000");
        run_with(
            &temp,
            &name,
            &summary(run_date(&name).unwrap(), status, exit).to_string(),
        );
    }
    let sources = [project(&temp), Source::evidence(&temp.0.join("none"))];
    let started = |filter: Filter| -> Vec<u64> {
        rows(&sources, &filter)
            .iter()
            .map(|row| row["startedAt"].as_u64().unwrap() % 100_000 / 1000)
            .collect()
    };
    let by = |change: &dyn Fn(&mut Filter)| {
        let mut filter = Filter::default();
        change(&mut filter);
        started(filter)
    };
    assert_eq!(by(&|_| {}), [3, 2, 1]);
    assert_eq!(by(&|f| f.result = Some("passed".into())), [3, 1]);
    assert_eq!(by(&|f| f.project = Some("Shop".into())), [3, 2, 1]);
    assert_eq!(by(&|f| f.project = Some("p1".into())), [3, 2, 1]);
    assert_eq!(by(&|f| f.project = Some("other".into())), [0u64; 0]);
    let middle = run_date("20261208T101502Z-12-0000");
    assert_eq!(by(&|f| f.since_ms = middle), [3, 2]);
    assert_eq!(by(&|f| f.until_ms = middle), [2, 1]);
    let cut = list(
        &sources,
        &Filter {
            limit: 2,
            ..Filter::default()
        },
    );
    assert_eq!(
        (
            cut["reports"].as_array().unwrap().len(),
            &cut["truncated"],
            &cut["truncatedBy"]
        ),
        (2, &json!(true), &json!(["limit"]))
    );
    let cut = list_within(&sources, &Filter::default(), 1);
    assert_eq!(
        (
            cut["reports"].as_array().unwrap().len(),
            &cut["truncatedBy"]
        ),
        (1, &json!(["size"]))
    );
    assert_eq!(cut["sources"][1]["state"], "empty");
}

#[test]
fn n09_a_moved_or_broken_project_does_not_break_the_list() {
    let temp = Temp::new();
    // A profile with other mistakes still has its history: the feature is gone.
    let good = project(&temp);
    run_with(&temp, RUN, &summary(5, "passed", 0).to_string());
    assert_eq!(good.state(), "empty");
    let entry = |name: &str| projects::Entry {
        id: name.into(),
        profile: temp.0.join(name),
        name: name.into(),
        last_used_at: None,
    };
    temp.write("bad/p.json", "{");
    let sources = [
        Source::project(&entry("gone/p.json")),
        Source::project(&entry("bad/p.json")),
        project(&temp),
    ];
    let states: Vec<&str> = sources.iter().map(Source::state).collect();
    assert_eq!(states, ["projectMissing", "projectInvalid", "ok"]);
    assert_eq!(rows(&sources, &Filter::default()).len(), 1);
    // The same output folder registered twice is not listed twice.
    assert_eq!(
        rows(&[project(&temp), project(&temp)], &Filter::default()).len(),
        1
    );
}

#[cfg(unix)]
#[test]
fn n11_links_that_leave_the_folder_are_refused() {
    use std::os::unix::fs::symlink;
    let temp = Temp::new();
    let elsewhere = temp.0.join("elsewhere");
    temp.write(
        "elsewhere/summary.json",
        &summary(5, "passed", 0).to_string(),
    );
    temp.write("elsewhere/report.html", "<p>secret");
    let root = temp.0.join("shop/out/shop");
    std::fs::create_dir_all(&root).unwrap();
    let id = |sources: &[Source]| only(sources)["id"].as_str().unwrap().to_string();

    // The whole report is a link.
    symlink(&elsewhere, root.join(RUN)).unwrap();
    let sources = [project(&temp)];
    let row = only(&sources);
    assert_eq!(
        (&row["state"], &row["html"], &row["bytes"]),
        (&json!("refused"), &json!(false), &json!(0))
    );
    assert_eq!(
        page(&sources, &id(&sources)).unwrap_err().code,
        "REPORT_REFUSED"
    );
    std::fs::remove_file(root.join(RUN)).unwrap();

    // Its JSON is.
    std::fs::create_dir(root.join(RUN)).unwrap();
    symlink(
        elsewhere.join("summary.json"),
        root.join(RUN).join("summary.json"),
    )
    .unwrap();
    assert_eq!(only(&sources)["state"], "refused");
    std::fs::remove_file(root.join(RUN).join("summary.json")).unwrap();

    // Its page is.
    run_with(&temp, RUN, &summary(5, "passed", 0).to_string());
    symlink(
        elsewhere.join("report.html"),
        root.join(RUN).join("report.html"),
    )
    .unwrap();
    let row = only(&sources);
    assert_eq!((&row["state"], &row["html"]), (&json!("ok"), &json!(false)));
    assert_eq!(
        page(&sources, &id(&sources)).unwrap_err().code,
        "REPORT_REFUSED"
    );
    std::fs::remove_file(root.join(RUN).join("report.html")).unwrap();
    assert_eq!(
        page(&sources, &id(&sources)).unwrap_err().code,
        "REPORT_HTML_MISSING"
    );

    // A link that stays inside is fine.
    temp.write(&format!("shop/out/shop/{RUN}/real.html"), "<p>");
    symlink("real.html", root.join(RUN).join("report.html")).unwrap();
    assert_eq!(
        page(&sources, &id(&sources)).unwrap(),
        root.join(RUN).join("real.html")
    );

    // A project whose output folder is a link out of the project.
    std::fs::rename(temp.0.join("shop/out"), temp.0.join("moved")).unwrap();
    symlink(temp.0.join("moved"), temp.0.join("shop/out")).unwrap();
    assert_eq!(project(&temp).state(), "outside");
    assert!(rows(&[project(&temp)], &Filter::default()).is_empty());
}

#[cfg(unix)]
#[test]
fn n11_a_pipe_is_not_waited_for() {
    let temp = Temp::new();
    let sources_dir = temp.0.join("shop/out/shop").join(RUN);
    std::fs::create_dir_all(&sources_dir).unwrap();
    let pipe = std::ffi::CString::new(sources_dir.join("summary.json").to_str().unwrap()).unwrap();
    // SAFETY: a valid path of this test.
    assert_eq!(unsafe { libc::mkfifo(pipe.as_ptr(), 0o600) }, 0);
    assert_eq!(only(&[project(&temp)])["state"], "unreadable");
}

#[test]
fn n11_ids_are_opaque_and_looked_up_again() {
    let temp = Temp::new();
    run_with(&temp, RUN, &summary(5, "passed", 0).to_string());
    let sources = [project(&temp)];
    let id = only(&sources)["id"].as_str().unwrap().to_string();
    assert_eq!(id.len(), 16);
    assert!(show(&sources, &id).is_ok());
    for bad in ["", "..", "../../etc/passwd", "/etc/passwd", RUN] {
        assert_eq!(
            show(&sources, bad).unwrap_err().code,
            "REPORT_NOT_FOUND",
            "{bad}"
        );
        assert_eq!(
            page(&sources, bad).unwrap_err().code,
            "REPORT_NOT_FOUND",
            "{bad}"
        );
    }
    std::fs::rename(
        temp.0.join("shop/out/shop").join(RUN),
        temp.0.join("pruned"),
    )
    .unwrap();
    assert_eq!(show(&sources, &id).unwrap_err().code, "REPORT_NOT_FOUND");
    assert_eq!(show(&[], &id).unwrap_err().code, "REPORT_NOT_FOUND");
}

#[test]
fn n10_hostile_text_comes_out_inert_and_bounded() {
    assert_eq!(
        inert("  a\u{202e}b\n\tc\u{0}\u{9b}31m d\u{2066}  "),
        "ab c 31m d"
    );
    assert_eq!(inert(&"x".repeat(5000)).chars().count(), MAX_TEXT + 1);
    let temp = Temp::new();
    let mut run = summary(5, "failed", 1);
    run["project"] = json!("a\u{202e}b");
    run["cells"][0]["features"] = json!([{"feature": "<b>x</b>\u{1b}[31m\n[link](file:///etc)", "status": "failed", "error": {"message": "m\u{2067}\r\nn"}}]);
    run_with(&temp, RUN, &run.to_string());
    let tests: Vec<Value> = (0..60).map(|i| json!({"name": format!("t{i}\u{202e}"), "status": "failed", "message": "bad\nline"})).collect();
    temp.write(
        &format!("shop/out/shop/{RUN}/ctrf-report.json"),
        &json!({"results": {"tests": tests}}).to_string(),
    );
    let sources = [project(&temp)];
    let detail = show(&sources, only(&sources)["id"].as_str().unwrap()).unwrap();
    let feature = &detail["cells"][0]["features"][0];
    // Markup stays as the text it is.
    assert_eq!(feature["name"], "<b>x</b> [31m [link](file:///etc)");
    assert_eq!(feature["error"], "m n");
    assert_eq!(detail["failures"].as_array().unwrap().len(), MAX_FAILURES);
    assert_eq!(detail["failuresTruncated"], true);
    let all = detail.to_string();
    assert!(!all.contains('\u{202e}') && !all.contains('\u{2067}'));
    // The path a summary claims is never used.
    assert!(!all.contains("\"/etc\""));
}

#[test]
fn n12_the_command_line() {
    let parse = |args: &[&str]| parse_list(&args.iter().map(|a| a.to_string()).collect::<Vec<_>>());
    assert_eq!(parse(&[]).unwrap(), Filter::default());
    let filter = parse(&[
        "--project=Shop",
        "--result",
        "failed",
        "--since",
        "2026-12-01",
        "--until=2026-12-01",
        "--limit",
        "5",
    ])
    .unwrap();
    assert_eq!(
        (
            filter.project.as_deref(),
            filter.result.as_deref(),
            filter.limit
        ),
        (Some("Shop"), Some("failed"), 5)
    );
    assert_eq!(
        filter.until_ms.unwrap() - filter.since_ms.unwrap(),
        86_399_999
    );
    for bad in [
        &["--result", "green"][..],
        &["--limit", "0"],
        &["--limit", "1001"],
        &["--limit"],
        &["--what", "x"],
        &["--since", "soon"],
    ] {
        assert_eq!(parse(bad).unwrap_err().code, "INVALID_ARGUMENT", "{bad:?}");
    }
}
