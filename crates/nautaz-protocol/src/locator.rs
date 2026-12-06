//! Spec 023: the shared element locator (`ref`, `role`+`name`, `text`, `selector`).
//!
//! Pure validation and description only; the page probe resolves it. Spec 024 (`find`,
//! which rejects `ref`) and spec 025 (Gherkin) use this same type: one locator, one
//! normalization (`normalize_text`) and one name/text matching rule (`name_matches`).

use super::*;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Longest `name`/`text`/`selector`/`role` accepted in a locator.
pub const MAX_LOCATOR_TEXT_CHARS: usize = 2_000;

/// One way to find elements. Exactly one strategy: `ref` (optionally strict with
/// `revision`), `role` (optionally with `name`, exact by default), `name` alone (any
/// element with a non-empty role, spec 025), `text` or `selector`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Locator {
    #[serde(rename = "ref", default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// `role`+`name` (default `true`) or `text` (default `false`): `true` = whole
    /// normalized string, case-sensitive; `false` = case-insensitive substring
    /// ([`name_matches`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exact: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selector: Option<String>,
}

/// The validated strategy of a [`Locator`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocatorStrategy<'a> {
    Ref {
        reference: &'a str,
        revision: Option<u64>,
    },
    Role {
        role: &'a str,
        name: Option<&'a str>,
        exact: bool,
    },
    /// Spec 025: an accessible name with any (non-empty) role.
    Name {
        name: &'a str,
        exact: bool,
    },
    Text {
        text: &'a str,
        exact: bool,
    },
    Selector(&'a str),
}

fn check_len(field: &str, value: &str) -> Result<(), CommandError> {
    if value.trim().is_empty() {
        return Err(CommandError::invalid_argument(format!(
            "locator {field} must not be empty"
        )));
    }
    if value.chars().count() > MAX_LOCATOR_TEXT_CHARS {
        return Err(CommandError::invalid_argument(format!(
            "locator {field} exceeds {MAX_LOCATOR_TEXT_CHARS} characters"
        )));
    }
    Ok(())
}

