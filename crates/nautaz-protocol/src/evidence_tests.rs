//! Spec 050 (V01): page snapshots kept per step in the evidence timeline.

use super::*;
use serde_json::json;

fn request(params: Value) -> Result<(), CommandError> {
    let mut params = params;
    params["space"] = json!("s");
    let request: Request =
        serde_json::from_value(json!({"id": "1", "method": "evidence", "params": params}))
            .map_err(|e| CommandError::invalid_argument(e.to_string()))?;
    request.command.validate()
}

fn recorder(max_snapshots: Option<u32>, max_bytes: Option<u64>, on: bool) -> EvidenceRecorder {
    EvidenceRecorder::new(
        "e1".into(),
        "s".into(),
        EvidenceConfig::new(false, None, None, None).with_snapshots(on, max_snapshots, max_bytes),
        1_000,
        10,
    )
}

fn click(recorder: &mut EvidenceRecorder) -> u64 {
    recorder
        .record_command(
            "click",
            &json!({"x": 1, "y": 2}),
            Ok(()),
            1,
            Some(1),
            20,
            2_000,
        )
        .unwrap()
}

#[test]
fn v01_capture_snapshots_options_validate() {
    for ok in [
        json!({"action": "start", "captureSnapshots": true}),
        json!({"action": "start", "captureSnapshots": true, "maxSnapshots": 0, "maxSnapshotBytes": 1}),
        json!({"action": "start", "maxSnapshots": MAX_EVIDENCE_SNAPSHOTS,
               "maxSnapshotBytes": MAX_EVIDENCE_SNAPSHOT_BYTES}),
    ] {
        request(ok.clone()).unwrap_or_else(|e| panic!("{ok}: {e:?}"));
    }
    for bad in [
        json!({"action": "stop", "captureSnapshots": true}),
        json!({"action": "status", "maxSnapshots": 3}),
        json!({"action": "export", "maxSnapshotBytes": 10}),
        json!({"action": "start", "maxSnapshots": MAX_EVIDENCE_SNAPSHOTS + 1}),
        json!({"action": "start", "maxSnapshotBytes": 0}),
        json!({"action": "start", "maxSnapshotBytes": MAX_EVIDENCE_SNAPSHOT_BYTES + 1}),
    ] {
        assert_eq!(
            request(bad.clone()).unwrap_err().code,
            "INVALID_ARGUMENT",
            "{bad}"
        );
    }
    let config = EvidenceConfig::new(true, None, None, None).with_snapshots(true, None, None);
    assert_eq!(config.max_snapshots, DEFAULT_EVIDENCE_MAX_SNAPSHOTS);
    assert_eq!(
        config.max_snapshot_bytes,
        DEFAULT_EVIDENCE_MAX_SNAPSHOT_BYTES
    );
    let off = EvidenceConfig::new(true, None, None, None);
    assert!(!off.capture_snapshots, "off unless asked");
    let summary = serde_json::to_value(config).unwrap();
    assert_eq!(summary["captureSnapshots"], true);
}

#[test]
fn v01_snapshots_are_bounded_by_count_and_bytes_and_drops_are_counted() {
    assert_eq!(recorder(None, None, false).snapshot_slot(), Err("disabled"));
    let mut recorder = recorder(Some(2), Some(300), true);
    let snapshot = |text: &str| json!({"text": text, "ax": []});
    let one = click(&mut recorder);
    assert!(recorder.snapshot_slot().is_ok());
    assert!(recorder.attach_snapshot(one, snapshot(&"a".repeat(100))));
    let two = click(&mut recorder);
    // Over the byte quota: refused, counted, and the step says why.
    assert!(!recorder.attach_snapshot(two, snapshot(&"b".repeat(400))));
    assert_eq!(
        recorder.entries()[1].snapshot,
        Some(json!({"dropped": "maxSnapshotBytes"}))
    );
    assert!(recorder.attach_snapshot(two, snapshot("small")));
    let three = click(&mut recorder);
    assert_eq!(recorder.snapshot_slot(), Err("maxSnapshots"));
    recorder.drop_snapshot(three, "maxSnapshots");
    assert_eq!(
        recorder.entries()[2].snapshot,
        Some(json!({"dropped": "maxSnapshots"}))
    );
    // A capture failure is a drop with its code.
    let four = click(&mut recorder);
    recorder.drop_snapshot(four, "PROBE_FAILED");
    let counts = recorder.counts();
    assert_eq!(counts["snapshots"], 2);
    assert!(counts["snapshotBytes"].as_u64().unwrap() <= 300);
    assert_eq!(counts["droppedSnapshots"], 3);
    assert_eq!(counts["snapshotDropReasons"]["maxSnapshotBytes"], 1);
    assert_eq!(counts["snapshotDropReasons"]["maxSnapshots"], 1);
    assert_eq!(counts["snapshotDropReasons"]["PROBE_FAILED"], 1);
    assert!(recorder.truncated());
    let doc = recorder.timeline_document();
    assert_eq!(doc["limits"]["maxSnapshots"], 2);
    assert_eq!(doc["limits"]["maxSnapshotBytes"], 300);
    assert_eq!(doc["config"]["captureSnapshots"], true);
    assert_eq!(doc["entries"][0]["snapshot"]["text"], "a".repeat(100));
    // An unknown or dropped entry never takes a snapshot.
    assert!(!recorder.attach_snapshot(99, snapshot("x")));
}

