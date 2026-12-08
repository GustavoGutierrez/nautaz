//! Spec 042 C02: what applying or reverting the `nautaz` entry would do.
//!
//! Pure decisions over three facts: the entry in the client config now, the entry Nautaz
//! wants, and the entry Nautaz recorded when it last wrote this target (the ledger).

use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplyPlan {
    /// No `nautaz` entry yet.
    Create,
    /// Nautaz's own entry (matches the ledger), out of date.
    Update,
    /// Already the desired entry: nothing to write (idempotent second run).
    Unchanged,
    /// An entry named `nautaz` that Nautaz did not write: kept untouched.
    Conflict,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RevertPlan {
    /// The entry is exactly the one Nautaz wrote.
    Remove,
    /// No `nautaz` entry.
    NothingToRevert,
    /// The entry is not (or no longer) the one Nautaz wrote: kept untouched.
    RevertConflict,
}

impl ApplyPlan {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Create => "create",
            Self::Update => "update",
            Self::Unchanged => "unchanged",
            Self::Conflict => "conflict",
        }
    }
}

impl RevertPlan {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Remove => "remove",
            Self::NothingToRevert => "nothing-to-revert",
            Self::RevertConflict => "revert-conflict",
        }
    }
}

/// Comparable form of an entry: `type:"stdio"` is the default, a missing `args` is `[]`
/// and an empty `env` is no `env`. Every other field is kept and compared.
pub fn normalize(entry: &Value) -> Value {
    let Some(object) = entry.as_object() else {
        return entry.clone();
    };
    let mut object = object.clone();
    if object.get("type").and_then(Value::as_str) == Some("stdio") {
        object.remove("type");
    }
    if object
        .get("env")
        .is_some_and(|env| env.is_null() || env.as_object().is_some_and(|env| env.is_empty()))
    {
        object.remove("env");
    }
    object
        .entry("args")
        .or_insert_with(|| Value::Array(Vec::new()));
    Value::Object(object)
}

/// Same server definition after [`normalize`].
pub fn same_entry(a: &Value, b: &Value) -> bool {
    normalize(a) == normalize(b)
}

pub fn plan_apply(current: Option<&Value>, desired: &Value, ledger: Option<&Value>) -> ApplyPlan {
    match current {
        None => ApplyPlan::Create,
        Some(current) if same_entry(current, desired) => ApplyPlan::Unchanged,
        Some(current) if ledger.is_some_and(|written| same_entry(current, written)) => {
            ApplyPlan::Update
        }
        Some(_) => ApplyPlan::Conflict,
    }
}

pub fn plan_revert(current: Option<&Value>, ledger: Option<&Value>) -> RevertPlan {
    match (current, ledger) {
        (None, _) => RevertPlan::NothingToRevert,
        (Some(current), Some(written)) if same_entry(current, written) => RevertPlan::Remove,
        (Some(_), _) => RevertPlan::RevertConflict,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn desired() -> Value {
        json!({"command": "/usr/bin/nautaz", "args": ["mcp"]})
    }

    #[test]
    fn s042_c02_absent_entry_is_created() {
        assert_eq!(plan_apply(None, &desired(), None), ApplyPlan::Create);
        // A ledger record whose entry the user removed: created again.
        assert_eq!(
            plan_apply(None, &desired(), Some(&desired())),
            ApplyPlan::Create
        );
    }

    #[test]
    fn s042_c02_second_apply_is_unchanged() {
        assert_eq!(
            plan_apply(Some(&desired()), &desired(), Some(&desired())),
            ApplyPlan::Unchanged
        );
        // Same definition written by the user: nothing to do either.
        assert_eq!(
            plan_apply(Some(&desired()), &desired(), None),
            ApplyPlan::Unchanged
        );
        // Equivalent spellings: `type:"stdio"`, empty env.
        let spelled =
            json!({"type": "stdio", "command": "/usr/bin/nautaz", "args": ["mcp"], "env": {}});
        assert_eq!(
            plan_apply(Some(&spelled), &desired(), None),
            ApplyPlan::Unchanged
        );
    }

    #[test]
    fn s042_c02_own_stale_entry_is_updated() {
        let old = json!({"command": "/old/nautaz", "args": ["mcp"]});
        assert_eq!(
            plan_apply(Some(&old), &desired(), Some(&old)),
            ApplyPlan::Update
        );
    }

    #[test]
    fn s042_c02_foreign_entry_named_nautaz_is_a_conflict() {
        let foreign = json!({"command": "npx", "args": ["some-other-nautaz"]});
        assert_eq!(
            plan_apply(Some(&foreign), &desired(), None),
            ApplyPlan::Conflict
        );
        // Ours once, then edited by the user: no longer ours.
        let old = json!({"command": "/old/nautaz", "args": ["mcp"]});
        assert_eq!(
            plan_apply(Some(&foreign), &desired(), Some(&old)),
            ApplyPlan::Conflict
        );
        let extra = json!({"command": "/old/nautaz", "args": ["mcp"], "disabled": true});
        assert_eq!(
            plan_apply(Some(&extra), &desired(), Some(&old)),
            ApplyPlan::Conflict
        );
    }

    #[test]
    fn s042_c02_revert_only_removes_the_recorded_entry() {
        assert_eq!(
            plan_revert(Some(&desired()), Some(&desired())),
            RevertPlan::Remove
        );
        assert_eq!(
            plan_revert(None, Some(&desired())),
            RevertPlan::NothingToRevert
        );
        assert_eq!(plan_revert(None, None), RevertPlan::NothingToRevert);
        // Not written by Nautaz (no record), or changed since.
        assert_eq!(
            plan_revert(Some(&desired()), None),
            RevertPlan::RevertConflict
        );
        let changed = json!({"command": "/usr/bin/nautaz", "args": ["mcp", "--socket", "/x"]});
        assert_eq!(
            plan_revert(Some(&changed), Some(&desired())),
            RevertPlan::RevertConflict
        );
    }

    #[test]
    fn s042_c02_normalize_keeps_unknown_fields() {
        assert_eq!(
            normalize(&json!({"type": "stdio", "command": "c", "env": {}, "x": 1})),
            json!({"command": "c", "args": [], "x": 1})
        );
        assert_eq!(
            normalize(&json!({"type": "http", "url": "u"})),
            json!({"type": "http", "url": "u", "args": []})
        );
        assert!(!same_entry(
            &json!({"command": "c", "env": {"A": "1"}}),
            &json!({"command": "c"})
        ));
    }
}
