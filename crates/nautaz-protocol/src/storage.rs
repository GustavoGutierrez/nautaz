//! Spec 027 (D1): `storage` — read and write `localStorage`/`sessionStorage` of one origin
//! of a space and list its IndexedDB databases (names, stores, counts; never values).
//!
//! Pure model only: query validation, origin normalization, the sensitive-entry rules and
//! the bounded, redacted views. The engine reads and writes through DevTools `DOMStorage`
//! and `IndexedDB` and feeds the raw entries here. A sensitive entry (secret-looking key,
//! JWT-shaped value or a value the space already tracks as secret) is shown as
//! `[redacted]` and never with its length.

use super::*;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Keys per `list`/`get`/`set`/`remove` page.
pub const MAX_STORAGE_PAGE: u32 = 256;
/// Longest value `get` returns; longer values are cut (`valueTruncated`).
pub const MAX_STORAGE_VALUE_BYTES: usize = 64 * 1024;
/// Keys plus values of one `set`.
pub const MAX_STORAGE_SET_BYTES: usize = 1024 * 1024;
/// Longest key accepted in `keys`/`items`.
pub const MAX_STORAGE_KEY_BYTES: usize = 1024;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum StorageAction {
    /// Keys and sizes, never values.
    List,
    /// Values of some keys (sensitive ones redacted).
    Get,
    /// Write keys (lease-gated).
    Set,
    /// Delete keys (lease-gated).
    Remove,
    /// Empty the area (lease-gated).
    Clear,
    /// IndexedDB databases, stores and counts (never values).
    IndexedDb,
}
impl StorageAction {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::List => "list",
            Self::Get => "get",
            Self::Set => "set",
            Self::Remove => "remove",
            Self::Clear => "clear",
            Self::IndexedDb => "indexedDb",
        }
    }
    pub fn writes(self) -> bool {
        matches!(self, Self::Set | Self::Remove | Self::Clear)
    }
}

#[derive(
    Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, Hash, PartialOrd, Ord,
)]
#[serde(rename_all = "lowercase")]
pub enum StorageArea {
    #[default]
    Local,
    Session,
}
impl StorageArea {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Session => "session",
        }
    }
}

/// One `storage` call. `Debug` never prints `items` values.
#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StorageQuery {
    pub space: String,
    pub action: StorageAction,
    /// `scheme://host[:port]`; the main document's origin when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub area: Option<StorageArea>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keys: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub items: Option<BTreeMap<String, String>>,
    /// `list`: index of the first key (keys sorted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lease: Option<String>,
}
impl std::fmt::Debug for StorageQuery {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StorageQuery")
            .field("space", &self.space)
            .field("action", &self.action)
            .field("origin", &self.origin)
            .field("area", &self.area)
            .field("keys", &self.keys)
            .field(
                "items",
                &self
                    .items
                    .as_ref()
                    .map(|items| items.keys().collect::<Vec<_>>()),
            )
            .field("cursor", &self.cursor)
            .field("limit", &self.limit)
            .finish_non_exhaustive()
    }
}

