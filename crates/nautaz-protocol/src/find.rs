//! Spec 024: `find` — the refs of the elements a locator matches, without a full snapshot.
//!
//! The locator is the shared spec 023 [`Locator`] minus its `ref` strategy (`find` exists
//! to produce refs). Matching is pure ([`name_matches`]) so DOM and AX modes agree: names
//! and texts are compared after collapsing whitespace, exactly (case-sensitive) or as a
//! case-insensitive substring.

use super::*;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

pub const DEFAULT_FIND_LIMIT: u32 = 10;
pub const MAX_FIND_LIMIT: u32 = 50;
/// Characters of the accessible name returned per match.
pub const FIND_NAME_CHARS: usize = 80;

/// `find` parameters; shared by the command (with `space`) and the plan step (with `as`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FindElementsQuery {
    #[serde(default)]
    pub space: String,
    /// `{role, name?, exact?}`, `{text, exact?}` or `{selector}`; never `ref`.
    pub locator: Locator,
    /// `dom` (default) or `ax`. A selector locator always runs the DOM probe.
    #[serde(default)]
    pub mode: SnapshotMode,
    #[serde(default = "default_find_limit")]
    pub limit: u32,
    /// Also return matches that are not visible (zero size, hidden).
    #[serde(default)]
    pub include_hidden: bool,
    #[serde(rename = "as", default, skip_serializing_if = "Option::is_none")]
    pub as_var: Option<String>,
}
fn default_find_limit() -> u32 {
    DEFAULT_FIND_LIMIT
}
impl FindElementsQuery {
    pub fn validate(&self) -> Result<(), CommandError> {
        if !(1..=MAX_FIND_LIMIT).contains(&self.limit) {
            return Err(CommandError::invalid_argument(format!(
                "find limit must be 1..={MAX_FIND_LIMIT}"
            )));
        }
        if self.locator.reference.is_some() || self.locator.revision.is_some() {
            return Err(CommandError::invalid_argument(
                "find locator takes role (with optional name), text or selector, not ref",
            ));
        }
        self.locator.validate()
    }
    /// The mode that actually runs: selectors are a DOM concept.
    pub fn effective_mode(&self) -> SnapshotMode {
        if self.locator.selector.is_some() {
            SnapshotMode::Dom
        } else {
            self.mode
        }
    }
}

/// One element a locator matched.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FindMatch {
    #[serde(rename = "ref")]
    pub reference: String,
    pub role: String,
    pub name: String,
    pub rect: SnapshotRect,
    pub visible: bool,
    #[serde(default)]
    pub in_viewport: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub states: Option<Map<String, Value>>,
    /// Same-origin iframe chain that contains the element (as in `snapshot`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<String>,
}

/// Page of matches: hidden ones dropped unless `includeHidden`, names cut to
/// `FIND_NAME_CHARS`, at most `limit`, with the total before the cut.
pub fn build_find_result(
    matches: Vec<FindMatch>,
    query: &FindElementsQuery,
    scan_truncated: bool,
) -> Value {
    let kept: Vec<FindMatch> = matches
        .into_iter()
        .filter(|found| query.include_hidden || found.visible)
        .collect();
    let total = kept.len();
    let page: Vec<FindMatch> = kept
        .into_iter()
        .take(query.limit as usize)
        .map(|mut found| {
            if found.name.chars().count() > FIND_NAME_CHARS {
                found.name = found.name.chars().take(FIND_NAME_CHARS).collect();
            }
            found
        })
        .collect();
    json!({
        "matches": page,
        "total": total,
        "truncated": total > page.len() || scan_truncated,
        "derivation": query.effective_mode().derivation(),
    })
}

/// Matches collected before the host applies visibility and `limit`.
pub const FIND_SCAN_CAP: usize = 200;

/// Options of `FIND_PROBE_BODY`. `deep:false` stays in the top document.
pub fn find_probe_options(
    locator: &Locator,
    cap: usize,
    deep: bool,
) -> Result<Value, CommandError> {
    let mut options = match locator.strategy()? {
        LocatorStrategy::Role { role, name, exact } => {
            json!({"kind": "role", "role": role.trim(), "name": name, "exact": exact})
        }
        // Spec 025: any element with a non-empty role and this name.
        LocatorStrategy::Name { name, exact } => {
            json!({"kind": "role", "role": null, "name": name, "exact": exact})
        }
        LocatorStrategy::Text { text, exact } => {
            json!({"kind": "text", "text": text, "exact": exact})
        }
        LocatorStrategy::Selector(selector) => json!({"kind": "selector", "selector": selector}),
        LocatorStrategy::Ref { .. } => {
            return Err(CommandError::invalid_argument(
                "find locator does not take ref",
            ));
        }
    };
    options["cap"] = json!(cap);
    options["deep"] = json!(deep);
    Ok(options)
}

