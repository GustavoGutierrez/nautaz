//! Spec 051 (H01, H02, H04): tests of the heap snapshot summary, the comparison and the
//! `heap` policy.

use super::*;
use serde_json::json;

const BEFORE: &str = include_str!("../tests/fixtures/spec051/before.heapsnapshot");
const AFTER: &str = include_str!("../tests/fixtures/spec051/after.heapsnapshot");

fn summary(text: &str) -> HeapSummary {
    summarize_heap_snapshot(text.as_bytes(), text.len() as u64, &SecretValues::default()).unwrap()
}

fn constructor<'a>(summary: &'a HeapSummary, name: &str) -> Option<&'a HeapConstructor> {
    summary.constructors.iter().find(|c| c.name == name)
}

#[test]
fn h01_summary_counts_reachable_nodes_and_sizes() {
    let s = summary(BEFORE);
    assert_eq!(s.node_count, 9);
    // Every node's self size, and only what is reachable from the root without weak
    // edges (`Orphan` is held by a weak edge only).
    assert_eq!(s.total_size, 1441);
    assert_eq!(s.reachable_size, 442);
    assert_eq!(s.reachable_count, 8);
    assert!(constructor(&s, "Orphan").is_none());
}

#[test]
fn h01_constructors_sorted_by_self_size_with_devtools_names() {
    let s = summary(BEFORE);
    let listener = constructor(&s, "Listener").unwrap();
    assert_eq!((listener.count, listener.self_size), (2, 80));
    assert_eq!(constructor(&s, "Window").unwrap().self_size, 100);
    assert_eq!(constructor(&s, "Function").unwrap().count, 1);
    // The root (synthetic) is not a constructor.
    assert!(constructor(&s, "").is_none());
    let sizes: Vec<u64> = s.constructors.iter().map(|c| c.self_size).collect();
    let mut sorted = sizes.clone();
    sorted.sort_by(|a, b| b.cmp(a));
    assert_eq!(sizes, sorted);
    assert_eq!(s.constructors[0].name, "Detached HTMLDivElement");
}

#[test]
fn h01_detached_dom_nodes_by_name_and_by_detachedness() {
    let s = summary(BEFORE);
    assert_eq!(s.detached.count, 2);
    let names: Vec<&str> = s.detached.groups.iter().map(|g| g.name.as_str()).collect();
    assert_eq!(
        names,
        ["Detached HTMLDivElement", "Detached HTMLSpanElement"]
    );
    // The detachedness field renames the constructor the way DevTools does.
    assert!(constructor(&s, "Detached HTMLSpanElement").is_some());
    assert!(constructor(&s, "HTMLSpanElement").is_none());
}

#[test]
fn h04_summary_never_contains_string_values() {
    let s = summary(BEFORE);
    let text = serde_json::to_string(&s.to_json(20)).unwrap();
    assert!(!text.contains("hunter2"), "{text}");
    assert!(constructor(&s, "(string)").is_some());
    // Edge names (property names) never leave either.
    assert!(!text.contains("secret"), "{text}");
}

#[test]
fn h04_known_secrets_and_urls_in_names_are_scrubbed() {
    let doc = BEFORE.replace(
        "\"Window\"",
        "\"Window / https://shop.test/?token=abcd1234 hunter3-xyz\"",
    );
    let mut secrets = SecretValues::default();
    secrets.remember("hunter3-xyz");
    let s = summarize_heap_snapshot(doc.as_bytes(), doc.len() as u64, &secrets).unwrap();
    let text = serde_json::to_string(&s.to_json(20)).unwrap();
    assert!(!text.contains("hunter3-xyz"), "{text}");
    assert!(!text.contains("abcd1234"), "{text}");
    assert!(text.contains("Window / https://shop.test/"), "{text}");
}

#[test]
fn h01_size_cap_and_invalid_documents() {
    let err = summarize_heap_snapshot(
        BEFORE.as_bytes(),
        MAX_HEAP_SNAPSHOT_BYTES + 1,
        &SecretValues::default(),
    )
    .unwrap_err();
    assert_eq!(err.code, "HEAP_TOO_LARGE");
    for bad in [
        "{}",
        "not json",
        r#"{"snapshot":{"meta":{"node_fields":["type"],"node_types":[[]],"edge_fields":[],"edge_types":[[]]}},"nodes":[0],"edges":[],"strings":[]}"#,
    ] {
        let err =
            summarize_heap_snapshot(bad.as_bytes(), bad.len() as u64, &SecretValues::default())
                .unwrap_err();
        assert_eq!(err.code, "HEAP_SNAPSHOT_INVALID", "{bad}");
    }
    // An edge pointing outside the node array is invalid, not a panic.
    let broken = BEFORE.replace("\"edges\": [2, 1, 7,", "\"edges\": [2, 1, 7007,");
    assert_ne!(broken, BEFORE);
    let err = summarize_heap_snapshot(
        broken.as_bytes(),
        broken.len() as u64,
        &SecretValues::default(),
    )
    .unwrap_err();
    assert_eq!(err.code, "HEAP_SNAPSHOT_INVALID");
}