impl StorageQuery {
    pub fn validate(&self) -> Result<(), CommandError> {
        let action = self.action.as_str();
        let refuse = |field: &str| {
            Err(CommandError::invalid_argument(format!(
                "storage {action} does not take {field}"
            )))
        };
        if self.space.is_empty() || self.space.len() > 128 {
            return Err(CommandError::invalid_argument(
                "storage requires a space (1-128 characters)",
            ));
        }
        self.origin()?;
        if self.action == StorageAction::IndexedDb && self.area.is_some() {
            return refuse("area");
        }
        let takes_keys = matches!(self.action, StorageAction::Get | StorageAction::Remove);
        match (&self.keys, takes_keys) {
            (Some(_), false) => return refuse("keys"),
            (None, true) => {
                return Err(CommandError::invalid_argument(format!(
                    "storage {action} requires keys (1..={MAX_STORAGE_PAGE})"
                )));
            }
            (Some(keys), true) => {
                if keys.is_empty() || keys.len() > MAX_STORAGE_PAGE as usize {
                    return Err(CommandError::invalid_argument(format!(
                        "keys must list 1..={MAX_STORAGE_PAGE} keys"
                    )));
                }
                keys.iter().try_for_each(|key| validate_storage_key(key))?;
            }
            (None, false) => {}
        }
        match (&self.items, self.action == StorageAction::Set) {
            (Some(_), false) => return refuse("items"),
            (None, true) => {
                return Err(CommandError::invalid_argument(
                    "storage set requires items (an object of key: string value)",
                ));
            }
            (Some(items), true) => {
                if items.is_empty() || items.len() > MAX_STORAGE_PAGE as usize {
                    return Err(CommandError::invalid_argument(format!(
                        "items must hold 1..={MAX_STORAGE_PAGE} keys"
                    )));
                }
                let mut bytes = 0usize;
                for (key, value) in items {
                    validate_storage_key(key)?;
                    bytes += key.len() + value.len();
                }
                if bytes > MAX_STORAGE_SET_BYTES {
                    return Err(CommandError::invalid_argument(format!(
                        "items are {bytes} bytes; storage set takes at most {MAX_STORAGE_SET_BYTES}"
                    )));
                }
            }
            (None, false) => {}
        }
        if self.action != StorageAction::List {
            if self.cursor.is_some() {
                return refuse("cursor");
            }
            if self.limit.is_some() {
                return refuse("limit");
            }
        }
        if let Some(limit) = self.limit
            && !(1..=MAX_STORAGE_PAGE).contains(&limit)
        {
            return Err(CommandError::invalid_argument(format!(
                "limit must be 1..={MAX_STORAGE_PAGE}"
            )));
        }
        Ok(())
    }
    /// `set`, `remove` and `clear` change the page's storage.
    pub fn requires_lease(&self) -> bool {
        self.action.writes()
    }
    pub fn area(&self) -> StorageArea {
        self.area.unwrap_or_default()
    }
    /// The normalized `origin` (validated first), `None` = main document.
    pub fn origin(&self) -> Result<Option<String>, CommandError> {
        self.origin
            .as_deref()
            .map(normalize_storage_origin)
            .transpose()
    }
    pub fn cursor(&self) -> u32 {
        self.cursor.unwrap_or(0)
    }
    pub fn limit(&self) -> u32 {
        self.limit.unwrap_or(MAX_STORAGE_PAGE)
    }
}

fn validate_storage_key(key: &str) -> Result<(), CommandError> {
    if key.is_empty() || key.len() > MAX_STORAGE_KEY_BYTES {
        return Err(CommandError::invalid_argument(format!(
            "storage keys must be 1..={MAX_STORAGE_KEY_BYTES} bytes"
        )));
    }
    Ok(())
}

/// `scheme://host[:port]` of an `http`/`https` origin (lowercase host, default port
/// dropped). A path other than `/`, a query, a fragment or credentials are refused.
pub fn normalize_storage_origin(raw: &str) -> Result<String, CommandError> {
    let error = || {
        CommandError::invalid_argument(format!(
            "invalid origin {raw:?}: use scheme://host[:port] with http or https (no path, query or fragment)"
        ))
    };
    let parsed = url::Url::parse(raw.trim()).map_err(|_| error())?;
    let plain = matches!(parsed.scheme(), "http" | "https")
        && parsed.host_str().is_some_and(|host| !host.is_empty())
        && parsed.username().is_empty()
        && parsed.password().is_none()
        && parsed.path() == "/"
        && parsed.query().is_none()
        && parsed.fragment().is_none();
    if !plain {
        return Err(error());
    }
    Ok(parsed.origin().ascii_serialization())
}

/// Lowercase segments of a key: camelCase and any non-alphanumeric character split it
/// (`apiKey` and `x-api-key` both give `..._api_key`).
fn key_segments(key: &str) -> String {
    let mut out = String::with_capacity(key.len() + 4);
    let mut previous_lower = false;
    for c in key.chars() {
        if c.is_ascii_alphanumeric() {
            if c.is_ascii_uppercase() && previous_lower {
                out.push('_');
            }
            previous_lower = c.is_ascii_lowercase() || c.is_ascii_digit();
            out.push(c.to_ascii_lowercase());
        } else {
            previous_lower = false;
            if !out.ends_with('_') {
                out.push('_');
            }
        }
    }
    out
}