impl Locator {
    pub fn strategy(&self) -> Result<LocatorStrategy<'_>, CommandError> {
        let chosen = [
            self.reference.is_some(),
            self.role.is_some() || self.name.is_some(),
            self.text.is_some(),
            self.selector.is_some(),
        ]
        .iter()
        .filter(|set| **set)
        .count();
        if chosen != 1 {
            return Err(CommandError::invalid_argument(
                "locator needs exactly one of ref, role (with optional name), name, text or selector",
            ));
        }
        if self.exact.is_some() && self.name.is_none() && self.text.is_none() {
            return Err(CommandError::invalid_argument(
                "locator exact applies to role+name or text",
            ));
        }
        if self.revision.is_some() && self.reference.is_none() {
            return Err(CommandError::invalid_argument(
                "locator revision requires ref",
            ));
        }
        if let Some(reference) = &self.reference {
            return Ok(LocatorStrategy::Ref {
                reference,
                revision: self.revision,
            });
        }
        if let Some(role) = &self.role {
            return Ok(LocatorStrategy::Role {
                role,
                name: self.name.as_deref(),
                exact: self.exact.unwrap_or(true),
            });
        }
        if let Some(name) = &self.name {
            return Ok(LocatorStrategy::Name {
                name,
                exact: self.exact.unwrap_or(true),
            });
        }
        if let Some(text) = &self.text {
            return Ok(LocatorStrategy::Text {
                text,
                exact: self.exact.unwrap_or(false),
            });
        }
        Ok(LocatorStrategy::Selector(
            self.selector.as_deref().unwrap_or_default(),
        ))
    }

    pub fn validate(&self) -> Result<(), CommandError> {
        match self.strategy()? {
            LocatorStrategy::Ref { reference, .. } => validate_reference(reference),
            LocatorStrategy::Role { role, name, .. } => {
                check_len("role", role)?;
                name.map_or(Ok(()), |name| check_len("name", name))
            }
            LocatorStrategy::Name { name, .. } => check_len("name", name),
            LocatorStrategy::Text { text, .. } => check_len("text", text),
            LocatorStrategy::Selector(selector) => check_len("selector", selector),
        }
    }

    /// Stable human description for messages: `{role:button,name:Send}`, `{ref:r3}`.
    pub fn describe(&self) -> String {
        let cut = |value: &str| -> String {
            let value = normalize_text(value);
            if value.chars().count() > 80 {
                format!("{}…", value.chars().take(80).collect::<String>())
            } else {
                value
            }
        };
        match self.strategy() {
            Ok(LocatorStrategy::Ref { reference, .. }) => format!("{{ref:{reference}}}"),
            Ok(LocatorStrategy::Role { role, name, exact }) => match name {
                Some(name) if exact => format!("{{role:{role},name:{}}}", cut(name)),
                Some(name) => format!("{{role:{role},name~{}}}", cut(name)),
                None => format!("{{role:{role}}}"),
            },
            Ok(LocatorStrategy::Name { name, exact: true }) => format!("{{name:{}}}", cut(name)),
            Ok(LocatorStrategy::Name { name, exact: false }) => format!("{{name~{}}}", cut(name)),
            Ok(LocatorStrategy::Text { text, exact: false }) => format!("{{text:{}}}", cut(text)),
            Ok(LocatorStrategy::Text { text, exact: true }) => format!("{{text={}}}", cut(text)),
            Ok(LocatorStrategy::Selector(selector)) => format!("{{selector:{}}}", cut(selector)),
            Err(_) => "{invalid locator}".to_string(),
        }
    }

    /// Options handed to the page probe (strings travel as one JSON literal). The ref of a
    /// `ref` locator is resolved host-side first, so only its page-local part is sent.
    pub fn probe_options(&self) -> Value {
        match self.strategy() {
            Ok(LocatorStrategy::Ref { .. }) => json!({"strategy": "ref"}),
            Ok(LocatorStrategy::Role { role, name, exact }) => {
                json!({"strategy": "role", "role": role.trim(), "name": name.map(normalize_text), "exact": exact})
            }
            Ok(LocatorStrategy::Name { name, exact }) => {
                json!({"strategy": "name", "name": normalize_text(name), "exact": exact})
            }
            Ok(LocatorStrategy::Text { text, exact }) => {
                json!({"strategy": "text", "text": normalize_text(text), "exact": exact})
            }
            Ok(LocatorStrategy::Selector(selector)) => {
                json!({"strategy": "selector", "selector": selector})
            }
            Err(_) => Value::Null,
        }
    }

    /// Plan placeholders: a `${name}` value is replaced by a neutral valid value so the step
    /// validates before run time.
    pub fn neutralized(&self) -> Self {
        let neutral = |value: &Option<String>, with: &str| {
            value.as_ref().map(|value| {
                if value.contains("${") {
                    with.to_string()
                } else {
                    value.clone()
                }
            })
        };
        Self {
            reference: neutral(&self.reference, "r1"),
            role: neutral(&self.role, "button"),
            name: neutral(&self.name, "name"),
            text: neutral(&self.text, "text"),
            selector: neutral(&self.selector, "body"),
            ..self.clone()
        }
    }

    pub fn interpolate(
        &self,
        variables: &std::collections::BTreeMap<String, String>,
    ) -> Result<Self, CommandError> {
        let optional = |value: &Option<String>| match value {
            Some(value) => interpolate(value, variables).map(Some),
            None => Ok(None),
        };
        Ok(Self {
            reference: optional(&self.reference)?,
            role: optional(&self.role)?,
            name: optional(&self.name)?,
            text: optional(&self.text)?,
            selector: optional(&self.selector)?,
            ..self.clone()
        })
    }
}

