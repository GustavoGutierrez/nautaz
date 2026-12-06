//! Spec 024: `find` — the refs of the elements a locator matches, without a full snapshot.
//!
//! The locator is a minimal, separate form of the spec 023 `Locator` (role + accessible
//! name, text or selector; no ref: `find` exists to produce refs). When both specs land
//! together, `FindLocator` folds into the shared `Locator` minus its `ref` variant.
//! Matching is pure so DOM and AX modes agree: names are compared after collapsing
//! whitespace, exactly (case-sensitive) or as a case-insensitive substring.

use super::*;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

pub const DEFAULT_FIND_LIMIT: u32 = 10;
pub const MAX_FIND_LIMIT: u32 = 50;
/// Characters of the accessible name returned per match.
pub const FIND_NAME_CHARS: usize = 80;
/// Longest role/name/text/selector accepted in a locator.
pub const MAX_FIND_LOCATOR_BYTES: usize = 2_000;

/// What to look for: `{role, name?, exact?}`, `{text, exact?}` or `{selector}`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FindLocator {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exact: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selector: Option<String>,
}

/// A validated locator. `name` matching is exact by default; `text` is a substring by
/// default (like the accessible-name and text locators of comparable tools).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocatorKind<'a> {
    Role {
        role: &'a str,
        name: Option<&'a str>,
        exact: bool,
    },
    Text {
        text: &'a str,
        exact: bool,
    },
    Selector(&'a str),
}

impl FindLocator {
    pub fn kind(&self) -> Result<LocatorKind<'_>, CommandError> {
        let invalid = |message: &str| CommandError::invalid_argument(message);
        for (field, value) in [
            ("role", &self.role),
            ("name", &self.name),
            ("text", &self.text),
            ("selector", &self.selector),
        ] {
            if let Some(value) = value {
                if value.trim().is_empty() {
                    return Err(invalid(&format!("find locator {field} must not be empty")));
                }
                if value.len() > MAX_FIND_LOCATOR_BYTES {
                    return Err(invalid(&format!("find locator {field} is too long")));
                }
            }
        }
        let kinds = [
            self.role.is_some(),
            self.text.is_some(),
            self.selector.is_some(),
        ]
        .iter()
        .filter(|set| **set)
        .count();
        if kinds != 1 {
            return Err(invalid(
                "find locator needs exactly one of role (with optional name), text or selector",
            ));
        }
        if self.name.is_some() && self.role.is_none() {
            return Err(invalid("find locator name requires role"));
        }
        if self.exact.is_some() && self.name.is_none() && self.text.is_none() {
            return Err(invalid("find locator exact applies to name or text"));
        }
        Ok(if let Some(role) = &self.role {
            LocatorKind::Role {
                role: role.trim(),
                name: self.name.as_deref(),
                exact: self.exact.unwrap_or(true),
            }
        } else if let Some(text) = &self.text {
            LocatorKind::Text {
                text,
                exact: self.exact.unwrap_or(false),
            }
        } else {
            LocatorKind::Selector(self.selector.as_deref().unwrap_or_default())
        })
    }
}

/// `find` parameters; shared by the command (with `space`) and the plan step (with `as`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FindElementsQuery {
    #[serde(default)]
    pub space: String,
    pub locator: FindLocator,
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
        self.locator.kind().map(|_| ())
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

/// Whitespace collapsed and trimmed, as accessible names are compared.
pub fn normalize_name(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `exact`: equal after normalization (case-sensitive). Otherwise a case-insensitive
/// substring of the normalized candidate.
pub fn find_name_matches(candidate: &str, wanted: &str, exact: bool) -> bool {
    let candidate = normalize_name(candidate);
    let wanted = normalize_name(wanted);
    if exact {
        candidate == wanted
    } else {
        candidate.to_lowercase().contains(&wanted.to_lowercase())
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

#[cfg(test)]
mod tests {
    use super::*;

    fn query(value: Value) -> Result<FindElementsQuery, String> {
        serde_json::from_value(value).map_err(|error| error.to_string())
    }

    #[test]
    fn s024_r9_find_validation_limit_and_exact_default() {
        let q =
            query(json!({"space": "s", "locator": {"role": "button", "name": "Entrar"}})).unwrap();
        assert_eq!(q.limit, DEFAULT_FIND_LIMIT);
        assert_eq!(q.mode, SnapshotMode::Dom);
        q.validate().unwrap();
        assert_eq!(
            q.locator.kind().unwrap(),
            LocatorKind::Role {
                role: "button",
                name: Some("Entrar"),
                exact: true
            }
        );
        let q = query(json!({"locator": {"text": "Total"}})).unwrap();
        assert_eq!(
            q.locator.kind().unwrap(),
            LocatorKind::Text {
                text: "Total",
                exact: false
            }
        );
        let q = query(
            json!({"locator": {"role": "link", "name": "Ayuda", "exact": false}, "mode": "ax"}),
        )
        .unwrap();
        assert!(matches!(
            q.locator.kind().unwrap(),
            LocatorKind::Role { exact: false, .. }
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
            (json!({"name": "Entrar"}), "name without role"),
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
        assert!(
            query(json!({"locator": {"ref": "r1"}})).is_err(),
            "no ref locator"
        );
        assert!(query(json!({"locator": {"text": "x"}, "extra": 1})).is_err());
    }

    #[test]
    fn s024_r9_find_name_matching_exact_and_contains() {
        assert!(find_name_matches("  Entrar ", "Entrar", true));
        assert!(find_name_matches(
            "Iniciar\n  sesión",
            "Iniciar sesión",
            true
        ));
        assert!(!find_name_matches("Entrar ahora", "Entrar", true));
        assert!(
            !find_name_matches("entrar", "Entrar", true),
            "exact is case-sensitive"
        );
        assert!(find_name_matches("Entrar ahora", "entrar", false));
        assert!(find_name_matches("Pedir AYUDA", "ayuda", false));
        assert!(!find_name_matches("Salir", "entrar", false));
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