/// The matches, whether the scan was cut and the revision of the page.
pub fn parse_find_probe(value: &Value) -> Result<(Vec<FindMatch>, bool, u64), CommandError> {
    let matches = serde_json::from_value(value["matches"].clone())
        .map_err(|error| CommandError::probe_failed(format!("invalid find matches: {error}")))?;
    Ok((
        matches,
        value["scanTruncated"].as_bool().unwrap_or(false),
        value["revision"].as_u64().unwrap_or(0),
    ))
}

/// Spec 041 R3: candidates listed by `ELEMENT_NOT_FOUND`/`AMBIGUOUS_ELEMENT` and by
/// `find`'s `near` (same cap as the Gherkin runner).
pub const MAX_LOCATOR_CANDIDATES: usize = 5;

/// Spec 041 R3: the relaxed form of an exact-name locator (`role`+`name`, `name` alone or
/// `text` with `exact:true`): same strategy, `exact:false` (case-insensitive substring of
/// the normalized name). `None` when the locator already matches by substring or has no
/// name/text. Used only to list near candidates; matching itself stays exact by default.
pub fn near_locator(locator: &Locator) -> Option<Locator> {
    match locator.strategy().ok()? {
        LocatorStrategy::Role {
            name: Some(_),
            exact: true,
            ..
        }
        | LocatorStrategy::Name { exact: true, .. }
        | LocatorStrategy::Text { exact: true, .. } => Some(Locator {
            exact: Some(false),
            ..locator.clone()
        }),
        _ => None,
    }
}

/// Spec 041 R3: candidate list (`ref`, `role`, `name`) of an error or of `find` `near`.
pub fn locator_candidates(matches: &[FindMatch]) -> Value {
    Value::Array(
        matches
            .iter()
            .take(MAX_LOCATOR_CANDIDATES)
            .map(|found| {
                json!({
                    "ref": found.reference,
                    "role": found.role,
                    "name": found.name.chars().take(FIND_NAME_CHARS).collect::<String>(),
                })
            })
            .collect(),
    )
}

