//! Spec 049: tests of the pure logic behind `canopy diagnose`, `spacing`, `cascade`,
//! the before/after check and `reference`.

use super::*;
use serde_json::json;

fn rect(x: f64, y: f64, width: f64, height: f64) -> CanopyRect {
    CanopyRect {
        x,
        y,
        width,
        height,
    }
}

fn healthy() -> DiagnoseFacts {
    serde_json::from_value(json!({
        "ref": "r1", "selector": ".card", "tag": "div",
        "rect": {"x": 20, "y": 30, "width": 200, "height": 80},
        "margin": [0, 0, 16, 0], "border": [1, 1, 1, 1], "padding": [12, 16, 12, 16],
        "content": [166, 54],
        "display": "block", "position": "static",
        "overflowX": "visible", "overflowY": "visible",
        "client": [198, 78], "scroll": [198, 78],
        "sampled": 5, "docWidth": 800,
        "chain": [{"key": 0, "selector": "html", "reason": "root"}, {"key": 5, "selector": ".card"}],
        "parent": {"selector": "main", "display": "flex", "direction": "column", "gap": [16, 0],
                   "alignItems": "stretch", "overflow": "visible",
                   "rect": {"x": 0, "y": 0, "width": 800, "height": 600}},
    }))
    .unwrap()
}