/// Whether a storage key (or an object key of an `evaluate` result) names a secret. Long
/// needles match anywhere (`refresh_token`, `x-api-key`); short ones (`pin`, `otp`, `pwd`,
/// `pass`, `sid`, `ssn`, `card`) only at the start of a segment, so `shipping`, `spinner`
/// or `discard` stay readable. A bare `key` is not a secret (`sortKey`, `keyboard`).
pub fn storage_key_is_sensitive(key: &str) -> bool {
    let normalized = key_segments(key);
    const ANYWHERE: [&str; 17] = [
        "token",
        "password",
        "passwd",
        "secret",
        "auth",
        "session",
        "credential",
        "cookie",
        "signature",
        "jwt",
        "bearer",
        "api_key",
        "apikey",
        "private_key",
        "privatekey",
        "cvv",
        "cvc",
    ];
    const SEGMENT_START: [&str; 7] = ["pin", "otp", "pwd", "pass", "sid", "ssn", "card"];
    ANYWHERE.iter().any(|needle| normalized.contains(needle))
        || normalized
            .split('_')
            .filter(|segment| !segment.is_empty())
            .any(|segment| {
                SEGMENT_START
                    .iter()
                    .any(|needle| segment.starts_with(needle))
            })
}

/// `header.payload.signature` in base64url with a JSON header (`eyJ`); the signature may be
/// empty (unsigned tokens).
pub fn looks_like_jwt(value: &str) -> bool {
    let parts: Vec<&str> = value.trim().split('.').collect();
    let base64url = |part: &str| {
        part.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '=')
    };
    parts.len() == 3
        && parts[0].starts_with("eyJ")
        && parts[0].len() >= 4
        && !parts[1].is_empty()
        && parts.iter().all(|part| base64url(part))
}

fn looks_like_bearer(value: &str) -> bool {
    let value = value.trim();
    value.len() >= 15
        && value
            .get(..7)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("bearer "))
        && value.get(7..).is_some_and(|token| !token.trim().is_empty())
}

/// A sensitive entry: secret-looking key, JWT-shaped value, `Bearer` token or a value the
/// space already tracks as secret.
pub fn storage_entry_is_sensitive(key: &str, value: &str, secrets: &SecretValues) -> bool {
    storage_key_is_sensitive(key)
        || looks_like_jwt(value)
        || looks_like_bearer(value)
        || (!secrets.is_empty() && secrets.scrub(value) != value)
}

/// Values of a `set` that become tracked secrets of the space (sensitive entries).
pub fn storage_set_secrets(items: &BTreeMap<String, String>) -> Vec<&str> {
    let none = SecretValues::default();
    items
        .iter()
        .filter(|(key, value)| storage_entry_is_sensitive(key, value, &none))
        .map(|(_, value)| value.as_str())
        .collect()
}

/// `list`: keys (sorted) and value sizes of one page, never values. Sensitive entries
/// carry `sensitive:true` and no size.
pub fn storage_list_view(
    origin: &str,
    area: StorageArea,
    entries: &[(String, String)],
    cursor: u32,
    limit: u32,
    secrets: &SecretValues,
) -> Value {
    let mut sorted: Vec<&(String, String)> = entries.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    let start = (cursor as usize).min(sorted.len());
    let end = start.saturating_add(limit as usize).min(sorted.len());
    let items: Vec<Value> = sorted[start..end]
        .iter()
        .map(|(key, value)| {
            if storage_entry_is_sensitive(key, value, secrets) {
                json!({"key": key, "sensitive": true})
            } else {
                json!({"key": key, "bytes": value.len()})
            }
        })
        .collect();
    let more = end < sorted.len();
    json!({
        "origin": origin,
        "area": area.as_str(),
        "items": items,
        "total": sorted.len(),
        "nextCursor": if more { json!(end) } else { Value::Null },
        "truncated": more,
        "values": "never-returned",
    })
}

