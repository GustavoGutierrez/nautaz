use super::*;

fn fixture() -> (tempfile_dir::Dir, PathBuf) {
    let dir = tempfile_dir::Dir::new();
    std::fs::create_dir_all(dir.path().join("features")).unwrap();
    std::fs::write(dir.path().join("features/smoke.feature"), "Feature: S\n").unwrap();
    std::fs::write(dir.path().join("features/cart.feature"), "Feature: C\n").unwrap();
    let base = dir.path().to_path_buf();
    (dir, base)
}

/// A unique folder under the system temp dir, removed on drop (no extra crate).
mod tempfile_dir {
    pub struct Dir(std::path::PathBuf);
    impl Dir {
        pub fn new() -> Self {
            use std::sync::atomic::{AtomicU32, Ordering};
            static N: AtomicU32 = AtomicU32::new(0);
            let path = std::env::temp_dir().join(format!(
                "nautaz-project-test-{}-{}",
                std::process::id(),
                N.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
        pub fn path(&self) -> &std::path::Path {
            &self.0
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

const PROFILE: &str = r#"{
  "schema": "nautaz.project/v1",
  "name": "shop",
  "baseUrl": "http://127.0.0.1:8080",
  "suites": [
    {"id": "smoke", "features": ["features/smoke.feature"], "tags": ["@smoke"]},
    {"id": "cart", "features": ["features/cart.feature"]}
  ],
  "viewports": ["mobile", {"id": "wide", "width": 1600, "height": 900}],
  "tags": ["not @wip"],
  "artifactsDir": "qa-out",
  "stepTimeoutMs": 8000,
  "concurrency": 2,
  "retries": 1,
  "evidence": "always",
  "reportLocale": "es"
}"#;

#[test]
fn e04_profile_parses_with_paths_relative_to_its_folder() {
    let (_dir, base) = fixture();
    let project = parse_project(PROFILE, &base).unwrap();
    assert_eq!(project.name, "shop");
    assert_eq!(
        project.suites[0].features[0],
        base.join("features/smoke.feature")
    );
    assert_eq!(project.artifacts_dir, base.join("qa-out"));
    assert_eq!(
        project.viewports[0],
        ProjectViewport {
            id: "mobile".into(),
            width: 390,
            height: 844
        }
    );
    assert_eq!(project.viewports[1].width, 1600);
    assert_eq!(
        (
            project.concurrency,
            project.retries,
            project.step_timeout_ms
        ),
        (2, 1, 8000)
    );
    assert_eq!(project.evidence, EvidencePolicy::Always);
    // Defaults: one cell at a time, no retries, evidence only on failure.
    let minimal = r#"{"schema":"nautaz.project/v1","name":"m","suites":[{"id":"s","features":["features/smoke.feature"]}]}"#;
    let project = parse_project(minimal, &base).unwrap();
    assert_eq!((project.concurrency, project.retries), (1, 0));
    assert_eq!(project.evidence, EvidencePolicy::OnFailure);
    assert_eq!(project.artifacts_dir, base.join(DEFAULT_ARTIFACTS_DIR));
    assert!(project.viewports.is_empty());
}

#[test]
fn e04_invalid_profiles_name_the_field_before_any_browser() {
    let (_dir, base) = fixture();
    let with = |patch: &str| {
        let mut value: Value = serde_json::from_str(PROFILE).unwrap();
        let patch: Value = serde_json::from_str(patch).unwrap();
        for (k, v) in patch.as_object().unwrap() {
            value[k] = v.clone();
        }
        parse_project(&value.to_string(), &base)
            .unwrap_err()
            .message
    };
    assert!(with(r#"{"schema": "nautaz.project/v2"}"#).starts_with("schema"));
    assert!(with(r#"{"name": "Shop QA"}"#).starts_with("name"));
    assert!(with(r#"{"baseUrl": "file:///etc"}"#).starts_with("baseUrl"));
    assert!(with(r#"{"concurrency": 9}"#).starts_with("concurrency"));
    assert!(with(r#"{"retries": 4}"#).starts_with("retries"));
    assert!(with(r#"{"stepTimeoutMs": 10}"#).starts_with("stepTimeoutMs"));
    assert!(with(r#"{"evidence": "sometimes"}"#).starts_with("evidence"));
    assert!(with(r#"{"reportLocale": "fr"}"#).starts_with("reportLocale"));
    assert!(with(r#"{"viewports": ["phablet"]}"#).starts_with("viewports[0]"));
    assert!(
        with(r#"{"viewports": [{"id": "x", "width": 10, "height": 10}]}"#)
            .starts_with("viewports[0]")
    );
    assert!(with(r#"{"viewports": ["mobile", "mobile"]}"#).contains("duplicate"));
    assert!(with(r#"{"artifactsDir": "../out"}"#).starts_with("artifactsDir"));
    assert!(with(r#"{"artifactsDir": "/tmp/out"}"#).starts_with("artifactsDir"));
    if cfg!(windows) {
        // Not absolute on Windows, yet outside the profile's folder.
        assert!(with(r#"{"artifactsDir": "\\tmp\\out"}"#).starts_with("artifactsDir"));
        assert!(with(r#"{"artifactsDir": "C:out"}"#).starts_with("artifactsDir"));
        assert!(
            with(r#"{"suites": [{"id": "a", "features": ["/features/smoke.feature"]}]}"#)
                .starts_with("suites[0].features[0]")
        );
    }
    assert!(with(r#"{"suites": []}"#).starts_with("suites"));
    assert!(
        with(r#"{"suites": [{"id": "a", "features": ["features/missing.feature"]}]}"#)
            .starts_with("suites[0].features[0]")
    );
    assert!(with(r#"{"suites": [{"id": "a", "features": ["features/smoke.feature"]}, {"id": "a", "features": ["features/cart.feature"]}]}"#)
        .contains("duplicate"));
    assert!(with(r#"{"suites": [{"id": "a", "feature": ["x"]}]}"#).contains("unknown key"));
    assert!(with(r#"{"timeout": 5}"#).starts_with("timeout: unknown key"));
    let error = parse_project("{", &base).unwrap_err();
    assert_eq!(error.code, "PROJECT_INVALID");
}

#[test]
fn e04_matrix_is_suites_by_viewports_with_unique_cell_ids() {
    let (_dir, base) = fixture();
    let project = parse_project(PROFILE, &base).unwrap();
    let ids: Vec<String> = matrix(&project).into_iter().map(|c| c.id).collect();
    assert_eq!(
        ids,
        ["smoke-mobile", "smoke-wide", "cart-mobile", "cart-wide"]
    );
    let mut project = project;
    project.viewports.clear();
    let ids: Vec<String> = matrix(&project).into_iter().map(|c| c.id).collect();
    assert_eq!(ids, ["smoke", "cart"]);
}

#[test]
fn m03_the_matrix_multiplies_by_the_engines_of_the_profile() {
    let (_dir, base) = fixture();
    let with = |engines: Value| {
        let mut profile: Value = serde_json::from_str(PROFILE).unwrap();
        profile["engines"] = engines;
        parse_project(&profile.to_string(), &base)
    };
    let project = with(json!(["chromium", "firefox"])).unwrap();
    let cells = matrix(&project);
    assert_eq!(cells.len(), 8);
    assert_eq!(
        (cells[1].id.as_str(), cells[1].engine),
        ("smoke-mobile-firefox", Some(EngineName::Firefox))
    );
    for (bad, at) in [
        (json!(["netscape"]), "engines[0]"),
        (json!(["chromium", "chromium"]), "engines[1]"),
        (json!("chromium"), "engines"),
    ] {
        let error = with(bad).unwrap_err();
        assert_eq!(error.code, "PROJECT_INVALID");
        assert!(error.message.starts_with(at), "{}", error.message);
    }
}

#[test]
fn m07_a_run_names_each_engine_it_used_once() {
    let on = |name: &str, source: &str| json!({"engine": {"name": name, "version": "1", "build": "b", "source": source}});
    let one = [on("chromium", "request"), on("chromium", "recommended")];
    let used = used_engines(one.iter());
    assert_eq!(
        run_engine(&used),
        json!({"name": "chromium", "version": "1", "build": "b"})
    );
    let two = [on("chromium", "request"), on("firefox", "request")];
    let used = used_engines(two.iter());
    assert_eq!((used.len(), run_engine(&used)), (2, Value::Null));
    // A cell that never opened a page only says what it asked for.
    assert!(used_engines([json!({"engine": {"name": "firefox"}})].iter()).is_empty());
}

#[test]
fn e04_run_ids_are_unique_between_processes_runs_and_parallel_creators() {
    let ms = 1_796_724_903_123;
    assert_eq!(run_id(ms, 4242, 0), "20261208T101503Z-4242-0000");
    assert_ne!(run_id(ms, 4242, 0), run_id(ms, 4243, 0));
    let dir = tempfile_dir::Dir::new();
    // Many creators in the same millisecond and process: every one gets its own folder.
    let made: Vec<(String, PathBuf)> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..8)
            .map(|_| scope.spawn(|| create_run_dir(dir.path(), ms, 7).unwrap()))
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let mut ids: Vec<&String> = made.iter().map(|(id, _)| id).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 8);
    assert!(made.iter().all(|(_, path)| path.is_dir()));
}

#[test]
fn e04_cancelled_queue_hands_out_nothing_and_reports_the_rest() {
    let (_dir, base) = fixture();
    let project = parse_project(PROFILE, &base).unwrap();
    let queue = CellQueue::new(matrix(&project));
    assert_eq!(queue.next(|| false).unwrap().id, "smoke-mobile");
    assert!(queue.next(|| true).is_none());
    let rest: Vec<String> = queue.remaining().into_iter().map(|c| c.id).collect();
    assert_eq!(rest, ["smoke-wide", "cart-mobile", "cart-wide"]);
    assert!(queue.next(|| false).is_none());
}

#[test]
fn e04_exit_precedence_and_evidence_policy() {
    assert_eq!(worst_exit([0, 1, 4]), 4);
    assert_eq!(worst_exit([1, 3, 4]), 3);
    assert_eq!(worst_exit([3, 2]), 2);
    assert_eq!(worst_exit([2, 5]), 5);
    assert_eq!(worst_exit([]), 0);
    let passed = json!({"status": "passed"});
    let flaky = json!({"status": "passed", "flaky": true});
    let failed = json!({"status": "failed"});
    assert!(!keep_evidence(EvidencePolicy::OnFailure, &passed));
    assert!(keep_evidence(EvidencePolicy::OnFailure, &flaky));
    assert!(keep_evidence(EvidencePolicy::OnFailure, &failed));
    assert!(keep_evidence(EvidencePolicy::Always, &passed));
    assert!(!keep_evidence(EvidencePolicy::Never, &failed));
    assert_eq!(slug("Sign in — «café» / 2"), "sign-in-caf-2");
    assert_eq!(slug("???"), "scenario");
}

#[test]
fn e04_relocated_evidence_is_relative_to_the_run_and_failed_attempts_are_kept() {
    let run = tempfile_dir::Dir::new();
    let daemon = tempfile_dir::Dir::new();
    let session = |name: &str| {
        let dir = daemon.path().join(name);
        std::fs::create_dir_all(dir.join("frames")).unwrap();
        std::fs::write(dir.join("report.html"), "<!doctype html>").unwrap();
        std::fs::write(dir.join("timeline.json"), "{}").unwrap();
        json!({"dir": dir, "report": dir.join("report.html"), "timeline": dir.join("timeline.json")})
    };
    let mut results = json!({"scenarios": [
        {"name": "Sign in", "status": "passed", "flaky": true, "evidence": session("pass"),
         "attempts": [{"failure": "assertion", "evidence": session("fail")}]},
        {"name": "Browse", "status": "passed", "evidence": session("plain")},
    ]});
    let mut counter = 0;
    place_evidence(
        &mut results,
        EvidencePolicy::OnFailure,
        run.path(),
        "smoke-mobile",
        &mut counter,
    );
    let first = &results["scenarios"][0];
    assert_eq!(
        first["evidence"]["report"],
        "smoke-mobile/evidence/01-sign-in/report.html"
    );
    assert_eq!(
        first["attempts"][0]["evidence"]["report"],
        "smoke-mobile/evidence/01-sign-in-attempt1/report.html"
    );
    assert!(
        run.path()
            .join("smoke-mobile/evidence/01-sign-in-attempt1/report.html")
            .is_file()
    );
    // onFailure: a plain pass keeps no evidence, and the daemon's copy is gone too.
    assert!(results["scenarios"][1].get("evidence").is_none());
    assert!(!daemon.path().join("plain").exists());
    assert!(!daemon.path().join("pass").exists());
}

#[test]
fn e04_suite_report_links_every_cell_scenario_and_its_failed_attempts() {
    let runs = vec![json!({
        "feature": "Shop smoke", "cell": "smoke-mobile",
        "scenarios": [{"name": "Sign in", "status": "passed", "flaky": true, "durationMs": 900,
            "evidence": {"report": "smoke-mobile/evidence/01-sign-in/report.html"},
            "attempts": [{"failure": "assertion", "error": "expected Welcome", "durationMs": 400,
                          "evidence": {"report": "smoke-mobile/evidence/01-sign-in-attempt1/report.html"}}],
            "steps": [{"keyword": "Given ", "text": "a clean space", "status": "passed"}]}]
    })];
    use nautaz_protocol::{ReportLocale, ReportPalette, ResolvedBrand, Rgb};
    let c = |hex: u32| Rgb::new((hex >> 16) as u8, (hex >> 8) as u8, hex as u8);
    let palette = ReportPalette {
        primary: c(0x236F7A),
        on_primary: c(0xF6F8F7),
        accent: c(0xD6AE60),
        text: c(0x172A30),
        text_muted: c(0x49636C),
        background: c(0xF6F8F7),
        surface: c(0xFFFFFF),
        surface_muted: c(0xE7EEF0),
        border: c(0xCBD7DB),
        danger: c(0xB23C35),
        warning: c(0x855A16),
        info: c(0x285F99),
        series: c(0x103E48),
        pass: c(0x236F7A),
    };
    let brand = ResolvedBrand::nautaz(palette, None);
    let html = suite_report_html("run-1", &runs, 1_000, 2_000, &brand, ReportLocale::En).unwrap();
    assert!(html.contains("smoke-mobile/evidence/01-sign-in/report.html"));
    assert!(html.contains("smoke-mobile/evidence/01-sign-in-attempt1/report.html"));
    assert!(html.contains("Attempt 1 · assertion · expected Welcome"));
}

#[test]
fn e04_merged_ctrf_counts_every_cell() {
    let doc = |status: &str| json!({"results": {"tests": [{"name": "x", "status": status, "flaky": status == "passed"}]}});
    let merged = merge_ctrf(&[doc("passed"), doc("failed")], 1, 2, "nautaz-gherkin");
    assert_eq!(merged["results"]["summary"]["tests"], 2);
    assert_eq!(merged["results"]["summary"]["failed"], 1);
    assert_eq!(merged["results"]["summary"]["flaky"], 1);
    assert_eq!(merged["reportFormat"], "CTRF");
}