fn codes(element: &Value) -> Vec<String> {
    element["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|issue| issue["code"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn s049_r01_healthy_element_has_no_issues_and_a_compact_shape() {
    let element = diagnose_element(&healthy());
    assert_eq!(codes(&element), Vec::<String>::new());
    assert_eq!(
        element["rect"],
        json!({"x": 20.0, "y": 30.0, "width": 200.0, "height": 80.0})
    );
    assert_eq!(
        element["box"],
        json!({"margin": [0.0, 0.0, 16.0, 0.0], "border": [1.0, 1.0, 1.0, 1.0],
               "padding": [12.0, 16.0, 12.0, 16.0], "content": [166.0, 54.0]})
    );
    assert_eq!(element["layout"]["display"], "block");
    assert_eq!(element["layout"]["parent"]["display"], "flex");
    assert_eq!(element["layout"]["parent"]["direction"], "column");
    assert_eq!(element["layout"]["parent"]["gap"], json!([16.0, 0.0]));
    // Empty facts are left out: an agent pays for every key.
    assert!(element.get("name").is_none());
    assert!(element["layout"].get("flex").is_none());
    assert!(element["layout"]["parent"].get("columns").is_none());
}

#[test]
fn s049_r01_clipped_by_an_ancestor_names_it_and_the_cut_sides() {
    let mut facts = healthy();
    facts.clips = vec![
        ClipFact {
            by: ".panel".into(),
            overflow: "hidden".into(),
            right: 40.25,
            ..ClipFact::default()
        },
        // A scroll container is not a defect: the content is reachable by scrolling.
        ClipFact {
            by: ".scroller".into(),
            overflow: "auto".into(),
            bottom: 300.0,
            ..ClipFact::default()
        },
        // Sub-pixel cuts are layout rounding.
        ClipFact {
            by: ".rounding".into(),
            overflow: "hidden".into(),
            left: 0.4,
            ..ClipFact::default()
        },
    ];
    let element = diagnose_element(&facts);
    assert_eq!(codes(&element), ["clipped"]);
    let issue = &element["issues"][0];
    assert_eq!(issue["by"], ".panel");
    assert_eq!(issue["overflow"], "hidden");
    assert_eq!(issue["cut"], json!({"right": 40.25}));
    assert_eq!(issue["severity"], "error");
    assert!(issue["hint"].as_str().unwrap().contains(".panel"));
}

fn chain(entries: Value) -> Vec<StackEntry> {
    serde_json::from_value(entries).unwrap()
}

#[test]
fn s049_r01_stacking_verdict_explains_who_wins_and_why() {
    let root = json!({"key": 0, "selector": "html", "reason": "root"});
    // Same stacking context, the cover has the larger z-index.
    let verdict = stacking_verdict(
        &chain(json!([root, {"key": 1, "selector": ".title"}])),
        &chain(json!([root, {"key": 2, "selector": ".badge", "zIndex": 5, "positioned": true}])),
        true,
    );
    assert!(
        verdict.contains(".badge") && verdict.contains("z-index 5"),
        "{verdict}"
    );
    assert!(verdict.contains("auto"), "{verdict}");

    // The classic trap: a large z-index inside a lower stacking context.
    let verdict = stacking_verdict(
        &chain(json!([root,
            {"key": 3, "selector": ".card", "zIndex": 1, "reason": "transform"},
            {"key": 4, "selector": ".menu", "zIndex": 9999, "positioned": true}])),
        &chain(json!([root, {"key": 5, "selector": ".header", "zIndex": 10, "positioned": true}])),
        false,
    );
    assert!(
        verdict.contains(".card") && verdict.contains("transform"),
        "{verdict}"
    );
    assert!(
        verdict.contains("9999") && verdict.contains(".header"),
        "{verdict}"
    );
    assert!(verdict.contains("cannot escape"), "{verdict}");

    // Equal levels: DOM order decides.
    let verdict = stacking_verdict(
        &chain(json!([root, {"key": 1, "selector": ".a", "positioned": true}])),
        &chain(json!([root, {"key": 2, "selector": ".b", "positioned": true}])),
        true,
    );
    assert!(verdict.contains("later in the DOM"), "{verdict}");

    // Positioned content paints above static content at the same level.
    let verdict = stacking_verdict(
        &chain(json!([root, {"key": 1, "selector": ".a"}])),
        &chain(json!([root, {"key": 2, "selector": ".b", "positioned": true}])),
        false,
    );
    assert!(verdict.contains("positioned"), "{verdict}");
}

#[test]
fn s049_r01_overlapped_needs_real_coverage_and_reports_the_cover() {
    let mut facts = healthy();
    let cover = |points: u32, center: bool| CoverFact {
        reference: Some("r9".into()),
        selector: ".badge".into(),
        points,
        center,
        later_in_dom: true,
        chain: chain(json!([{"key": 0, "selector": "html", "reason": "root"},
                            {"key": 9, "selector": ".badge", "zIndex": 5, "positioned": true}])),
    };
    // One corner of five is a touch, not a defect.
    facts.covers = vec![cover(1, false)];
    assert_eq!(codes(&diagnose_element(&facts)), Vec::<String>::new());
    // Two corners of five (40 %) is a real overlap even off the center.
    facts.covers = vec![cover(2, false)];
    assert_eq!(codes(&diagnose_element(&facts)), ["overlapped"]);
    facts.covers = vec![cover(3, true)];
    let element = diagnose_element(&facts);
    assert_eq!(codes(&element), ["overlapped"]);
    let issue = &element["issues"][0];
    assert_eq!(issue["by"], ".badge");
    assert_eq!(issue["byRef"], "r9");
    assert_eq!(issue["coverage"], 0.6);
    assert!(issue["why"].as_str().unwrap().contains("z-index 5"));
    // The center alone is enough: that is where a click lands.
    facts.covers = vec![cover(1, true)];
    assert_eq!(codes(&diagnose_element(&facts)), ["overlapped"]);
}

#[test]
fn s049_r01_truncated_text_says_how_and_how_much() {
    let mut facts = healthy();
    facts.has_text = true;
    facts.overflow_x = "hidden".into();
    facts.client = [198.0, 78.0];
    facts.scroll = [318.0, 78.0];
    facts.text = Some(TextFact {
        ellipsis: true,
        ..TextFact::default()
    });
    let element = diagnose_element(&facts);
    assert_eq!(codes(&element), ["truncated"]);
    assert_eq!(element["issues"][0]["how"], "ellipsis");
    assert_eq!(element["issues"][0]["hiddenPx"], json!({"x": 120.0}));

    facts.text = Some(TextFact {
        line_clamp: true,
        ..TextFact::default()
    });
    facts.overflow_x = "visible".into();
    facts.overflow_y = "hidden".into();
    facts.scroll = [198.0, 138.0];
    let element = diagnose_element(&facts);
    assert_eq!(element["issues"][0]["how"], "line-clamp");
    assert_eq!(element["issues"][0]["hiddenPx"], json!({"y": 60.0}));

    // Without text it is content cut by the element's own overflow.
    facts.has_text = false;
    facts.text = None;
    assert_eq!(codes(&diagnose_element(&facts)), ["clipsContent"]);
}

#[test]
fn s049_r01_spills_overflows_parent_and_outside_document() {
    let mut facts = healthy();
    facts.scroll = [260.0, 78.0];
    let element = diagnose_element(&facts);
    assert_eq!(codes(&element), ["spills"]);
    assert_eq!(element["issues"][0]["by"], json!({"x": 62.0}));

    let mut facts = healthy();
    facts.rect = rect(700.0, 30.0, 160.0, 80.0);
    let element = diagnose_element(&facts);
    assert_eq!(codes(&element), ["overflowsParent", "outsideDocument"]);
    assert_eq!(element["issues"][0]["by"], "main");
    assert_eq!(element["issues"][0]["beyond"], json!({"right": 60.0}));
    // The parent is a flex container: the hint is the flex one.
    assert!(
        element["issues"][0]["hint"]
            .as_str()
            .unwrap()
            .contains("min-width")
    );
    assert_eq!(element["issues"][1]["beyond"], json!({"right": 60.0}));

    // Absolutely positioned elements leave their parent on purpose.
    facts.position = "absolute".into();
    assert_eq!(codes(&diagnose_element(&facts)), ["outsideDocument"]);
}

#[test]
fn s049_r01_small_target_only_for_interactive_block_targets() {
    let mut facts = healthy();
    facts.rect = rect(20.0, 30.0, 18.0, 18.0);
    assert_eq!(codes(&diagnose_element(&facts)), Vec::<String>::new());
    facts.interactive = true;
    let element = diagnose_element(&facts);
    assert_eq!(codes(&element), ["smallTarget"]);
    assert_eq!(element["issues"][0]["size"], json!([18.0, 18.0]));
    assert_eq!(element["issues"][0]["min"], 24.0);
    assert_eq!(element["issues"][0]["severity"], "warning");
    // WCAG 2.5.8 exempts links inside a sentence.
    facts.inline = true;
    assert_eq!(codes(&diagnose_element(&facts)), Vec::<String>::new());
}

#[test]
fn s049_r01_hidden_and_zero_size_stop_the_other_checks() {
    let mut facts = healthy();
    facts.hidden = Some(HiddenFact {
        reason: "display:none".into(),
        by: Some(".drawer".into()),
    });
    facts.interactive = true;
    facts.rect = rect(0.0, 0.0, 0.0, 0.0);
    let element = diagnose_element(&facts);
    assert_eq!(codes(&element), ["hidden"]);
    assert_eq!(element["issues"][0]["reason"], "display:none");
    assert_eq!(element["issues"][0]["by"], ".drawer");

    facts.hidden = None;
    let element = diagnose_element(&facts);
    assert_eq!(codes(&element), ["zeroSize"]);
}

#[test]
fn s049_r01_report_counts_issues_by_code() {
    let mut broken = healthy();
    broken.selector = ".broken".into();
    broken.interactive = true;
    broken.rect = rect(20.0, 30.0, 18.0, 18.0);
    let report = diagnose_report(&[healthy(), broken], 7, true);
    assert_eq!(report["elements"].as_array().unwrap().len(), 2);
    assert_eq!(
        report["summary"],
        json!({"elements": 2, "withIssues": 1, "issues": {"smallTarget": 1}})
    );
    assert_eq!(report["total"], 7);
    assert_eq!(report["truncated"], true);
    assert_eq!(report["coordinates"], "document");
}

// ---------- before / after ----------

#[test]
fn s049_r05_changes_list_fixed_new_remaining_and_moved() {
    let mut clipped = healthy();
    clipped.clips = vec![ClipFact {
        by: ".panel".into(),
        overflow: "hidden".into(),
        right: 40.0,
        ..ClipFact::default()
    }];
    let mut small = healthy();
    small.selector = ".icon".into();
    small.interactive = true;
    small.rect = rect(0.0, 0.0, 16.0, 16.0);
    let before = diagnose_check(&diagnose_report(&[clipped, small.clone()], 2, false));

    let mut widened = healthy();
    widened.rect = rect(20.0, 30.0, 160.0, 80.0);
    let after = diagnose_check(&diagnose_report(
        &[widened.clone(), small.clone()],
        2,
        false,
    ));
    let changes = check_changes(&before, &after);
    assert_eq!(changes["verdict"], "improved");
    assert_eq!(
        changes["fixed"],
        json!([{"key": ".card", "code": "clipped"}])
    );
    assert_eq!(
        changes["remaining"],
        json!([{"key": ".icon", "code": "smallTarget"}])
    );
    assert_eq!(changes["new"], json!([]));
    assert_eq!(
        changes["moved"],
        json!([{"key": ".card", "dx": 0.0, "dy": 0.0, "dw": -40.0, "dh": 0.0}])
    );

    let mut big = small.clone();
    big.rect = rect(0.0, 0.0, 24.0, 24.0);
    let fixed = diagnose_check(&diagnose_report(&[widened.clone(), big], 2, false));
    assert_eq!(check_changes(&before, &fixed)["verdict"], "fixed");

    // A defect that was not there before is a regression, whatever else was fixed.
    let mut spilling = widened.clone();
    spilling.scroll = [400.0, 78.0];
    let worse = diagnose_check(&diagnose_report(&[spilling, small], 2, false));
    let changes = check_changes(&before, &worse);
    assert_eq!(changes["verdict"], "regressed");
    assert_eq!(changes["new"], json!([{"key": ".card", "code": "spills"}]));

    assert_eq!(check_changes(&before, &before)["verdict"], "unchanged");
    let clean = diagnose_check(&diagnose_report(&[healthy()], 1, false));
    assert_eq!(check_changes(&clean, &clean)["verdict"], "clean");
}

#[test]
fn s049_r05_a_vanished_defective_element_is_not_a_fix() {
    let mut small = healthy();
    small.interactive = true;
    small.rect = rect(0.0, 0.0, 16.0, 16.0);
    let before = diagnose_check(&diagnose_report(&[small], 1, false));
    let mut other = healthy();
    other.selector = ".other".into();
    let after = diagnose_check(&diagnose_report(&[other], 1, false));
    let changes = check_changes(&before, &after);
    assert_eq!(changes["missing"], json!([".card"]));
    assert_eq!(changes["added"], json!([".other"]));
    assert_eq!(changes["verdict"], "unchanged");
}

#[test]
fn s049_r05_saved_checks_are_bounded_and_named() {
    let mut saved = SavedChecks::default();
    for index in 0..MAX_SAVED_CHECKS + 2 {
        saved.save(&format!("c{index}"), CheckRecord::default());
    }
    assert_eq!(saved.names().len(), MAX_SAVED_CHECKS);
    assert!(saved.get("c0").is_err());
    let error = saved.get("nope").unwrap_err();
    assert_eq!(error.code, "CANOPY_NOT_FOUND");
    assert!(error.message.contains("c9"), "{}", error.message);
    assert!(saved.get("c9").is_ok());
    // Saving again under the same name replaces it without evicting another.
    saved.save("c9", CheckRecord::default());
    assert_eq!(saved.names().len(), MAX_SAVED_CHECKS);

    assert_eq!(validate_check_name(" before ").unwrap(), "before");
    for bad in ["", "a b", "x/y", &"n".repeat(41)] {
        assert!(validate_check_name(bad).is_err(), "{bad:?}");
    }
}

// ---------- spacing ----------

fn item(index: usize, r: CanopyRect) -> SpacingItem {
    SpacingItem {
        reference: Some(format!("r{index}")),
        selector: format!(".i{index}"),
        rect: r,
    }
}

#[test]
fn s049_r02_vertical_stack_finds_the_odd_gap_and_the_misaligned_item() {
    let items = [
        item(1, rect(40.0, 0.0, 200.0, 40.0)),
        item(2, rect(40.0, 56.0, 200.0, 40.0)),
        item(3, rect(44.0, 120.0, 200.0, 40.0)),
        item(4, rect(40.0, 176.0, 200.0, 40.0)),
    ];
    let report = spacing_report(&items, None, DEFAULT_SPACING_TOLERANCE, None);
    assert_eq!(report["axis"], "y");
    assert_eq!(report["count"], 4);
    assert_eq!(report["lines"], 1);
    assert_eq!(
        report["gaps"],
        json!([{"between": [1, 2], "px": 16.0},
               {"between": [2, 3], "px": 24.0, "outlier": true, "delta": 8.0},
               {"between": [3, 4], "px": 16.0}])
    );
    assert_eq!(
        report["gap"],
        json!({"mode": 16.0, "min": 16.0, "max": 24.0, "consistent": false})
    );
    assert_eq!(
        report["alignment"],
        json!({"edge": "left", "consistent": false, "outliers": [{"index": 3, "delta": 4.0}]})
    );
    let issues = report["issues"].as_array().unwrap();
    assert_eq!(issues.len(), 2);
    assert_eq!(issues[0]["code"], "gap");
    assert_eq!(issues[0]["between"], json!([2, 3]));
    assert_eq!(issues[0]["expected"], 16.0);
    assert_eq!(issues[1]["code"], "misaligned");
    assert_eq!(issues[1]["index"], 3);
    // One ruler per gap, drawn where both items overlap on the cross axis.
    let segments = report["segments"].as_array().unwrap();
    assert_eq!(segments.len(), 3);
    assert_eq!(
        segments[0],
        json!({"x1": 140.0, "y1": 40.0, "x2": 140.0, "y2": 56.0, "label": "16px", "outlier": false})
    );
    assert_eq!(segments[1]["outlier"], true);
    // Sub-pixel layout noise stays in the numbers, not in the drawn chips.
    let items = [
        item(1, rect(0.0, 0.0, 101.66, 34.0)),
        item(2, rect(105.65, 0.0, 101.66, 34.0)),
        item(3, rect(211.82, 0.0, 101.66, 34.0)),
    ];
    let report = spacing_report(&items, None, DEFAULT_SPACING_TOLERANCE, None);
    assert_eq!(report["gaps"][0]["px"], 3.99);
    assert_eq!(report["segments"][0]["label"], "4px");
    assert_eq!(report["segments"][1]["label"], "4.5px");
}

#[test]
fn s049_r02_consistent_row_and_tolerance() {
    let items = [
        item(1, rect(0.0, 10.0, 50.0, 30.0)),
        item(2, rect(62.0, 10.0, 80.0, 30.0)),
        item(3, rect(154.3, 10.0, 40.0, 30.0)),
    ];
    let report = spacing_report(&items, None, 0.5, None);
    assert_eq!(report["axis"], "x");
    assert_eq!(report["gap"]["consistent"], true);
    assert_eq!(report["gap"]["mode"], 12.0);
    assert_eq!(
        report["alignment"],
        json!({"edge": "top", "consistent": true, "outliers": []})
    );
    assert_eq!(report["issues"], json!([]));
    // A tighter tolerance turns the 0.3 px drift into an outlier.
    let strict = spacing_report(&items, None, 0.1, None);
    assert_eq!(strict["gap"]["consistent"], false);
    // The axis can be forced.
    assert_eq!(
        spacing_report(&items, Some(AlignAxis::Y), 0.5, None)["axis"],
        "y"
    );
}

#[test]
fn s049_r02_wrapped_rows_report_lines_and_line_gaps() {
    let items = [
        item(1, rect(0.0, 0.0, 100.0, 40.0)),
        item(2, rect(110.0, 0.0, 100.0, 40.0)),
        item(3, rect(0.0, 60.0, 100.0, 40.0)),
        item(4, rect(118.0, 60.0, 100.0, 40.0)),
    ];
    let report = spacing_report(&items, None, 0.5, None);
    assert_eq!(report["axis"], "x");
    assert_eq!(report["lines"], 2);
    // Gaps never join the last item of a row with the first of the next one.
    assert_eq!(
        report["gaps"],
        json!([{"between": [1, 2], "px": 10.0},
               {"between": [3, 4], "px": 18.0, "outlier": true, "delta": 8.0}])
    );
    assert_eq!(report["gap"]["modeTie"], true);
    assert_eq!(report["lineGaps"], json!([20.0]));
}

#[test]
fn s049_r02_insets_against_the_container_and_degenerate_sets() {
    let items = [
        item(1, rect(24.0, 16.0, 100.0, 40.0)),
        item(2, rect(24.0, 72.0, 100.0, 40.0)),
    ];
    let report = spacing_report(&items, None, 0.5, Some(rect(0.0, 0.0, 160.0, 128.0)));
    assert_eq!(
        report["insets"],
        json!({"top": 16.0, "right": 36.0, "bottom": 16.0, "left": 24.0})
    );
    let single = spacing_report(&items[..1], None, 0.5, None);
    assert_eq!(single["gaps"], json!([]));
    assert_eq!(single["gap"], Value::Null);
    assert_eq!(single["issues"], json!([]));
    // Overlapping items are a negative gap, reported as such.
    let overlapping = [
        item(1, rect(0.0, 0.0, 100.0, 40.0)),
        item(2, rect(0.0, 30.0, 100.0, 40.0)),
        item(3, rect(0.0, 80.0, 100.0, 40.0)),
        item(4, rect(0.0, 130.0, 100.0, 40.0)),
    ];
    let report = spacing_report(&overlapping, Some(AlignAxis::Y), 0.5, None);
    assert_eq!(report["gaps"][0]["px"], -10.0);
    assert_eq!(report["gaps"][0]["outlier"], true);
}

#[test]
fn s049_r05_spacing_check_keys_gaps_by_their_pair() {
    let items = [
        item(1, rect(40.0, 0.0, 200.0, 40.0)),
        item(2, rect(40.0, 56.0, 200.0, 40.0)),
        item(3, rect(44.0, 120.0, 200.0, 40.0)),
        item(4, rect(40.0, 176.0, 200.0, 40.0)),
    ];
    let before = spacing_check(&spacing_report(&items, None, 0.5, None));
    let fixed_items = [
        item(1, rect(40.0, 0.0, 200.0, 40.0)),
        item(2, rect(40.0, 56.0, 200.0, 40.0)),
        item(3, rect(40.0, 112.0, 200.0, 40.0)),
        item(4, rect(40.0, 168.0, 200.0, 40.0)),
    ];
    let after = spacing_check(&spacing_report(&fixed_items, None, 0.5, None));
    let changes = check_changes(&before, &after);
    assert_eq!(changes["verdict"], "fixed");
    assert_eq!(
        changes["fixed"],
        json!([{"key": ".i2 | .i3", "code": "gap"}, {"key": ".i3", "code": "misaligned"}])
    );
}

// ---------- cascade ----------

fn rule(sheet: &str, selector: &str, origin: &str, line: u32, properties: Value) -> Value {
    let properties: Vec<Value> = properties
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
        .map(|(index, property)| {
            let mut property = property.clone();
            if property.get("range").is_none() && property["implicit"] != json!(true) {
                property["range"] = json!({"startLine": line + 1 + index as u32, "startColumn": 2});
            }
            property
        })
        .collect();
    json!({"rule": {
        "styleSheetId": sheet,
        "selectorList": {"text": selector, "range": {"startLine": line, "startColumn": 0}},
        "origin": origin,
        "style": {"cssProperties": properties},
    }, "matchingSelectors": [0]})
}

fn sheets() -> BTreeMap<String, CascadeSheet> {
    BTreeMap::from([
        (
            "app".to_string(),
            CascadeSheet {
                url: Some("https://cdn.example/app.css?token=secret123".into()),
                inline: false,
                start_line: 0,
            },
        ),
        (
            "inline".to_string(),
            CascadeSheet {
                url: Some("https://example.com/page".into()),
                inline: true,
                start_line: 10,
            },
        ),
    ])
}

fn cascade(matched: Value, computed: Value, requested: &[&str]) -> Value {
    let computed: Map<String, Value> = serde_json::from_value(computed).unwrap();
    let ancestors = vec![
        ".toolbar".to_string(),
        "body".to_string(),
        "html".to_string(),
    ];
    let requested: Vec<String> = requested.iter().map(|name| name.to_string()).collect();
    let properties = cascade_properties(&requested).unwrap();
    cascade_report(
        &CascadeInput {
            matched: &matched,
            computed: &computed,
            sheets: &sheets(),
            element: ".btn.primary",
            ancestors: &ancestors,
        },
        &properties,
    )
}

#[test]
fn s049_r03_the_last_matching_rule_wins_and_the_beaten_ones_are_listed() {
    let matched = json!({
        "matchedCSSRules": [
            rule("ua", "button", "user-agent", 0, json!([{"name": "color", "value": "buttontext"}])),
            rule("app", ".btn", "regular", 11, json!([{"name": "color", "value": "black"}])),
            rule("inline", ".btn.primary", "regular", 3, json!([{"name": "color", "value": "white"}])),
        ],
    });
    let report = cascade(matched, json!({"color": "rgb(255, 255, 255)"}), &["color"]);
    assert_eq!(report["element"], ".btn.primary");
    let color = &report["properties"][0];
    assert_eq!(color["property"], "color");
    assert_eq!(color["computed"], "rgb(255, 255, 255)");
    assert_eq!(color["value"], "white");
    assert_eq!(color["selector"], ".btn.primary");
    assert_eq!(color["origin"], "author");
    // An inline <style>: its line is the line in the HTML document.
    assert_eq!(color["source"], json!({"sheet": "<style>", "line": 15}));
    assert_eq!(
        color["overridden"],
        json!([
            {"value": "black", "selector": ".btn",
             "source": {"url": "https://cdn.example/app.css?token=%5Bredacted%5D", "line": 13}},
        ])
    );
    // The browser default it also beat is not a rival worth the tokens.
}

#[test]
fn s049_r03_important_inline_and_disabled_declarations() {
    let matched = json!({
        "inlineStyle": {"cssProperties": [
            {"name": "color", "value": "red", "range": {"startLine": 0, "startColumn": 0}},
            {"name": "margin-top", "value": "4px", "range": {"startLine": 0, "startColumn": 12}},
        ]},
        "matchedCSSRules": [
            rule("app", ".btn", "regular", 4, json!([
                {"name": "color", "value": "blue !important", "important": true},
                {"name": "margin-top", "value": "8px", "disabled": true},
                {"name": "margin-top", "value": "oops", "parsedOk": false},
            ])),
            rule("app", ".btn.primary", "regular", 20, json!([{"name": "color", "value": "green"}])),
        ],
    });
    let report = cascade(
        matched,
        json!({"color": "rgb(0, 0, 255)", "margin-top": "4px"}),
        &["color", "margin-top"],
    );
    let color = &report["properties"][0];
    assert_eq!(color["value"], "blue");
    assert_eq!(color["important"], true);
    assert_eq!(color["selector"], ".btn");
    // The inline style is the strongest normal declaration, so it is listed first.
    assert_eq!(color["overridden"][0]["selector"], "style attribute");
    assert_eq!(
        color["overridden"][0]["source"],
        json!({"sheet": "style attribute"})
    );
    assert_eq!(color["overridden"][1]["selector"], ".btn.primary");
    let margin = &report["properties"][1];
    assert_eq!(margin["value"], "4px");
    assert_eq!(margin["origin"], "inline");
    // Disabled and unparsed declarations never took part.
    assert!(margin.get("overridden").is_none());
}

#[test]
fn s049_r03_inherited_default_and_variables() {
    let matched = json!({
        "matchedCSSRules": [
            rule("app", ".btn", "regular", 30, json!([
                {"name": "background-color", "value": "var(--brand, #000)"},
                {"name": "border-top-color", "value": "var(--edge)"},
            ])),
        ],
        "inherited": [
            {"matchedCSSRules": [
                rule("app", ".toolbar", "regular", 40, json!([
                    // Not inherited: must not leak into the element.
                    {"name": "background-color", "value": "pink"},
                    {"name": "z-index", "value": "3"},
                    {"name": "--edge", "value": "var(--brand)"},
                ])),
            ]},
            {"inlineStyle": {"cssProperties": [{"name": "font-size", "value": "14px", "range": {"startLine": 0, "startColumn": 0}}]},
             "matchedCSSRules": []},
            {"matchedCSSRules": [
                rule("app", ":root", "regular", 1, json!([{"name": "--brand", "value": " #0a7755"}])),
                rule("app", "html", "regular", 5, json!([{"name": "font-size", "value": "16px"}])),
            ]},
        ],
    });
    let report = cascade(
        matched,
        json!({"background-color": "rgb(10, 119, 85)", "font-size": "14px", "z-index": "auto",
               "border-top-color": "rgb(10, 119, 85)"}),
        &[
            "background-color",
            "font-size",
            "z-index",
            "border-top-color",
        ],
    );
    let background = &report["properties"][0];
    assert_eq!(background["value"], "var(--brand, #000)");
    assert_eq!(
        background["variables"],
        json!([{"name": "--brand", "value": "#0a7755", "selector": ":root", "from": "html",
                "source": {"url": "https://cdn.example/app.css?token=%5Bredacted%5D", "line": 3}}])
    );
    let font = &report["properties"][1];
    assert_eq!(font["origin"], "inherited");
    assert_eq!(font["from"], "body");
    assert_eq!(font["value"], "14px");
    assert_eq!(font["selector"], "style attribute");
    assert_eq!(
        report["properties"][2],
        json!({"property": "z-index", "computed": "auto", "origin": "default"})
    );
    // A variable defined through another variable is followed to the end.
    let edge = &report["properties"][3];
    let names: Vec<&str> = edge["variables"]
        .as_array()
        .unwrap()
        .iter()
        .map(|variable| variable["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["--edge", "--brand"]);
    assert_eq!(edge["variables"][0]["from"], ".toolbar");
}

#[test]
fn s049_r03_shorthands_fold_when_one_declaration_set_them() {
    let matched = json!({
        "matchedCSSRules": [
            rule("app", ".btn", "regular", 7, json!([
                {"name": "padding", "value": "8px 16px"},
                {"name": "padding-top", "value": "8px", "implicit": true},
                {"name": "padding-right", "value": "16px", "implicit": true},
                {"name": "padding-bottom", "value": "8px", "implicit": true},
                {"name": "padding-left", "value": "16px", "implicit": true},
                {"name": "margin", "value": "0"},
                {"name": "margin-top", "value": "0px", "implicit": true},
                {"name": "margin-right", "value": "0px", "implicit": true},
                {"name": "margin-bottom", "value": "0px", "implicit": true},
                {"name": "margin-left", "value": "0px", "implicit": true},
            ])),
            rule("app", ".btn.primary", "regular", 22, json!([{"name": "margin-left", "value": "12px"}])),
        ],
    });
    let computed = json!({"padding-top": "8px", "padding-right": "16px", "padding-bottom": "8px",
        "padding-left": "16px", "margin-top": "0px", "margin-right": "0px", "margin-bottom": "0px",
        "margin-left": "12px"});
    let report = cascade(matched, computed, &["padding", "margin"]);
    let properties = report["properties"].as_array().unwrap();
    assert_eq!(properties[0]["property"], "padding");
    assert_eq!(properties[0]["value"], "8px 16px");
    assert_eq!(properties[0]["computed"], "8px 16px 8px 16px");
    assert_eq!(properties[0]["source"]["line"], 9);
    // Two declarations set `margin`: each longhand is listed with its own winner.
    let names: Vec<&str> = properties[1..]
        .iter()
        .map(|property| property["property"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        ["margin-top", "margin-right", "margin-bottom", "margin-left"]
    );
    assert_eq!(properties[4]["selector"], ".btn.primary");
    assert_eq!(properties[4]["overridden"][0]["value"], "0px");
}

#[test]
fn s049_r03_values_are_redacted_bounded_and_media_and_layers_reported() {
    let mut scoped = rule(
        "app",
        ".btn",
        "regular",
        2,
        json!([
            {"name": "background-image", "value": "url(\"https://img.example/a.png?token=abc123\")"},
        ]),
    );
    scoped["rule"]["media"] = json!([{"text": "(min-width: 600px)", "source": "mediaRule"},
                                      {"text": "screen", "source": "linkedSheet"}]);
    scoped["rule"]["layers"] = json!([{"text": "components"}]);
    let report = cascade(
        json!({"matchedCSSRules": [scoped]}),
        json!({"background-image": "url(\"https://img.example/a.png?token=abc123\")"}),
        &["background-image"],
    );
    let image = &report["properties"][0];
    assert_eq!(
        image["value"],
        "url(\"https://img.example/a.png?token=%5Bredacted%5D\")"
    );
    assert_eq!(
        image["computed"],
        "url(\"https://img.example/a.png?token=%5Bredacted%5D\")"
    );
    assert_eq!(image["media"], "(min-width: 600px)");
    assert_eq!(image["layer"], "components");
    assert!(report["note"].as_str().unwrap().contains("@layer"));
}

#[test]
fn s049_r03_property_names_are_validated() {
    let names =
        |list: &[&str]| -> Vec<String> { list.iter().map(|name| name.to_string()).collect() };
    let parsed = cascade_properties(&names(&[" Color ", "--Brand-Color", "margin"])).unwrap();
    assert_eq!(parsed[0].name, "color");
    // Custom properties are case-sensitive.
    assert_eq!(parsed[1].name, "--Brand-Color");
    assert_eq!(parsed[2].longhands.len(), 4);
    assert!(cascade_properties(&[]).is_err());
    assert!(cascade_properties(&names(&["color; x"])).is_err());
    assert!(cascade_properties(&names(&["content"])).is_err());
    assert!(cascade_properties(&vec!["color".to_string(); MAX_CASCADE_PROPERTIES + 1]).is_err());
}

// ---------- reference ----------

#[test]
fn s049_r08_reference_fit_accepts_integer_scales_and_reports_mismatches() {
    assert_eq!(
        reference_fit((800, 600), (800, 600)),
        ReferenceFit {
            scale: 1,
            width: 800,
            height: 600,
            size_mismatch: false
        }
    );
    assert_eq!(
        reference_fit((1600, 1200), (800, 600)),
        ReferenceFit {
            scale: 2,
            width: 800,
            height: 600,
            size_mismatch: false
        }
    );
    assert_eq!(reference_fit((2400, 1800), (800, 600)).scale, 3);
    // Anything else compares the common top-left area at 1:1 and says so.
    assert_eq!(
        reference_fit((1000, 500), (800, 600)),
        ReferenceFit {
            scale: 1,
            width: 800,
            height: 500,
            size_mismatch: true
        }
    );
    // A full-page mockup against a viewport: same width, taller.
    assert_eq!(
        reference_fit((800, 2400), (800, 600)),
        ReferenceFit {
            scale: 1,
            width: 800,
            height: 600,
            size_mismatch: true
        }
    );
}

#[test]
fn s049_r08_downscale_averages_blocks() {
    let image = CaptureImage::new(
        4,
        2,
        vec![
            0, 0, 0, 255, 255, 255, 255, 255, 10, 20, 30, 255, 10, 20, 30, 255, //
            255, 255, 255, 255, 0, 0, 0, 255, 10, 20, 30, 255, 10, 20, 30, 255,
        ],
    )
    .unwrap();
    let small = downscale_image(&image, 2).unwrap();
    assert_eq!((small.width, small.height), (2, 1));
    assert_eq!(small.rgba, vec![128, 128, 128, 255, 10, 20, 30, 255]);
    assert_eq!(downscale_image(&image, 1).unwrap(), image);
    assert!(downscale_image(&image, 3).is_err());
}

#[test]
fn s049_r08_diff_regions_are_connected_tight_and_ordered() {
    let (width, height) = (64u32, 48u32);
    let mut mask = vec![false; (width * height) as usize];
    let mut paint = |x0: u32, y0: u32, w: u32, h: u32| {
        for y in y0..y0 + h {
            for x in x0..x0 + w {
                mask[(y * width + x) as usize] = true;
            }
        }
    };
    paint(2, 3, 5, 4); // 20 px, one cell
    paint(30, 20, 20, 10); // 200 px, spans cells: one region
    paint(60, 44, 2, 2); // 4 px
    let (regions, total) = diff_regions(&mask, width, height, 8, 10);
    assert_eq!(total, 3);
    assert_eq!(
        regions,
        vec![
            DiffRegion {
                x: 30,
                y: 20,
                width: 20,
                height: 10,
                pixels: 200
            },
            DiffRegion {
                x: 2,
                y: 3,
                width: 5,
                height: 4,
                pixels: 20
            },
            DiffRegion {
                x: 60,
                y: 44,
                width: 2,
                height: 2,
                pixels: 4
            },
        ]
    );
    let (limited, total) = diff_regions(&mask, width, height, 8, 1);
    assert_eq!((limited.len(), total), (1, 3));
    assert_eq!(diff_regions(&[false; 64], 8, 8, 8, 4), (Vec::new(), 0));
}

#[test]
fn s049_r02_an_edge_most_items_share_flags_the_one_that_does_not() {
    // Five block items; the fourth is indented by a margin, so it is narrower: every right
    // edge agrees and only the left edges show the defect.
    let stack = |boxes: &[(f64, f64)]| -> Vec<SpacingItem> {
        boxes
            .iter()
            .enumerate()
            .map(|(i, (x, width))| item(i + 1, rect(*x, i as f64 * 44.0, *width, 28.0)))
            .collect()
    };
    let items = stack(&[
        (24.0, 240.0),
        (24.0, 240.0),
        (24.0, 240.0),
        (30.0, 234.0),
        (24.0, 240.0),
    ]);
    let report = spacing_report(&items, None, DEFAULT_SPACING_TOLERANCE, None);
    assert_eq!(
        report["alignment"],
        json!({"edge": "left", "consistent": false, "outliers": [{"index": 4, "delta": 6.0}]})
    );
    assert_eq!(report["issues"][0]["code"], "misaligned");
    // Three items, one indented the same way.
    let items = stack(&[(24.0, 240.0), (30.0, 234.0), (24.0, 240.0)]);
    let report = spacing_report(&items, None, DEFAULT_SPACING_TOLERANCE, None);
    assert_eq!(report["alignment"]["edge"], "left");
    assert_eq!(
        report["alignment"]["outliers"],
        json!([{"index": 2, "delta": 6.0}])
    );
    // Left-aligned labels of different widths are not misaligned on the right.
    let items = stack(&[
        (24.0, 80.0),
        (24.0, 120.0),
        (24.0, 95.0),
        (24.0, 140.0),
        (24.0, 60.0),
    ]);
    let report = spacing_report(&items, None, DEFAULT_SPACING_TOLERANCE, None);
    assert_eq!(
        report["alignment"],
        json!({"edge": "left", "consistent": true, "outliers": []})
    );
    assert_eq!(report["issues"], json!([]));
}

/// What Blink really sends: the declarations of the source and then the CSSOM view of the
/// same block (no `range`), where shorthands are expanded and a shorthand with `var()`
/// leaves its longhands empty.
#[test]
fn s049_r03_cssom_copies_are_not_second_declarations() {
    let copy = |name: &str, value: &str| json!({"name": name, "value": value, "range": null});
    let matched = json!({
        "matchedCSSRules": [
            // A browser default is beaten too, but it is not reported as a rival.
            rule("ua", "button", "user-agent", 0, json!([copy("color", "buttontext")])),
            rule("app", ".btn", "regular", 3, json!([
                {"name": "color", "value": "red"},
                {"name": "padding", "value": "6px 14px"},
                {"name": "background", "value": "#e7eef0"},
                copy("color", "red"),
                copy("padding-top", "6px"), copy("padding-right", "14px"),
                copy("padding-bottom", "6px"), copy("padding-left", "14px"),
                copy("background-color", "rgb(231, 238, 240)"),
            ])),
            rule("app", ".btn.primary", "regular", 6, json!([
                {"name": "color", "value": "#ffffff !important", "important": true},
                {"name": "background", "value": "var(--brand)"},
                copy("background-color", ""),
                {"name": "color", "value": "rgb(255, 255, 255) !important", "important": true, "range": null},
            ])),
        ],
        "inlineStyle": {"cssProperties": [
            {"name": "padding", "value": "8px 18px", "range": {"startLine": 0, "startColumn": 0}},
            copy("padding-top", "8px"), copy("padding-right", "18px"),
            copy("padding-bottom", "8px"), copy("padding-left", "18px"),
        ]},
        "inherited": [
            {"matchedCSSRules": []},
            {"matchedCSSRules": []},
            {"matchedCSSRules": [rule("app", ":root", "regular", 1, json!([
                {"name": "--brand", "value": "#1f6f7a"}, copy("--brand", "#1f6f7a"),
            ]))]},
        ],
    });
    let computed = json!({"color": "rgb(255, 255, 255)", "background-color": "rgb(31, 111, 122)",
        "padding-top": "8px", "padding-right": "18px", "padding-bottom": "8px", "padding-left": "18px"});
    let report = cascade(matched, computed, &["color", "background-color", "padding"]);
    let properties = report["properties"].as_array().unwrap();
    assert_eq!(properties.len(), 3);
    let color = &properties[0];
    assert_eq!(color["value"], "#ffffff");
    assert_eq!(color["important"], true);
    assert_eq!(color["source"]["line"], 8);
    let beaten = color["overridden"].as_array().unwrap();
    assert_eq!(beaten.len(), 1, "{beaten:?}");
    assert_eq!(beaten[0]["value"], "red");
    assert_eq!(beaten[0]["source"]["line"], 5);
    // The longhand of a var() shorthand: the authored shorthand is the declaration.
    let background = &properties[1];
    assert_eq!(background["value"], "var(--brand)");
    assert_eq!(background["via"], "background");
    assert_eq!(background["selector"], ".btn.primary");
    assert_eq!(background["source"]["line"], 9);
    assert_eq!(background["variables"][0]["name"], "--brand");
    assert_eq!(background["variables"][0]["value"], "#1f6f7a");
    assert_eq!(background["variables"][0]["from"], "html");
    assert_eq!(background["overridden"][0]["value"], "rgb(231, 238, 240)");
    assert_eq!(background["overridden"][0]["via"], "background");
    // A folded shorthand lists the shorthand declarations it beat.
    let padding = &properties[2];
    assert_eq!(padding["property"], "padding");
    assert_eq!(padding["value"], "8px 18px");
    assert_eq!(padding["origin"], "inline");
    assert_eq!(
        padding["overridden"],
        json!([{"value": "6px 14px", "selector": ".btn",
                "source": {"url": "https://cdn.example/app.css?token=%5Bredacted%5D", "line": 6}}])
    );
}