/// Collapse every run of whitespace (NBSP and other Unicode spaces included) to one ASCII
/// space and trim: the comparison form of visible text and accessible names.
pub fn normalize_text(input: &str) -> String {
    input.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The one matching rule of locator names and texts (DOM probes mirror it in JS):
/// `exact` = equal after [`normalize_text`] (case-sensitive); otherwise a case-insensitive
/// substring of the normalized candidate.
pub fn name_matches(candidate: &str, wanted: &str, exact: bool) -> bool {
    let candidate = normalize_text(candidate);
    let wanted = normalize_text(wanted);
    if exact {
        candidate == wanted
    } else {
        candidate.to_lowercase().contains(&wanted.to_lowercase())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn locator(value: Value) -> Result<Locator, CommandError> {
        let locator: Locator = serde_json::from_value(value)
            .map_err(|error| CommandError::invalid_argument(error.to_string()))?;
        locator.validate()?;
        Ok(locator)
    }

    #[test]
    fn s023_r1_locator_requires_exactly_one_strategy() {
        for good in [
            json!({"ref":"r12"}),
            json!({"ref":"f2:r9","revision":3}),
            json!({"role":"button"}),
            json!({"role":"button","name":"Enviar"}),
            json!({"role":"button","name":"envi","exact":false}),
            json!({"text":"Pedido confirmado"}),
            json!({"selector":"#total"}),
        ] {
            assert!(locator(good.clone()).is_ok(), "{good}");
        }
        for bad in [
            json!({}),
            json!({"ref":"r1","selector":"#a"}),
            json!({"role":"button","text":"x"}),
            json!({"role":"button","exact":false}),
            json!({"selector":"#a","revision":2}),
            json!({"ref":"12"}),
            json!({"selector":"   "}),
            json!({"text":"x".repeat(2_001)}),
            json!({"selector":"#a","extra":1}),
        ] {
            assert!(locator(bad.clone()).is_err(), "{bad}");
        }
    }

    #[test]
    fn s023_normalize_text_collapses_whitespace_and_nbsp() {
        assert_eq!(
            normalize_text("  Total:\u{a0}\u{a0}42\n\t€ "),
            "Total: 42 €"
        );
        assert_eq!(normalize_text("\u{2003}a\u{202f}b"), "a b");
        assert_eq!(normalize_text(""), "");
    }

    #[test]
    fn s023_locator_describe_and_probe_options_are_stable() {
        let role = locator(json!({"role":"textbox","name":" Ciudad  natal "})).unwrap();
        assert_eq!(role.describe(), "{role:textbox,name:Ciudad natal}");
        assert_eq!(
            role.probe_options(),
            json!({"strategy":"role","role":"textbox","name":"Ciudad natal","exact":true})
        );
        let loose = locator(json!({"role":"button","name":"env","exact":false})).unwrap();
        assert_eq!(loose.describe(), "{role:button,name~env}");
        assert_eq!(locator(json!({"ref":"r3"})).unwrap().describe(), "{ref:r3}");
        assert_eq!(
            locator(json!({"selector":"#a"})).unwrap().probe_options(),
            json!({"strategy":"selector","selector":"#a"})
        );
    }

    #[test]
    fn s025_locator_unified_text_exact_default_and_probe_options() {
        let loose = locator(json!({"text":"Total"})).unwrap();
        assert_eq!(
            loose.strategy().unwrap(),
            LocatorStrategy::Text {
                text: "Total",
                exact: false
            }
        );
        assert_eq!(
            loose.probe_options(),
            json!({"strategy":"text","text":"Total","exact":false})
        );
        assert_eq!(loose.describe(), "{text:Total}");
        let exact = locator(json!({"text":" Total  42 ","exact":true})).unwrap();
        assert_eq!(
            exact.probe_options(),
            json!({"strategy":"text","text":"Total 42","exact":true})
        );
        assert_eq!(exact.describe(), "{text=Total 42}");
        for bad in [
            json!({"selector":"#a","exact":true}),
            json!({"ref":"r1","exact":false}),
        ] {
            assert!(locator(bad.clone()).is_err(), "{bad}");
        }
    }

    #[test]
    fn s025_locator_limits_count_characters_not_bytes() {
        assert!(locator(json!({"text":"é".repeat(MAX_LOCATOR_TEXT_CHARS)})).is_ok());
        assert!(
            locator(json!({"role":"button","name":"é".repeat(MAX_LOCATOR_TEXT_CHARS + 1)}))
                .is_err()
        );
    }

    #[test]
    fn s025_one_name_matching_rule_exact_and_contains() {
        assert!(name_matches("  Entrar ", "Entrar", true));
        assert!(name_matches("Iniciar\n  sesión", "Iniciar sesión", true));
        assert!(!name_matches("Entrar ahora", "Entrar", true));
        assert!(
            !name_matches("entrar", "Entrar", true),
            "exact is case-sensitive"
        );
        assert!(name_matches("Entrar ahora", "entrar", false));
        assert!(name_matches("Pedir\u{a0}AYUDA", "pedir ayuda", false));
        assert!(!name_matches("Salir", "entrar", false));
    }

    #[test]
    fn s025_d6_name_without_role_matches_any_role() {
        let any = locator(json!({"name":" Enviar  ya "})).unwrap();
        assert_eq!(
            any.strategy().unwrap(),
            LocatorStrategy::Name {
                name: " Enviar  ya ",
                exact: true
            }
        );
        assert_eq!(any.describe(), "{name:Enviar ya}");
        assert_eq!(
            any.probe_options(),
            json!({"strategy":"name","name":"Enviar ya","exact":true})
        );
        let loose = locator(json!({"name":"env","exact":false})).unwrap();
        assert_eq!(loose.describe(), "{name~env}");
        for bad in [
            json!({"name":"a","text":"b"}),
            json!({"name":"a","selector":"#b"}),
            json!({"name":"a","ref":"r1"}),
            json!({"name":"  "}),
        ] {
            assert!(locator(bad.clone()).is_err(), "{bad}");
        }
    }
}