#[test]
fn v01_page_snapshot_keeps_text_and_action_rows_without_values() {
    let text = json!({"text": "Checkout\nTotal 12 €", "truncated": false, "url": "http://h/c?token=[redacted]",
                      "title": "Shop"});
    let ax = json!({"nodes": [
        {"ref": "r1", "role": "textbox", "name": "Email", "value": "ana@example.com",
         "rect": {"x": 0, "y": 0, "width": 9, "height": 9}, "editable": true, "visible": true, "depth": 3},
        {"ref": "r2", "role": "textbox", "name": "Password", "value": "[redacted]", "editable": true},
        {"ref": "f1:r3", "role": "button", "name": "Pay", "states": {"disabled": true},
         "frameId": "f1", "visible": true}
    ], "total": 3, "truncated": false});
    let snapshot = evidence_page_snapshot(Ok(&text), Ok(&ax));
    assert_eq!(snapshot["text"], "Checkout\nTotal 12 €");
    assert_eq!(snapshot["url"], "http://h/c?token=[redacted]");
    assert_eq!(snapshot["title"], "Shop");
    let rows = snapshot["ax"].as_array().unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(
        rows[0],
        json!({"ref": "r1", "role": "textbox", "name": "Email"})
    );
    assert_eq!(
        rows[2],
        json!({"ref": "f1:r3", "role": "button", "name": "Pay", "states": {"disabled": true}})
    );
    let dump = snapshot.to_string();
    assert!(
        !dump.contains("ana@example.com"),
        "form values are never kept: {dump}"
    );
    assert!(!dump.contains("rect"));
    // Bounded: long text and many rows are cut and marked.
    let long = json!({"text": "x".repeat(MAX_EVIDENCE_SNAPSHOT_TEXT_CHARS + 50)});
    let many: Vec<Value> = (0..MAX_EVIDENCE_SNAPSHOT_AX_ROWS + 5)
        .map(|i| json!({"ref": format!("r{i}"), "role": "link", "name": "n".repeat(400)}))
        .collect();
    let big = evidence_page_snapshot(Ok(&long), Ok(&json!({"nodes": many, "truncated": true})));
    assert_eq!(big["textTruncated"], true);
    assert_eq!(
        big["text"].as_str().unwrap().chars().count(),
        MAX_EVIDENCE_SNAPSHOT_TEXT_CHARS + 1
    );
    assert_eq!(
        big["ax"].as_array().unwrap().len(),
        MAX_EVIDENCE_SNAPSHOT_AX_ROWS
    );
    assert_eq!(big["axTruncated"], true);
    assert!(
        big["ax"][0]["name"].as_str().unwrap().chars().count()
            <= MAX_EVIDENCE_SNAPSHOT_NAME_CHARS + 1
    );
    // One half failing keeps the other and says why.
    let half = evidence_page_snapshot(Err("PROBE_FAILED"), Ok(&ax));
    assert_eq!(half["textError"], "PROBE_FAILED");
    assert!(half.get("text").is_none());
    assert_eq!(half["ax"].as_array().unwrap().len(), 3);
}

#[test]
fn v01_known_secrets_never_reach_the_snapshot() {
    let mut secrets = SecretValues::default();
    secrets.remember("Hunter2-Pass!");
    let text = json!({"text": "Your password is Hunter2-Pass! (Hunter2-Pass%21)"});
    let ax = json!({"nodes": [{"ref": "r1", "role": "link", "name": "go?pw=Hunter2-Pass%21"}]});
    let mut snapshot = evidence_page_snapshot(Ok(&text), Ok(&ax));
    secrets.scrub_value(&mut snapshot);
    let dump = snapshot.to_string();
    assert!(!dump.contains("Hunter2"), "{dump}");
    assert!(dump.contains(REDACTED));
}
