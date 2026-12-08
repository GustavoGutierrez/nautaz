//! Spec 042-B (C05): named, persistent QA profiles.
//!
//! A QA profile is a browser data folder of its own (cookies, storage, cache) that
//! survives restarts. The person signs in once inside Nautaz, then any space created with
//! `space.create {profile}` reuses that session. Only the wire shape, the name rules and
//! the in-process claims live here; the folders and the cross-process lock are in
//! `nautaz_runtime::qa_profiles`.
//!
//! One persistent profile is open in one space at a time: a second space (in this process
//! or another Nautaz process) gets `PROFILE_BUSY`. A space without `profile` stays
//! ephemeral and never sees another space's data.

use super::*;

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const PROFILE_NAME_MAX: usize = 40;
pub const MAX_QA_PROFILES: usize = 32;
pub const PROFILE_ACTIONS: [&str; 3] = ["list", "create", "delete"];

/// `[a-z0-9][a-z0-9_-]{0,39}`: lowercase only, so two names never collide on a
/// case-insensitive file system; no dots, so never `..` or a hidden folder.
pub fn validate_qa_profile_name(name: &str) -> Result<(), CommandError> {
    let mut chars = name.chars();
    let first_ok = chars
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    let rest_ok =
        chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_'));
    if first_ok && rest_ok && name.len() <= PROFILE_NAME_MAX {
        Ok(())
    } else {
        Err(CommandError::invalid_argument(format!(
            "QA profile names are 1..={PROFILE_NAME_MAX} characters of [a-z0-9_-], starting with a letter or digit"
        )))
    }
}

/// `profiles` parameters.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfilesQuery {
    #[serde(default = "default_profiles_action")]
    pub action: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// `delete` erases the sign-in data: it needs `confirm:true`.
    #[serde(default)]
    pub confirm: bool,
}

fn default_profiles_action() -> String {
    "list".into()
}

impl ProfilesQuery {
    pub fn validate(&self) -> Result<(), CommandError> {
        match (self.action.as_str(), &self.name) {
            ("list", None) => Ok(()),
            ("list", Some(_)) => Err(CommandError::invalid_argument(
                "profiles list takes no name",
            )),
            ("create" | "delete", None) => Err(CommandError::invalid_argument(
                "name is required (a QA profile name)",
            )),
            ("create", Some(name)) => validate_qa_profile_name(name),
            ("delete", Some(name)) => {
                validate_qa_profile_name(name)?;
                if self.confirm {
                    Ok(())
                } else {
                    Err(CommandError::new(
                        "PROFILE_CONFIRM_REQUIRED",
                        format!(
                            "Deleting QA profile {name:?} erases its sign-in data; repeat with confirm:true"
                        ),
                    ))
                }
            }
            (other, _) => Err(CommandError::invalid_argument(format!(
                "profiles action {other:?} must be one of {}",
                PROFILE_ACTIONS.join(", ")
            ))),
        }
    }
}

/// Which live space holds each profile in this process.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ProfileClaims {
    holders: BTreeMap<String, String>,
}

impl ProfileClaims {
    /// Reserves `name` for `space`; `PROFILE_BUSY` if another space holds it.
    pub fn claim(&mut self, name: &str, space: &str) -> Result<(), CommandError> {
        match self.holders.get(name) {
            Some(holder) if holder != space => Err(profile_busy(name, &format!("space {holder}"))),
            _ => {
                self.holders.insert(name.to_owned(), space.to_owned());
                Ok(())
            }
        }
    }

    /// Frees the profile of `space` (closed); returns its name.
    pub fn release_space(&mut self, space: &str) -> Option<String> {
        let name = self.profile_of(space)?.to_owned();
        self.holders.remove(&name);
        Some(name)
    }

    pub fn holder(&self, name: &str) -> Option<&str> {
        self.holders.get(name).map(String::as_str)
    }

    pub fn profile_of(&self, space: &str) -> Option<&str> {
        self.holders
            .iter()
            .find(|(_, holder)| holder.as_str() == space)
            .map(|(name, _)| name.as_str())
    }

    pub fn drain(&mut self) -> Vec<(String, String)> {
        std::mem::take(&mut self.holders).into_iter().collect()
    }
}