/// Cut `value` to at most `max` bytes on a character boundary.
fn cut_at(value: &str, max: usize) -> &str {
    if value.len() <= max {
        return value;
    }
    let mut end = max;
    while !value.is_char_boundary(end) {
        end -= 1;
    }
    &value[..end]
}

/// `get`: the requested keys in order. Sensitive values are `[redacted]` without size;
/// long values are cut at [`MAX_STORAGE_VALUE_BYTES`]; absent keys are `missing:true`.
pub fn storage_get_view(
    origin: &str,
    area: StorageArea,
    entries: &[(String, String)],
    keys: &[String],
    secrets: &SecretValues,
) -> Value {
    let items: Vec<Value> = keys
        .iter()
        .map(|key| match entries.iter().find(|(name, _)| name == key) {
            None => json!({"key": key, "missing": true}),
            Some((_, value)) if storage_entry_is_sensitive(key, value, secrets) => {
                json!({"key": key, "value": REDACTED, "sensitive": true})
            }
            Some((_, value)) => {
                let cut = cut_at(value, MAX_STORAGE_VALUE_BYTES);
                if cut.len() < value.len() {
                    json!({"key": key, "value": cut, "valueTruncated": true})
                } else {
                    json!({"key": key, "value": value})
                }
            }
        })
        .collect();
    json!({"origin": origin, "area": area.as_str(), "items": items})
}