#[test]
fn h01_json_view_is_bounded() {
    let s = summary(BEFORE);
    let view = s.to_json(2);
    assert_eq!(view["constructors"].as_array().unwrap().len(), 2);
    assert_eq!(view["constructorsTotal"], json!(6));
    assert_eq!(view["nodeCount"], json!(9));
    assert_eq!(view["detached"]["count"], json!(2));
}

#[test]
fn h02_compare_names_the_leaking_constructor_first() {
    let before = summary(BEFORE);
    let after = summary(AFTER);
    let diff = compare_heap_summaries(&before, &after);
    assert_eq!(diff.growth[0].name, "Listener");
    assert_eq!((diff.growth[0].objects, diff.growth[0].bytes), (3, 120));
    assert_eq!(diff.growth[1].name, "Detached HTMLDivElement");
    assert_eq!(diff.new_detached.count, 1);
    assert_eq!(diff.new_detached.groups[0].name, "Detached HTMLDivElement");
    // Unchanged constructors are not listed.
    assert!(diff.growth.iter().all(|g| g.name != "Window"));
    let view = diff.to_json(10);
    assert_eq!(view["growth"][0]["name"], "Listener");
    assert_eq!(view["sizeDelta"], json!(240));
}

#[test]
fn h02_compare_reports_shrinking_constructors_separately() {
    let before = summary(AFTER);
    let after = summary(BEFORE);
    let diff = compare_heap_summaries(&before, &after);
    assert!(diff.growth.is_empty());
    assert_eq!(diff.shrink[0].name, "Listener");
    assert_eq!(diff.shrink[0].objects, -3);
    assert_eq!(diff.new_detached.count, 0);
}

#[test]
fn h01_query_validation_and_lease() {
    let parse = |v: serde_json::Value| serde_json::from_value::<HeapQuery>(v).unwrap();
    let snap = parse(json!({"space":"s","action":"snapshot","name":"before-fix"}));
    snap.validate().unwrap();
    assert!(snap.requires_lease());
    let compare = parse(json!({"space":"s","action":"compare","before":"a","after":"b"}));
    compare.validate().unwrap();
    assert!(!compare.requires_lease());
    assert!(!parse(json!({"space":"s","action":"list"})).requires_lease());
    for bad in [
        json!({"space":"","action":"snapshot"}),
        json!({"space":"s","action":"dump"}),
        json!({"space":"s","action":"compare","before":"a"}),
        json!({"space":"s","action":"snapshot","name":"../x"}),
        json!({"space":"s","action":"snapshot","top":0}),
        json!({"space":"s","action":"snapshot","top":MAX_HEAP_TOP + 1}),
        json!({"space":"s","action":"list","before":"a"}),
    ] {
        let checked = serde_json::from_value::<HeapQuery>(bad.clone())
            .map_err(|e| CommandError::invalid_argument(e.to_string()))
            .and_then(|q| q.validate());
        assert!(checked.is_err(), "{bad}");
    }
    assert!(
        serde_json::from_value::<HeapQuery>(json!({"space":"s","action":"list","x":1})).is_err()
    );
}

#[test]
fn h04_policy_defaults_to_deny_and_parses() {
    assert_eq!(HeapPolicy::default(), HeapPolicy::Deny);
    assert_eq!(HeapPolicy::parse("allow").unwrap(), HeapPolicy::Allow);
    assert!(HeapPolicy::parse("maybe").is_err());
    let err = heap_allowed(HeapPolicy::Deny).unwrap_err();
    assert_eq!(err.code, "POLICY_DENY");
    heap_allowed(HeapPolicy::Allow).unwrap();
    assert_eq!(PagePolicies::default().heap, HeapPolicy::Deny);
    assert_eq!(
        serde_json::to_value(PagePolicies::default()).unwrap()["heap"],
        "deny"
    );
}

