use super::super::fixture::*;
use super::*;
use serde_json::json;

fn selected() -> Value {
    let mut report = build_report(&inputs());
    apply_report_profile(&mut report, ReportProfile::Share);
    let request: ReportExportRequest = serde_json::from_value(json!({})).unwrap();
    let options = parse_report_export_options("export", &request).unwrap();
    select_report(&report, &options).unwrap().0
}

fn brand() -> ResolvedBrand {
    ResolvedBrand::nautaz(super::super::brand_fixture(), None)
}

#[test]
fn e01_ctrf_document_meets_the_required_fields_and_namespaces() {
    let doc = ctrf_report(&selected(), &brand(), CtrfAssets::Zip, 3);
    validate_ctrf(&doc).unwrap();
    assert_eq!(doc["reportFormat"], "CTRF");
    assert_eq!(doc["specVersion"], "0.3.0");
    assert_eq!(doc["generatedBy"], "Nautaz Browser 0.7.0");
    assert_eq!(doc["timestamp"], "2026-12-08T10:15:12Z");
    assert_eq!(
        doc["results"]["tool"],
        json!({"name": "nautaz", "version": "0.7.0"})
    );
    let summary = &doc["results"]["summary"];
    assert_eq!(summary["tests"], 4);
    assert_eq!(summary["failed"], 3);
    assert_eq!(summary["other"], 1);
    assert_eq!(summary["start"], START_MS);
    assert_eq!(summary["stop"], START_MS + 9_000);
    let tests = doc["results"]["tests"].as_array().unwrap();
    let review = tests.iter().find(|t| t["rawStatus"] == "review").unwrap();
    assert_eq!(review["status"], "other");
    assert_eq!(review["browser"], "chromium 154.0.8037.98");
    assert!(review["extra"]["nautaz.finding"]["tags"].is_array());
    let assertion = tests
        .iter()
        .find(|t| t["extra"]["nautaz.kind"] == "assertion")
        .unwrap();
    assert_eq!(
        assertion["attachments"][0],
        json!({"name": "baseline-000006", "contentType": "image/png", "path": "data/baseline-000006.png"})
    );
    assert_eq!(doc["results"]["environment"]["osPlatform"], "linux");
    assert_eq!(doc["extra"]["nautaz.redaction"]["count"], 3);
    // Deterministic id from the run.
    assert_eq!(
        doc["reportId"],
        report_uuid("11111111-2222-3333-4444-555555555555")
    );
    assert_eq!(doc, ctrf_report(&selected(), &brand(), CtrfAssets::Zip, 3));
    let html = ctrf_report(&selected(), &brand(), CtrfAssets::SingleFile, 3);
    assert_eq!(
        html["results"]["tests"][0]["attachments"][0]["path"],
        "index.html#att-frame-000001"
    );
}

#[test]
fn e01_ctrf_checker_rejects_unknown_and_reserved_keys() {
    let good = ctrf_report(&selected(), &brand(), CtrfAssets::Zip, 0);
    let broken = |mutate: &dyn Fn(&mut Value)| {
        let mut doc = good.clone();
        mutate(&mut doc);
        validate_ctrf(&doc).is_err()
    };
    assert!(broken(&|d| d["viewport"] = json!(1)));
    assert!(broken(
        &|d| d["results"]["tests"][0]["navigationId"] = json!(1)
    ));
    assert!(broken(&|d| d["extra"]["ctrf.x"] = json!(1)));
    assert!(broken(&|d| d["extra"]["viewport"] = json!(1)));
    assert!(broken(
        &|d| d["results"]["tests"][0]["status"] = json!("review")
    ));
    assert!(broken(&|d| {
        d["results"]["tests"][0]
            .as_object_mut()
            .unwrap()
            .remove("duration");
    }));
    assert!(broken(&|d| {
        d["results"]["summary"]
            .as_object_mut()
            .unwrap()
            .remove("pending");
    }));
    assert!(broken(&|d| d["specVersion"] = json!("1.0.0")));
}

#[test]
fn e01_report_uuid_is_a_v5_uuid() {
    let id = report_uuid("run");
    assert_eq!(id.len(), 36);
    assert_eq!(&id[14..15], "5");
    assert_eq!(id, report_uuid("run"));
    assert_ne!(id, report_uuid("other"));
}