/// Spec 041 R3: the one element a pointer action targets through a locator. Hidden matches
/// are ignored; none left → `ELEMENT_NOT_FOUND`, several → `AMBIGUOUS_ELEMENT` with the
/// candidates (the same codes as the Gherkin element steps).
pub fn choose_locator_target(
    matches: Vec<FindMatch>,
    locator: &Locator,
) -> Result<FindMatch, CommandError> {
    let mut visible: Vec<FindMatch> = matches.into_iter().filter(|found| found.visible).collect();
    match visible.len() {
        1 => Ok(visible.remove(0)),
        0 => Err(CommandError::new(
            "ELEMENT_NOT_FOUND",
            format!("no visible element matches {}", locator.describe()),
        )),
        total => Err(CommandError::new(
            "AMBIGUOUS_ELEMENT",
            format!(
                "{} matched {total} visible elements; narrow the locator or use a ref",
                locator.describe()
            ),
        )
        .with_details(json!({"candidates": locator_candidates(&visible), "total": total}))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query(value: Value) -> Result<FindElementsQuery, String> {
        serde_json::from_value(value).map_err(|error| error.to_string())
    }

    fn hit(reference: &str, role: &str, name: &str, visible: bool) -> FindMatch {
        FindMatch {
            reference: reference.into(),
            role: role.into(),
            name: name.into(),
            rect: SnapshotRect {
                x: 0,
                y: 0,
                width: 10,
                height: 10,
            },
            visible,
            in_viewport: visible,
            states: None,
            frame: None,
        }
    }

    fn loc(value: Value) -> Locator {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn s041_r3_near_locator_relaxes_only_exact_names() {
        let near = near_locator(&loc(json!({"role":"button","name":"Create new universe"})))
            .expect("exact role+name relaxes");
        assert_eq!(
            near.strategy().unwrap(),
            LocatorStrategy::Role {
                role: "button",
                name: Some("Create new universe"),
                exact: false
            }
        );
        let near = near_locator(&loc(json!({"name":"Guardar"}))).unwrap();
        assert!(matches!(
            near.strategy().unwrap(),
            LocatorStrategy::Name { exact: false, .. }
        ));
        let near = near_locator(&loc(json!({"text":"Total","exact":true}))).unwrap();
        assert!(matches!(
            near.strategy().unwrap(),
            LocatorStrategy::Text { exact: false, .. }
        ));
        for already in [
            json!({"role":"button"}),
            json!({"role":"button","name":"x","exact":false}),
            json!({"text":"Total"}),
            json!({"selector":"button"}),
            json!({"ref":"r1"}),
        ] {
            assert!(near_locator(&loc(already.clone())).is_none(), "{already}");
        }
        // "add Create new universe": the mat-icon ligature is part of the accessible name.
        assert!(name_matches(
            "add Create new universe",
            "Create new universe",
            false
        ));
        assert!(!name_matches(
            "add Create new universe",
            "Create new universe",
            true
        ));
    }

    #[test]
    fn s041_r3_pointer_locator_picks_one_visible_match() {
        let locator = loc(json!({"role":"button","name":"Guardar"}));
        let one = choose_locator_target(
            vec![
                hit("r1", "button", "Guardar", false),
                hit("r2", "button", "Guardar", true),
            ],
            &locator,
        )
        .unwrap();
        assert_eq!(one.reference, "r2", "hidden matches are ignored");
        let none = choose_locator_target(vec![hit("r1", "button", "Guardar", false)], &locator)
            .unwrap_err();
        assert_eq!(none.code, "ELEMENT_NOT_FOUND");
        assert!(
            none.message.contains("{role:button,name:Guardar}"),
            "{}",
            none.message
        );
        let many = choose_locator_target(
            (1..=7)
                .map(|n| hit(&format!("r{n}"), "button", "Guardar", true))
                .collect(),
            &locator,
        )
        .unwrap_err();
        assert_eq!(many.code, "AMBIGUOUS_ELEMENT");
        assert!(many.message.contains("7"), "{}", many.message);
        let details = many.details.unwrap();
        assert_eq!(
            details["candidates"].as_array().unwrap().len(),
            MAX_LOCATOR_CANDIDATES
        );
        assert_eq!(details["candidates"][0]["ref"], "r1");
        assert_eq!(details["candidates"][0]["role"], "button");
        assert_eq!(details["candidates"][0]["name"], "Guardar");
        assert_eq!(details["total"], 7);
        let long = locator_candidates(&[hit("r9", "link", &"n".repeat(200), true)]);
        assert_eq!(
            long[0]["name"].as_str().unwrap().chars().count(),
            FIND_NAME_CHARS
        );
    }

    #[test]
    fn s024_r9_find_validation_limit_and_exact_default() {
        let q =
            query(json!({"space": "s", "locator": {"role": "button", "name": "Entrar"}})).unwrap();
        assert_eq!(q.limit, DEFAULT_FIND_LIMIT);
        assert_eq!(q.mode, SnapshotMode::Dom);
        q.validate().unwrap();
        assert_eq!(
            q.locator.strategy().unwrap(),
            LocatorStrategy::Role {
                role: "button",
                name: Some("Entrar"),
                exact: true
            }
        );
        let q = query(json!({"locator": {"text": "Total"}})).unwrap();
        assert_eq!(
            q.locator.strategy().unwrap(),
            LocatorStrategy::Text {
                text: "Total",
                exact: false
            }
        );
        let q = query(
            json!({"locator": {"role": "link", "name": "Ayuda", "exact": false}, "mode": "ax"}),
        )
        .unwrap();
        assert!(matches!(
            q.locator.strategy().unwrap(),
            LocatorStrategy::Role { exact: false, .. }
        ));
        assert_eq!(q.effective_mode(), SnapshotMode::Ax);
        let q = query(json!({"locator": {"selector": "form#login input"}, "mode": "ax"})).unwrap();
        assert_eq!(
            q.effective_mode(),
            SnapshotMode::Dom,
            "selectors run the DOM probe"
        );
        for limit in [0, 51] {
            let q = query(json!({"locator": {"text": "x"}, "limit": limit})).unwrap();
            assert_eq!(
                q.validate().unwrap_err().code,
                "INVALID_ARGUMENT",
                "{limit}"
            );
        }
        for (locator, why) in [
            (json!({}), "empty"),
            (json!({"role": "button", "text": "x"}), "two kinds"),
            (json!({"name": "Entrar", "text": "x"}), "name and text"),
            (json!({"selector": "a", "exact": true}), "exact on selector"),
            (
                json!({"role": "button", "exact": true}),
                "exact without name",
            ),
            (json!({"text": "  "}), "blank"),
            (json!({"role": "x".repeat(2_001)}), "too long"),
        ] {
            let q = query(json!({"locator": locator})).unwrap();
            assert_eq!(q.validate().unwrap_err().code, "INVALID_ARGUMENT", "{why}");
        }
        // Spec 025: `name` alone = any element with a non-empty role.
        query(json!({"locator": {"name": "Entrar"}}))
            .unwrap()
            .validate()
            .unwrap();
        let with_ref = query(json!({"locator": {"ref": "r1"}})).unwrap();
        let error = with_ref.validate().unwrap_err();
        assert_eq!(error.code, "INVALID_ARGUMENT", "find has no ref locator");
        assert!(error.message.contains("ref"), "{}", error.message);
        let wide = query(json!({"locator": {"text": "é".repeat(1_500)}})).unwrap();
        wide.validate().expect("limits count characters, not bytes");
        assert!(query(json!({"locator": {"text": "x"}, "extra": 1})).is_err());
    }

    #[test]
    fn s024_r9_find_result_hides_invisible_cuts_names_and_limits() {
        let found = |reference: &str, name: &str, visible: bool| FindMatch {
            reference: reference.into(),
            role: "button".into(),
            name: name.into(),
            rect: SnapshotRect {
                x: 0,
                y: 0,
                width: 10,
                height: 10,
            },
            visible,
            in_viewport: visible,
            states: None,
            frame: None,
        };
        let matches = vec![
            found("r1", &"a".repeat(120), true),
            found("r2", "hidden", false),
            found("r3", "b", true),
            found("r4", "c", true),
        ];
        let mut q = query(json!({"locator": {"role": "button"}, "limit": 2})).unwrap();
        let result = build_find_result(matches.clone(), &q, false);
        assert_eq!(result["total"], 3);
        assert_eq!(result["truncated"], true);
        assert_eq!(result["matches"].as_array().unwrap().len(), 2);
        assert_eq!(
            result["matches"][0]["name"]
                .as_str()
                .unwrap()
                .chars()
                .count(),
            FIND_NAME_CHARS
        );
        assert_eq!(result["matches"][1]["ref"], "r3");
        assert_eq!(result["derivation"], "dom-js");
        q.include_hidden = true;
        q.limit = 10;
        let result = build_find_result(matches, &q, false);
        assert_eq!(result["total"], 4);
        assert_eq!(result["truncated"], false);
        assert!(result["matches"][0].get("states").is_none());
    }
}

#[cfg(test)]
mod s024_command_tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn s024_r10_find_is_a_read_without_lease() {
        let command: Command = serde_json::from_value(json!({
            "method": "find",
            "params": {"space": "s", "locator": {"role": "button", "name": "Entrar"}}
        }))
        .unwrap();
        command.validate().unwrap();
        assert!(!command.requires_lease());
        assert_eq!(content_command_space(&command), Some("s"));
        let with_as: Command = serde_json::from_value(json!({
            "method": "find",
            "params": {"space": "s", "locator": {"text": "x"}, "as": "v"}
        }))
        .unwrap();
        assert_eq!(with_as.validate().unwrap_err().code, "INVALID_ARGUMENT");
        assert!(!evidence_op_has_effects("find"));
    }

    #[test]
    fn s024_r13_plan_find_and_snapshot_steps() {
        let step: PlanStep = serde_json::from_value(json!({
            "op": "find", "locator": {"role": "button", "name": "${label}"}, "as": "hit"
        }))
        .unwrap();
        step.validate().unwrap();
        assert_eq!(step.op_name(), "find");
        assert_eq!(step.as_var(), Some("hit"));
        let variables = BTreeMap::from([("label".to_string(), "Entrar".to_string())]);
        let Command::Find(query) = step
            .interpolate(&variables)
            .unwrap()
            .to_command("s1", None, 1_000)
            .unwrap()
        else {
            panic!("find command");
        };
        assert_eq!(query.space, "s1");
        assert_eq!(query.locator.name.as_deref(), Some("Entrar"));
        assert_eq!(query.as_var, None);
        let spaced: PlanStep = serde_json::from_value(json!({
            "op": "find", "space": "s", "locator": {"text": "x"}
        }))
        .unwrap();
        assert_eq!(spaced.validate().unwrap_err().code, "INVALID_ARGUMENT");

        let step: PlanStep = serde_json::from_value(json!({
            "op": "snapshot", "mode": "ax", "interactiveOnly": true, "scopeRef": "${form}",
            "delta": true, "since": "3:4", "crossOriginFrames": true, "valueMaxChars": 50
        }))
        .unwrap();
        step.validate().unwrap();
        let variables = BTreeMap::from([("form".to_string(), "r12".to_string())]);
        let command = step
            .interpolate(&variables)
            .unwrap()
            .to_command("s1", None, 1_000)
            .unwrap();
        let query = command.snapshot_query().unwrap();
        assert_eq!(query.mode, SnapshotMode::Ax);
        assert!(query.interactive_only && query.delta && query.cross_origin_frames);
        assert_eq!(query.scope_ref.as_deref(), Some("r12"));
        assert_eq!(query.since.as_deref(), Some("3:4"));
        assert_eq!(query.value_max_chars, 50);
        let bad: PlanStep = serde_json::from_value(json!({
            "op": "snapshot", "scope": "main", "scopeRef": "r1"
        }))
        .unwrap();
        assert_eq!(bad.validate().unwrap_err().code, "INVALID_ARGUMENT");
    }
}

#[cfg(test)]
mod s041_pointer_tests {
    use super::*;
    use std::collections::BTreeMap;

    fn command(method: &str, params: Value) -> Result<Command, CommandError> {
        let command: Command = serde_json::from_value(json!({"method": method, "params": params}))
            .map_err(|error| CommandError::invalid_argument(error.to_string()))?;
        command.validate()?;
        Ok(command)
    }

    #[test]
    fn s041_r3_click_hover_scroll_to_and_drag_take_a_locator() {
        command(
            "hover",
            json!({"space":"s","locator":{"selector":"button.new-item"}}),
        )
        .expect("hover by selector");
        command(
            "click",
            json!({"space":"s","locator":{"role":"button","name":"Create new universe","exact":false}}),
        )
        .expect("click by role+name");
        command("scrollTo", json!({"space":"s","locator":{"text":"Pie"}})).expect("scrollTo");
        command(
            "drag",
            json!({"space":"s","from":{"locator":{"selector":"#a"}},"to":{"ref":"r2"}}),
        )
        .expect("drag endpoint by locator");
        for (method, params, why) in [
            (
                "hover",
                json!({"space":"s","locator":{"selector":"b"},"ref":"r1"}),
                "ref too",
            ),
            (
                "click",
                json!({"space":"s","locator":{"selector":"b"},"x":1,"y":2}),
                "x/y too",
            ),
            (
                "click",
                json!({"space":"s","locator":{"ref":"r1"}}),
                "ref inside locator",
            ),
            (
                "hover",
                json!({"space":"s","locator":{"selector":"b"},"revision":3}),
                "revision",
            ),
            ("hover", json!({"space":"s","locator":{}}), "empty locator"),
            (
                "scrollTo",
                json!({"space":"s","locator":{"text":"x"},"edge":"top"}),
                "edge",
            ),
            (
                "drag",
                json!({"space":"s","from":{"locator":{"text":"a"},"x":1,"y":1},"to":{"ref":"r2"}}),
                "drag point with two targets",
            ),
        ] {
            let error = command(method, params).unwrap_err();
            assert_eq!(error.code, "INVALID_ARGUMENT", "{why}: {}", error.message);
        }
        let swipe = command(
            "touch",
            json!({"space":"s","gesture":{"kind":"swipe","from":{"locator":{"text":"a"}},"to":{"x":1,"y":1}}}),
        )
        .unwrap_err();
        assert!(swipe.message.contains("locator"), "{}", swipe.message);
    }

    #[test]
    fn s041_r3_act_and_plan_steps_carry_the_locator() {
        command(
            "act",
            json!({"space":"s","action":{"kind":"click","locator":{"role":"button","name":"OK"}}}),
        )
        .expect("act click by locator");
        let step: PlanStep = serde_json::from_value(json!({
            "op":"hover","locator":{"role":"button","name":"${label}"}
        }))
        .unwrap();
        step.validate().expect("placeholders validate");
        let variables = BTreeMap::from([("label".to_string(), "Nuevo".to_string())]);
        let Command::Hover { locator, .. } = step
            .interpolate(&variables)
            .unwrap()
            .to_command("s1", None, 1_000)
            .unwrap()
        else {
            panic!("hover command")
        };
        assert_eq!(locator.unwrap().name.as_deref(), Some("Nuevo"));
        for op in ["click", "scrollTo"] {
            let step: PlanStep =
                serde_json::from_value(json!({"op": op, "locator":{"selector":"#x"}})).unwrap();
            step.validate().unwrap();
        }
        let drag: PlanStep = serde_json::from_value(json!({
            "op":"drag","from":{"locator":{"text":"${a}"}},"to":{"x":5,"y":5}
        }))
        .unwrap();
        drag.validate().unwrap();
    }
}