/// Evidence args of a `storage` call: `items` keep their keys and value sizes only (no
/// size for a sensitive entry).
pub fn storage_evidence_items(items: &Value) -> Value {
    let none = SecretValues::default();
    match items {
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, value)| {
                    let text = value.as_str().unwrap_or_default();
                    let shown = if storage_entry_is_sensitive(key, text, &none) {
                        json!({"sensitive": true})
                    } else {
                        json!({"bytes": text.len()})
                    };
                    (key.clone(), shown)
                })
                .collect(),
        ),
        _ => json!(REDACTED),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query(value: Value) -> Result<StorageQuery, CommandError> {
        let query: StorageQuery = serde_json::from_value(value)
            .map_err(|error| CommandError::invalid_argument(error.to_string()))?;
        query.validate()?;
        Ok(query)
    }

    #[test]
    fn s027_storage_query_validation() {
        // Reads.
        let list = query(json!({"space":"s","action":"list"})).unwrap();
        assert!(!list.requires_lease());
        assert_eq!(list.area(), StorageArea::Local);
        assert_eq!(list.origin().unwrap(), None);
        let get = query(json!({"space":"s","action":"get","area":"session",
            "origin":"https://App.Example.test:443/","keys":["theme"]}))
        .unwrap();
        assert_eq!(get.area(), StorageArea::Session);
        assert_eq!(
            get.origin().unwrap().as_deref(),
            Some("https://app.example.test")
        );
        assert!(
            query(json!({"space":"s","action":"indexedDb","origin":"http://127.0.0.1:8080"}))
                .is_ok()
        );
        // Writes need the lease (when one is active).
        let set = query(json!({"space":"s","action":"set","items":{"step":"2"}})).unwrap();
        assert!(set.requires_lease());
        assert!(
            query(json!({"space":"s","action":"remove","keys":["a"]}))
                .unwrap()
                .requires_lease()
        );
        assert!(
            query(json!({"space":"s","action":"clear"}))
                .unwrap()
                .requires_lease()
        );
        // Space.
        assert!(query(json!({"space":"","action":"list"})).is_err());
        // Origins: http(s) only, no path/query/fragment/credentials.
        for origin in [
            "ftp://example.test",
            "file:///etc",
            "https://example.test/app",
            "https://example.test/?q=1",
            "https://example.test/#x",
            "https://user:pw@example.test",
            "example.test",
            "",
        ] {
            assert!(
                query(json!({"space":"s","action":"list","origin":origin})).is_err(),
                "{origin}"
            );
        }
        assert_eq!(
            normalize_storage_origin("http://localhost:3000").unwrap(),
            "http://localhost:3000"
        );
        assert_eq!(
            normalize_storage_origin("HTTP://Example.TEST:80").unwrap(),
            "http://example.test"
        );
        // Fields per action.
        for bad in [
            json!({"space":"s","action":"list","keys":["a"]}),
            json!({"space":"s","action":"list","items":{"a":"b"}}),
            json!({"space":"s","action":"get"}),
            json!({"space":"s","action":"get","keys":[]}),
            json!({"space":"s","action":"get","keys":["a"],"cursor":1}),
            json!({"space":"s","action":"set"}),
            json!({"space":"s","action":"set","items":{}}),
            json!({"space":"s","action":"set","items":{"a":"b"},"keys":["a"]}),
            json!({"space":"s","action":"remove"}),
            json!({"space":"s","action":"clear","keys":["a"]}),
            json!({"space":"s","action":"indexedDb","area":"local"}),
            json!({"space":"s","action":"indexedDb","keys":["a"]}),
            json!({"space":"s","action":"list","limit":0}),
            json!({"space":"s","action":"list","limit":257}),
            json!({"space":"s","action":"list","area":"cookies"}),
            json!({"space":"s","action":"list","value":"x"}),
        ] {
            assert!(query(bad.clone()).is_err(), "{bad}");
        }
        // Limits: 256 keys per call, keys up to 1 KiB, set up to 1 MiB.
        let many: Vec<String> = (0..257).map(|i| format!("k{i}")).collect();
        assert!(query(json!({"space":"s","action":"get","keys":many})).is_err());
        assert!(query(json!({"space":"s","action":"remove","keys":["x".repeat(1025)]})).is_err());
        assert!(query(json!({"space":"s","action":"get","keys":[""]})).is_err());
        let big = "v".repeat(MAX_STORAGE_SET_BYTES);
        assert!(query(json!({"space":"s","action":"set","items":{"k":big}})).is_err());
        let fits = "v".repeat(MAX_STORAGE_SET_BYTES - 10);
        assert!(query(json!({"space":"s","action":"set","items":{"k":fits}})).is_ok());
        // Debug never prints values.
        let secret =
            query(json!({"space":"s","action":"set","items":{"auth_token":"hunter2-secret"}}))
                .unwrap();
        assert!(!format!("{secret:?}").contains("hunter2"));
    }

    #[test]
    fn s027_r2_sensitive_key_and_jwt_value_classification() {
        for key in [
            "auth_token",
            "accessToken",
            "refresh_token",
            "session",
            "sessionId",
            "jwt",
            "password",
            "user_passwd",
            "client_secret",
            "api_key",
            "apiKey",
            "x-api-key",
            "credentials",
            "credit_card",
            "card_number",
            "cvv",
            "otp",
            "pin",
            "Authorization",
            "bearer",
            "private_key",
            "cookie",
            "signature",
        ] {
            assert!(storage_key_is_sensitive(key), "{key}");
        }
        for key in [
            "theme",
            "cart",
            "step",
            "lang",
            "sortKey",
            "monkey",
            "shipping",
            "spinner",
            "keyboard_layout",
            "feature_flags",
        ] {
            assert!(!storage_key_is_sensitive(key), "{key}");
        }
        let jwt = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxIn0.c2lnbmF0dXJl_-";
        assert!(looks_like_jwt(jwt));
        assert!(looks_like_jwt(&format!("  {jwt} ")));
        assert!(!looks_like_jwt("a.b.c"));
        assert!(!looks_like_jwt("eyJ.only-two"));
        assert!(!looks_like_jwt(
            "eyJhbGciOiJIUzI1NiJ9.eyJzdWIi.sig with space"
        ));
        assert!(!looks_like_jwt("dark"));
        let none = SecretValues::default();
        assert!(storage_entry_is_sensitive("blob", jwt, &none));
        assert!(storage_entry_is_sensitive(
            "blob",
            "Bearer abcdef123456",
            &none
        ));
        assert!(storage_entry_is_sensitive("auth_token", "x", &none));
        assert!(!storage_entry_is_sensitive("theme", "dark", &none));
        assert!(!storage_entry_is_sensitive(
            "note",
            "ééééééééééééééé",
            &none
        ));
        // A value the space already tracks as secret (typed, plan variable, set before).
        let mut secrets = SecretValues::default();
        secrets.remember("hunter2-tracked");
        assert!(storage_entry_is_sensitive(
            "note",
            "prefix hunter2-tracked suffix",
            &secrets
        ));
        // `set` of a sensitive entry: its value becomes a tracked secret.
        let items: BTreeMap<String, String> = [
            ("auth_token".to_string(), "tok-123456".to_string()),
            ("blob".to_string(), jwt.to_string()),
            ("theme".to_string(), "dark".to_string()),
        ]
        .into();
        let mut remembered = storage_set_secrets(&items);
        remembered.sort();
        assert_eq!(remembered, vec![jwt, "tok-123456"]);
    }

    #[test]
    fn s027_r2_redacted_values_carry_no_length() {
        let entries = vec![
            ("theme".to_string(), "dark".to_string()),
            ("auth_token".to_string(), "x".repeat(812)),
            ("cart".to_string(), "[1,2]".to_string()),
            ("big".to_string(), "é".repeat(MAX_STORAGE_VALUE_BYTES)),
        ];
        let none = SecretValues::default();
        let list = storage_list_view(
            "https://app.example.test",
            StorageArea::Local,
            &entries,
            0,
            256,
            &none,
        );
        assert_eq!(list["origin"], "https://app.example.test");
        assert_eq!(list["area"], "local");
        assert_eq!(list["total"], 4);
        let items = list["items"].as_array().unwrap();
        // Sorted by key; sizes only for non-sensitive entries.
        let keys: Vec<&str> = items.iter().map(|i| i["key"].as_str().unwrap()).collect();
        assert_eq!(keys, vec!["auth_token", "big", "cart", "theme"]);
        assert_eq!(items[0], json!({"key":"auth_token","sensitive":true}));
        assert_eq!(items[3], json!({"key":"theme","bytes":4}));
        assert!(!list.to_string().contains("812"));
        assert!(!list.to_string().contains("dark"));
        // Pagination.
        let page = storage_list_view("o", StorageArea::Session, &entries, 1, 2, &none);
        assert_eq!(page["items"].as_array().unwrap().len(), 2);
        assert_eq!(page["items"][0]["key"], "big");
        assert_eq!(page["nextCursor"], 3);
        assert_eq!(page["truncated"], true);
        let last = storage_list_view("o", StorageArea::Local, &entries, 3, 2, &none);
        assert_eq!(last["nextCursor"], Value::Null);
        assert_eq!(last["truncated"], false);

        let keys: Vec<String> = ["auth_token", "theme", "missing", "big"]
            .iter()
            .map(|k| k.to_string())
            .collect();
        let get = storage_get_view("o", StorageArea::Local, &entries, &keys, &none);
        let items = get["items"].as_array().unwrap();
        assert_eq!(
            items[0],
            json!({"key":"auth_token","value":"[redacted]","sensitive":true})
        );
        assert_eq!(items[1], json!({"key":"theme","value":"dark"}));
        assert_eq!(items[2], json!({"key":"missing","missing":true}));
        assert_eq!(items[3]["valueTruncated"], true);
        let cut = items[3]["value"].as_str().unwrap();
        assert!(cut.len() <= MAX_STORAGE_VALUE_BYTES);
        assert!(cut.chars().all(|c| c == 'é'));
        assert!(!get.to_string().contains("xxxx"));
        // A tracked secret inside a non-sensitive key is redacted too, without length.
        let mut secrets = SecretValues::default();
        secrets.remember("hunter2-tracked");
        let entries = vec![("note".to_string(), "hunter2-tracked".to_string())];
        let keys = vec!["note".to_string()];
        let get = storage_get_view("o", StorageArea::Local, &entries, &keys, &secrets);
        assert_eq!(
            get["items"][0],
            json!({"key":"note","value":"[redacted]","sensitive":true})
        );
        let list = storage_list_view("o", StorageArea::Local, &entries, 0, 10, &secrets);
        assert_eq!(list["items"][0], json!({"key":"note","sensitive":true}));
        // Evidence: keys and sizes, never values.
        let evidence = storage_evidence_items(&json!({"auth_token":"tok-123456","theme":"dark"}));
        assert_eq!(
            evidence,
            json!({"auth_token":{"sensitive":true},"theme":{"bytes":4}})
        );
    }
}