pub fn profile_busy(name: &str, holder: &str) -> CommandError {
    CommandError::new(
        "PROFILE_BUSY",
        format!("QA profile {name:?} is already open in {holder}; close that space first"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn s042b_c05_profile_names_are_safe_and_collision_free() {
        for good in [
            "qa",
            "staging-admin",
            "user_2",
            "a",
            &"a".repeat(PROFILE_NAME_MAX),
        ] {
            assert!(validate_qa_profile_name(good).is_ok(), "{good}");
        }
        let long = "a".repeat(PROFILE_NAME_MAX + 1);
        for bad in [
            "",
            "..",
            ".",
            "Admin",
            "QA",
            "a/b",
            "a\\b",
            "a b",
            "-qa",
            "_qa",
            ".hidden",
            "qa.",
            "ñandú",
            long.as_str(),
            "a\0b",
        ] {
            assert_eq!(
                validate_qa_profile_name(bad).unwrap_err().code,
                "INVALID_ARGUMENT",
                "{bad:?}"
            );
        }
    }

    #[test]
    fn s042b_c05_profiles_query_validates_actions() {
        let check = |v: serde_json::Value| {
            serde_json::from_value::<ProfilesQuery>(v)
                .map_err(|e| CommandError::invalid_argument(e.to_string()))
                .and_then(|q| q.validate())
        };
        assert!(check(json!({})).is_ok());
        assert!(check(json!({"action":"create","name":"qa"})).is_ok());
        assert!(check(json!({"action":"delete","name":"qa","confirm":true})).is_ok());
        assert_eq!(
            check(json!({"action":"delete","name":"qa"}))
                .unwrap_err()
                .code,
            "PROFILE_CONFIRM_REQUIRED"
        );
        assert_eq!(
            check(json!({"action":"create"})).unwrap_err().code,
            "INVALID_ARGUMENT"
        );
        assert_eq!(
            check(json!({"action":"create","name":"Bad Name"}))
                .unwrap_err()
                .code,
            "INVALID_ARGUMENT"
        );
        assert_eq!(
            check(json!({"action":"list","name":"qa"}))
                .unwrap_err()
                .code,
            "INVALID_ARGUMENT"
        );
        assert_eq!(
            check(json!({"action":"rename","name":"qa"}))
                .unwrap_err()
                .code,
            "INVALID_ARGUMENT"
        );
        assert!(check(json!({"action":"list","path":"/etc"})).is_err());
    }

    #[test]
    fn s042b_c05_one_space_per_profile_at_a_time() {
        let mut claims = ProfileClaims::default();
        claims.claim("qa", "s1").unwrap();
        // The same space claiming again is a no-op.
        claims.claim("qa", "s1").unwrap();
        let busy = claims.claim("qa", "s2").unwrap_err();
        assert_eq!(busy.code, "PROFILE_BUSY");
        assert!(busy.message.contains("s1"));
        // Another profile is free for s2.
        claims.claim("admin", "s2").unwrap();
        assert_eq!(claims.holder("qa"), Some("s1"));
        assert_eq!(claims.profile_of("s2"), Some("admin"));
        assert_eq!(claims.release_space("s1").as_deref(), Some("qa"));
        assert_eq!(claims.release_space("s1"), None);
        claims.claim("qa", "s3").unwrap();
        assert_eq!(claims.drain().len(), 2);
        assert_eq!(claims.holder("qa"), None);
    }

    #[test]
    fn s042b_c05_space_create_accepts_a_profile_name() {
        let create: Command =
            serde_json::from_value(json!({"method":"space.create","params":{"profile":"qa"}}))
                .unwrap();
        assert!(create.validate().is_ok());
        assert!(matches!(&create, Command::Create { profile: Some(p), .. } if p == "qa"));
        let bad: Command =
            serde_json::from_value(json!({"method":"space.create","params":{"profile":"../x"}}))
                .unwrap();
        assert_eq!(bad.validate().unwrap_err().code, "INVALID_ARGUMENT");
        let plain: Command =
            serde_json::from_value(json!({"method":"space.create","params":{}})).unwrap();
        assert!(matches!(plain, Command::Create { profile: None, .. }));
        // Without a profile the wire shape is unchanged.
        assert_eq!(
            serde_json::to_value(&plain).unwrap()["params"]
                .as_object()
                .unwrap()
                .contains_key("profile"),
            false
        );
    }
}