#[test]
fn h04_policy_command_accepts_heap_alone_and_needs_a_lease() {
    let command = |v: serde_json::Value| serde_json::from_value::<Command>(v).unwrap();
    let policy = command(json!({"method":"policy","params":{"space":"s","heap":"allow"}}));
    policy.validate().unwrap();
    assert!(policy.requires_lease());
    assert!(
        command(json!({"method":"policy","params":{"space":"s","heap":"on"}}))
            .validate()
            .is_err()
    );
    let snap =
        command(json!({"method":"heap","params":{"space":"s","action":"snapshot","lease":"t"}}));
    snap.validate().unwrap();
    assert!(snap.requires_lease());
    assert_eq!(snap.lease_token(), Some("t"));
    assert_eq!(content_command_space(&snap), Some("s"));
    let list = command(json!({"method":"heap","params":{"space":"s","action":"list"}}));
    assert!(!list.requires_lease());
}

#[test]
fn h04_never_over_mcp_and_mcp_view_has_only_summary_and_path() {
    assert!(!policy_key_allowed_over_mcp("heap"));
    assert!(!policy_key_allowed_over_mcp("evaluate"));
    assert!(!policy_key_allowed_over_mcp("state"));
    assert!(policy_key_allowed_over_mcp("dialogs"));
    let result = json!({
        "path": "/a/heap/x.heapsnapshot", "id": "x", "summary": {"nodeCount": 1},
        "raw": {"strings": ["secret"]}, "bytes": 10
    });
    let view = heap_mcp_view(&result);
    assert_eq!(
        view,
        json!({"path": "/a/heap/x.heapsnapshot", "id": "x", "summary": {"nodeCount": 1}, "bytes": 10})
    );
}

#[test]
fn h04_share_profile_never_carries_heap_snapshots() {
    assert!(share_profile_excludes_file("leak.heapsnapshot"));
    assert!(share_profile_excludes_file("/tmp/A.HEAPSNAPSHOT"));
    assert!(!share_profile_excludes_file("frame-1.png"));
}

#[test]
fn h01_snapshot_file_name_is_safe() {
    // A UUID stem: retention prunes only Nautaz names in a folder the user chose.
    let id = "0b5f5f8e-1c3a-4e8e-9a51-2d3c4b5a6f70";
    assert_eq!(heap_snapshot_file_name(id), format!("{id}.heapsnapshot"));
}

#[test]
fn h01_heap_artifact_kind_has_its_own_folder() {
    let kind = ArtifactKind::parse("heap").unwrap();
    assert_eq!(kind, ArtifactKind::Heap);
    assert!(ArtifactKind::ALL.contains(&ArtifactKind::Heap));
    assert_eq!(kind.flag(), "--heap-dir");
    assert_eq!(kind.env(), "NAUTAZ_HEAP_DIR");
    assert_eq!(kind.default_subdir(), "heap");
    assert_eq!(kind.default_parent(), None);
    let query: ArtifactsQuery =
        serde_json::from_value(json!({"action": "setDirs", "heap": "/home/me/heap"})).unwrap();
    assert_eq!(query.dirs(), vec![(ArtifactKind::Heap, "/home/me/heap")]);
}

#[test]
fn h01_devtools_summary_rules_skip_zero_size_and_trim_tag_names() {
    let mut doc: serde_json::Value = serde_json::from_str(BEFORE).unwrap();
    // Window (node 1, self_size at 7 + 3) without a self size is not listed by DevTools.
    doc["nodes"][10] = json!(0);
    // A detached DOM node named with its attributes shows as its tag only.
    doc["strings"][12] = json!("<span class=\"promo private-class\">");
    let s = summary(&doc.to_string());
    assert!(constructor(&s, "Window").is_none());
    let span = constructor(&s, "Detached <span>").unwrap();
    assert_eq!((span.count, span.self_size), (1, 80));
    assert_eq!(s.detached.groups[1].name, "Detached <span>");
    assert!(
        !serde_json::to_string(&s.to_json(20))
            .unwrap()
            .contains("private-class")
    );
    assert_eq!(devtools_class_name("<div>"), "<div>");
    assert_eq!(devtools_class_name("Listener"), "Listener");
}

#[test]
fn h01_group_names_follow_devtools() {
    assert_eq!(group_for_type("closure").as_deref(), Some("Function"));
    assert_eq!(group_for_type("regexp").as_deref(), Some("RegExp"));
    assert_eq!(group_for_type("hidden").as_deref(), Some("(system)"));
    assert_eq!(group_for_type("code").as_deref(), Some("(compiled code)"));
    assert_eq!(group_for_type("string").as_deref(), Some("(string)"));
    assert_eq!(
        group_for_type("concatenated string").as_deref(),
        Some("(concatenated string)")
    );
    assert_eq!(
        group_for_type("heap number").as_deref(),
        Some("(heap number)")
    );
    assert_eq!(group_for_type("object").as_deref(), Some(""));
    assert_eq!(group_for_type("synthetic"), None);
}
