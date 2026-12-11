//! Spec 027 (D2): `state save` / `state load` — a portable `nautaz.state/v1` file with the
//! cookies and the per-origin `localStorage` of a space.
//!
//! Pure model only: query validation, the path rules of the file (explicit, absolute,
//! existing parent, no symlink as last component, outside Nautaz's own folders), the file
//! format and the selection that applies the cookie policy of spec 017 (domains required,
//! sensitive sites out unless `allowSensitive`, device-bound cookies never). The engine
//! reads the space through CEF/DevTools, writes the file atomically with mode 0600 and
//! loads it into a fresh space. A state file holds credentials in clear text: `Debug`
//! never prints a value.

use super::*;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

pub const STATE_FORMAT: &str = "nautaz.state/v1";
/// Spec 033 (R2): an encrypted state file. The envelope keeps the header in clear (format,
/// dates, cipher, key id, nonce) and the whole `nautaz.state/v1` document as ciphertext.
/// A new format id (not an optional field of v1) so an older Nautaz answers "unsupported
/// state format" instead of a shape error, and plain files stay byte-identical v1.
pub const STATE_FORMAT_ENCRYPTED: &str = "nautaz.state/v2";
/// The only cipher of [`STATE_FORMAT_ENCRYPTED`]: AES-256-GCM, 96-bit nonce, 128-bit tag,
/// the header as associated data.
pub const STATE_CIPHER: &str = "AES-256-GCM";
/// Where the key of an encrypted file lives (the freedesktop Secret Service).
pub const STATE_KEY_SOURCE: &str = "secret-service";
/// Base64 (standard, padded) length of the 12-byte GCM nonce.
const STATE_NONCE_B64_LEN: usize = 16;
const MAX_STATE_KEY_ID_BYTES: usize = 64;
/// Spec 033 (R3): longest file name inside the `state` folder (MCP `name`).
pub const MAX_STATE_NAME_BYTES: usize = 128;
/// Largest state file `load` reads.
pub const MAX_STATE_FILE_BYTES: u64 = 32 * 1024 * 1024;
pub const MAX_STATE_COOKIES: usize = MAX_IMPORT_COOKIES;
pub const MAX_STATE_ORIGINS: usize = 64;
/// `localStorage` items over every origin of one file.
pub const MAX_STATE_ITEMS: usize = 10_000;
pub const MAX_STATE_PATH_BYTES: usize = 4_096;
const MAX_COOKIE_FIELD_BYTES: usize = 4_096;
/// Path of the synthetic document `load` uses to reach an origin's `localStorage` without
/// network (spike P3).
pub const STATE_SEED_PATH: &str = "/__nautaz_state__";

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum StateAction {
    Save,
    Load,
    /// Spec 039 (R2): is there a state key in the user's keyring (ids only, never the key)?
    KeyStatus,
    /// Spec 039 (R2): delete one state key (`keyId` and `confirm:true`). Every file
    /// encrypted with it becomes unreadable for good.
    KeyDelete,
}
impl StateAction {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Save => "save",
            Self::Load => "load",
            Self::KeyStatus => "keyStatus",
            Self::KeyDelete => "keyDelete",
        }
    }
    /// Spec 039 (R2): key management, not about a space or a file.
    pub fn is_key(self) -> bool {
        matches!(self, Self::KeyStatus | Self::KeyDelete)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StateQuery {
    /// Required by `save`/`load`; absent in the key actions (spec 039).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space: Option<String>,
    pub action: StateAction,
    /// Absolute path of the state file (explicit). Exactly one of `path` or `name`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Spec 033 (R3): a file name inside the configured `state` folder (`artifacts`
    /// kind `state`); the only form MCP accepts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Spec 033 (R2): `save` only — encrypt with a key kept in the Secret Service.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encrypt: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domains: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub all_domains: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_sensitive: Option<AllowSensitive>,
    /// `save`: replace an existing file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overwrite: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lease: Option<String>,
    /// Spec 039 (R2): `keyDelete` only — the id of the key to delete (`keyStatus` lists them).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_id: Option<String>,
    /// Spec 039 (R2): `keyDelete` only — must be `true`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirm: Option<bool>,
}
impl StateQuery {
    /// The space of `save`/`load` (`None` in the key actions).
    pub fn space(&self) -> Option<&str> {
        self.space.as_deref()
    }
    /// The space of a validated `save`/`load` (empty in the key actions).
    pub fn space_id(&self) -> &str {
        self.space.as_deref().unwrap_or_default()
    }
    pub fn validate(&self) -> Result<(), CommandError> {
        let action = self.action.as_str();
        if self.action.is_key() {
            return self.validate_key();
        }
        if self.key_id.is_some() || self.confirm.is_some() {
            return Err(CommandError::invalid_argument(format!(
                "state {action} does not take keyId or confirm (keyDelete options)"
            )));
        }
        let space = self.space.as_deref().unwrap_or_default();
        if space.is_empty() || space.len() > 128 {
            return Err(CommandError::invalid_argument(format!(
                "state {action} requires a space (1-128 characters)"
            )));
        }
        match (&self.path, &self.name) {
            (Some(path), None) => validate_state_path_syntax(path)?,
            (None, Some(name)) => validate_state_name(name)?,
            _ => {
                return Err(CommandError::invalid_argument(format!(
                    "state {action} takes exactly one of path (absolute) or name (a file in the state folder)"
                )));
            }
        }
        if self.overwrite.is_some() && self.action != StateAction::Save {
            return Err(CommandError::invalid_argument(format!(
                "state {action} does not take overwrite"
            )));
        }
        if self.encrypt.is_some() && self.action != StateAction::Save {
            return Err(CommandError::invalid_argument(format!(
                "state {action} does not take encrypt (load detects an encrypted file)"
            )));
        }
        if let Some(domains) = &self.domains {
            if domains.is_empty() {
                return Err(CommandError::invalid_argument(
                    "domains must not be empty; pass allDomains:true to select every domain",
                ));
            }
            if domains.len() > MAX_COOKIE_DOMAINS {
                return Err(CommandError::invalid_argument(format!(
                    "at most {MAX_COOKIE_DOMAINS} domains"
                )));
            }
            self.domain_filters()?;
        }
        if self.domains.is_some() == self.all_domains() {
            return Err(CommandError::invalid_argument(format!(
                "state {action} requires non-empty domains or allDomains:true (not both): a state file holds credentials"
            )));
        }
        self.sensitive_allowance()?;
        Ok(())
    }
    /// Spec 039 (R2): the key actions take only `keyId`/`confirm` (delete).
    fn validate_key(&self) -> Result<(), CommandError> {
        let action = self.action.as_str();
        let space_or_file = self.space.is_some()
            || self.path.is_some()
            || self.name.is_some()
            || self.encrypt.is_some()
            || self.domains.is_some()
            || self.all_domains.is_some()
            || self.allow_sensitive.is_some()
            || self.overwrite.is_some()
            || self.lease.is_some();
        if space_or_file {
            return Err(CommandError::invalid_argument(format!(
                "state {action} manages the user's state key: it takes no space, lease, file or domains"
            )));
        }
        if self.action == StateAction::KeyStatus {
            if self.key_id.is_some() || self.confirm.is_some() {
                return Err(CommandError::invalid_argument(
                    "state keyStatus takes no options (keyId and confirm are keyDelete options)",
                ));
            }
            return Ok(());
        }
        let Some(id) = self.key_id.as_deref().filter(|id| valid_state_key_id(id)) else {
            return Err(CommandError::invalid_argument(
                "state keyDelete needs keyId (1..=64 letters, digits or dashes; see state keyStatus)",
            ));
        };
        if self.confirm != Some(true) {
            return Err(state_key_confirm_required(id));
        }
        Ok(())
    }
    /// `save`/`load` read or change credentials of the space; the key actions have no
    /// space to lease.
    pub fn requires_lease(&self) -> bool {
        !self.action.is_key()
    }
    pub fn all_domains(&self) -> bool {
        self.all_domains == Some(true)
    }
    pub fn domain_filters(&self) -> Result<Vec<String>, CommandError> {
        self.domains
            .iter()
            .flatten()
            .map(|domain| normalize_domain_filter(domain))
            .collect()
    }
    pub fn sensitive_allowance(&self) -> Result<SensitiveAllowance, CommandError> {
        self.allow_sensitive
            .as_ref()
            .map_or(Ok(SensitiveAllowance::none()), AllowSensitive::allowance)
    }
    pub fn overwrite(&self) -> bool {
        self.overwrite == Some(true)
    }
    pub fn encrypt(&self) -> bool {
        self.encrypt == Some(true)
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum StateSameSite {
    #[default]
    Unspecified,
    None,
    Lax,
    Strict,
}

/// One cookie of a state file. `Debug` never prints the value.
#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StateCookie {
    pub name: String,
    pub value: String,
    /// As in the jar: leading dot = domain cookie, bare host = host-only.
    pub domain: String,
    pub path: String,
    /// Unix seconds; absent (or negative) = session cookie.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires: Option<f64>,
    #[serde(default)]
    pub http_only: bool,
    #[serde(default)]
    pub secure: bool,
    #[serde(default)]
    pub same_site: StateSameSite,
}
impl std::fmt::Debug for StateCookie {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StateCookie")
            .field("name", &self.name)
            .field("domain", &self.domain)
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}
impl StateCookie {
    /// Bare host of the cookie domain (no leading dot, lowercase).
    pub fn host(&self) -> String {
        self.domain.trim_start_matches('.').to_ascii_lowercase()
    }
    pub fn session(&self) -> bool {
        self.expires.is_none_or(|expires| expires < 0.0)
    }
}

/// One `localStorage` entry. `Debug` never prints the value.
#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct StateItem {
    pub name: String,
    pub value: String,
}
impl std::fmt::Debug for StateItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StateItem")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StateOrigin {
    pub origin: String,
    #[serde(default)]
    pub local_storage: Vec<StateItem>,
}
impl StateOrigin {
    pub fn host(&self) -> String {
        url::Url::parse(&self.origin)
            .ok()
            .and_then(|url| url.host_str().map(str::to_ascii_lowercase))
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StateFile {
    pub format: String,
    pub created_at: String,
    pub nautaz_version: String,
    #[serde(default)]
    pub cookies: Vec<StateCookie>,
    #[serde(default)]
    pub origins: Vec<StateOrigin>,
}
impl StateFile {
    pub fn new(
        created_at_unix_ms: u64,
        version: &str,
        cookies: Vec<StateCookie>,
        origins: Vec<StateOrigin>,
    ) -> Self {
        Self {
            format: STATE_FORMAT.into(),
            created_at: rfc3339_utc(created_at_unix_ms),
            nautaz_version: version.into(),
            cookies,
            origins,
        }
    }
    /// Pretty JSON (one file per call; credentials in clear text).
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = serde_json::to_vec_pretty(self).unwrap_or_default();
        bytes.push(b'\n');
        bytes
    }
    pub fn local_storage_items(&self) -> usize {
        self.origins
            .iter()
            .map(|origin| origin.local_storage.len())
            .sum()
    }
}

/// Parse and validate a state file (`STATE_FORMAT` on any problem; never echoes values).
pub fn parse_state_file(bytes: &[u8]) -> Result<StateFile, CommandError> {
    let format_error = |message: String| CommandError::new("STATE_FORMAT", message);
    if bytes.len() as u64 > MAX_STATE_FILE_BYTES {
        return Err(format_error(format!(
            "the state file is larger than {MAX_STATE_FILE_BYTES} bytes"
        )));
    }
    let value: Value = serde_json::from_slice(bytes).map_err(|error| {
        format_error(format!(
            "the state file is not JSON (line {})",
            error.line()
        ))
    })?;
    match value.get("format").and_then(Value::as_str) {
        Some(STATE_FORMAT) => {}
        Some(other) => {
            return Err(format_error(format!(
                "unsupported state format {other:?} (expected {STATE_FORMAT})"
            )));
        }
        None => {
            return Err(format_error(format!(
                "not a state file: format {STATE_FORMAT} is missing"
            )));
        }
    }
    // serde messages may quote a value (`invalid type: string "..."`): keep only the
    // location so a credential never reaches an error.
    let file: StateFile = serde_json::from_value(value).map_err(|error| {
        let text = error.to_string();
        let field = text
            .split('`')
            .nth(1)
            .filter(|_| text.starts_with("unknown field") || text.starts_with("missing field"))
            .map(|field| format!(" (field {field})"))
            .unwrap_or_default();
        format_error(format!(
            "the state file does not have the {STATE_FORMAT} shape{field}"
        ))
    })?;
    validate_state_contents(&file).map_err(format_error)?;
    Ok(file)
}

/// Spec 033 (R2): `encryption` of a [`STATE_FORMAT_ENCRYPTED`] file. No secret here: the
/// key stays in the Secret Service under `keyId`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StateEncryption {
    pub algorithm: String,
    pub key_source: String,
    pub key_id: String,
    /// Base64 of the 12-byte GCM nonce.
    pub nonce: String,
}

/// Spec 033 (R2): an encrypted state file. `ciphertext` (base64) is the AES-256-GCM
/// encryption of a whole `nautaz.state/v1` document with [`Self::aad`] as associated
/// data: changing any header field or byte of the ciphertext fails authentication.
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StateEnvelope {
    pub format: String,
    pub created_at: String,
    pub nautaz_version: String,
    pub encryption: StateEncryption,
    pub ciphertext: String,
}
impl std::fmt::Debug for StateEnvelope {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StateEnvelope")
            .field("format", &self.format)
            .field("encryption", &self.encryption)
            .field("ciphertextBytes", &self.ciphertext.len())
            .finish()
    }
}
impl StateEnvelope {
    /// The header of a new envelope (`ciphertext` filled after sealing with [`Self::aad`]).
    pub fn new(created_at_unix_ms: u64, version: &str, key_id: &str, nonce_b64: &str) -> Self {
        Self {
            format: STATE_FORMAT_ENCRYPTED.into(),
            created_at: rfc3339_utc(created_at_unix_ms),
            nautaz_version: version.into(),
            encryption: StateEncryption {
                algorithm: STATE_CIPHER.into(),
                key_source: STATE_KEY_SOURCE.into(),
                key_id: key_id.into(),
                nonce: nonce_b64.into(),
            },
            ciphertext: String::new(),
        }
    }
    /// Associated data: every header field, one per line (none may hold a control
    /// character, so the encoding is unambiguous).
    pub fn aad(&self) -> Vec<u8> {
        [
            self.format.as_str(),
            &self.created_at,
            &self.nautaz_version,
            &self.encryption.algorithm,
            &self.encryption.key_source,
            &self.encryption.key_id,
            &self.encryption.nonce,
        ]
        .join("\n")
        .into_bytes()
    }
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = serde_json::to_vec_pretty(self).unwrap_or_default();
        bytes.push(b'\n');
        bytes
    }
}

/// What a state file holds: a plain v1 document or an encrypted v2 envelope.
#[derive(Debug, Clone, PartialEq)]
pub enum StateDocument {
    Plain(StateFile),
    Encrypted(StateEnvelope),
}

fn is_base64(text: &str) -> bool {
    let body = text.trim_end_matches('=');
    !text.is_empty()
        && text.len().is_multiple_of(4)
        && text.len() - body.len() <= 2
        && body
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/')
}

/// A key id: 1..=64 of `[A-Za-z0-9-]`.
pub fn valid_state_key_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_STATE_KEY_ID_BYTES
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// Parse a state file of either format: v1 through [`parse_state_file`], v2 as an
/// envelope whose shape is checked here (decryption needs the key: `nautaz-import`).
/// Shape problems are `STATE_FORMAT`; a failed authentication later is
/// `STATE_FILE_INVALID`.
pub fn parse_state_document(bytes: &[u8]) -> Result<StateDocument, CommandError> {
    let format_error = |message: String| CommandError::new("STATE_FORMAT", message);
    if bytes.len() as u64 > MAX_STATE_FILE_BYTES {
        return Err(format_error(format!(
            "the state file is larger than {MAX_STATE_FILE_BYTES} bytes"
        )));
    }
    let value: Value = serde_json::from_slice(bytes).map_err(|error| {
        format_error(format!(
            "the state file is not JSON (line {})",
            error.line()
        ))
    })?;
    if value.get("format").and_then(Value::as_str) != Some(STATE_FORMAT_ENCRYPTED) {
        return parse_state_file(bytes).map(StateDocument::Plain);
    }
    let envelope: StateEnvelope = serde_json::from_value(value).map_err(|error| {
        let text = error.to_string();
        let field = text
            .split('`')
            .nth(1)
            .filter(|_| text.starts_with("unknown field") || text.starts_with("missing field"))
            .map(|field| format!(" (field {field})"))
            .unwrap_or_default();
        format_error(format!(
            "the state file does not have the {STATE_FORMAT_ENCRYPTED} shape{field}"
        ))
    })?;
    let encryption = &envelope.encryption;
    if encryption.algorithm != STATE_CIPHER {
        return Err(format_error(format!(
            "unsupported cipher {:?} (expected {STATE_CIPHER})",
            encryption.algorithm
        )));
    }
    if encryption.key_source != STATE_KEY_SOURCE {
        return Err(format_error(format!(
            "unsupported key source {:?} (expected {STATE_KEY_SOURCE})",
            encryption.key_source
        )));
    }
    if !valid_state_key_id(&encryption.key_id) {
        return Err(format_error(
            "encryption.keyId must be 1..=64 letters, digits or dashes".into(),
        ));
    }
    if encryption.nonce.len() != STATE_NONCE_B64_LEN || !is_base64(&encryption.nonce) {
        return Err(format_error(
            "encryption.nonce must be the base64 of 12 bytes".into(),
        ));
    }
    if !is_base64(&envelope.ciphertext) {
        return Err(format_error("ciphertext must be base64".into()));
    }
    if bad_text(&envelope.created_at, 64) || bad_text(&envelope.nautaz_version, 64) {
        return Err(format_error(
            "createdAt and nautazVersion must be short text".into(),
        ));
    }
    Ok(StateDocument::Encrypted(envelope))
}

/// Spec 033 (R2): the envelope did not authenticate (changed header or ciphertext, or not
/// the key it names). Never says which byte.
pub fn state_file_invalid() -> CommandError {
    CommandError::new(
        "STATE_FILE_INVALID",
        "the encrypted state file failed authentication: it was changed after it was saved, or it is damaged",
    )
}

/// Spec 033 (R2): the key named by an encrypted file is not available. `reason` names the
/// cause (no Secret Service, locked, not on this machine); never key material.
pub fn state_key_unavailable(key_id: &str, reason: &str) -> CommandError {
    CommandError::new(
        "STATE_KEY_UNAVAILABLE",
        format!(
            "the key {key_id} of this encrypted state file is not available: {reason}. An encrypted state file only opens on the machine and user account that saved it; save it again without encrypt to move it"
        ),
    )
    .with_details(json!({"keyId": key_id, "keySource": STATE_KEY_SOURCE, "reason": reason}))
}

/// Spec 039 (R2): label of the key item in the user's keyring (Seahorse shows it).
pub const STATE_KEY_LABEL: &str = "Nautaz state file key";

const STATE_KEY_DELETE_CONSEQUENCE: &str = "every state file encrypted with this key cannot be opened any more, on any machine; there is no recovery";

/// Spec 039 (R2): `keyDelete` without `confirm:true`.
pub fn state_key_confirm_required(key_id: &str) -> CommandError {
    CommandError::new(
        "STATE_KEY_CONFIRM_REQUIRED",
        format!(
            "deleting the state key {key_id} needs confirm:true: {STATE_KEY_DELETE_CONSEQUENCE}. Load and save those files again without encrypt first if you still need them"
        ),
    )
    .with_details(json!({"keyId": key_id}))
}

/// Spec 039 (R2): `keyDelete` of an id the keyring does not hold.
pub fn state_key_not_found(key_id: &str) -> CommandError {
    CommandError::new(
        "STATE_KEY_NOT_FOUND",
        format!("there is no state key {key_id} in this user's keyring (see state keyStatus)"),
    )
    .with_details(json!({"keyId": key_id}))
}

/// Spec 039 (R2): one state key as `keyStatus` shows it (never the key itself).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StateKeyInfo {
    pub key_id: String,
    /// The key new encrypted files are sealed with.
    pub current: bool,
}

/// Spec 039 (R2): the `keyStatus` answer. A keyring that does not answer is a report
/// (`available:false` with the reason), not an error.
pub fn state_key_status_report(
    key_source: &str,
    keys: Result<Vec<StateKeyInfo>, CommandError>,
) -> Value {
    let mut report = json!({
        "action": StateAction::KeyStatus.as_str(),
        "keySource": key_source,
        "label": STATE_KEY_LABEL,
        "warning": format!("state keyDelete removes a key for good: {STATE_KEY_DELETE_CONSEQUENCE}"),
    });
    match keys {
        Ok(keys) => {
            report["available"] = json!(true);
            report["present"] = json!(!keys.is_empty());
            report["current"] = json!(keys.iter().find(|key| key.current).map(|key| &key.key_id));
            report["keys"] = keys
                .iter()
                .map(|key| json!({"keyId": key.key_id, "current": key.current}))
                .collect();
        }
        Err(error) => {
            report["available"] = json!(false);
            report["present"] = Value::Null;
            report["current"] = Value::Null;
            report["keys"] = json!([]);
            report["reason"] = json!(error.message);
        }
    }
    report
}

/// Spec 039 (R2): the `keyDelete` answer.
pub fn state_key_delete_report(key_source: &str, key_id: &str) -> Value {
    json!({
        "action": StateAction::KeyDelete.as_str(),
        "deleted": true,
        "keyId": key_id,
        "keySource": key_source,
        "warning": format!("deleted: {STATE_KEY_DELETE_CONSEQUENCE}. The next encrypted save creates a new key"),
    })
}

fn bad_text(text: &str, max: usize) -> bool {
    text.len() > max || text.chars().any(char::is_control)
}

fn validate_state_contents(file: &StateFile) -> Result<(), String> {
    if file.cookies.len() > MAX_STATE_COOKIES {
        return Err(format!("more than {MAX_STATE_COOKIES} cookies"));
    }
    if file.origins.len() > MAX_STATE_ORIGINS {
        return Err(format!("more than {MAX_STATE_ORIGINS} origins"));
    }
    if file.local_storage_items() > MAX_STATE_ITEMS {
        return Err(format!("more than {MAX_STATE_ITEMS} localStorage items"));
    }
    for (index, cookie) in file.cookies.iter().enumerate() {
        let problem = if cookie.name.is_empty()
            || bad_text(&cookie.name, MAX_COOKIE_FIELD_BYTES)
            || cookie.name.contains([';', '=', ' '])
        {
            Some("name")
        } else if bad_text(&cookie.value, MAX_COOKIE_FIELD_BYTES) || cookie.value.contains(';') {
            Some("value")
        } else if normalize_domain_filter(&cookie.domain).is_err() {
            Some("domain")
        } else if !cookie.path.starts_with('/') || bad_text(&cookie.path, MAX_COOKIE_FIELD_BYTES) {
            Some("path")
        } else if cookie.expires.is_some_and(|expires| !expires.is_finite()) {
            Some("expires")
        } else {
            None
        };
        if let Some(field) = problem {
            return Err(format!("cookies[{index}] has an invalid {field}"));
        }
    }
    let mut seen = BTreeSet::new();
    for (index, origin) in file.origins.iter().enumerate() {
        match normalize_storage_origin(&origin.origin) {
            Ok(normalized) if normalized == origin.origin => {}
            _ => {
                return Err(format!(
                    "origins[{index}] must be a normalized http(s) origin (scheme://host[:port])"
                ));
            }
        }
        if !seen.insert(origin.origin.as_str()) {
            return Err(format!("origins[{index}] repeats an origin"));
        }
        if origin
            .local_storage
            .iter()
            .any(|item| item.name.is_empty() || item.name.len() > MAX_STORAGE_KEY_BYTES)
        {
            return Err(format!(
                "origins[{index}] has a localStorage name outside 1..={MAX_STORAGE_KEY_BYTES} bytes"
            ));
        }
    }
    Ok(())
}

/// Civil date of a day count since 1970-01-01 (Howard Hinnant's algorithm).
pub(crate) fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// `YYYY-MM-DDTHH:MM:SSZ` of a Unix time in milliseconds.
pub fn rfc3339_utc(unix_ms: u64) -> String {
    let seconds = (unix_ms / 1_000) as i64;
    let (year, month, day) = civil_from_days(seconds.div_euclid(86_400));
    let rest = seconds.rem_euclid(86_400);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3_600,
        rest % 3_600 / 60,
        rest % 60
    )
}

fn path_error(message: impl Into<String>) -> CommandError {
    CommandError::new("STATE_PATH_INVALID", message)
}

/// Syntax of the path alone (no file system): absolute, no `.`/`..`, a file name, bounded.
pub fn validate_state_path_syntax(path: &str) -> Result<(), CommandError> {
    if path.is_empty() || path.len() > MAX_STATE_PATH_BYTES || path.contains('\0') {
        return Err(path_error(format!(
            "path must be an absolute file path of 1..={MAX_STATE_PATH_BYTES} bytes"
        )));
    }
    let parsed = Path::new(path);
    if !parsed.is_absolute() {
        return Err(path_error(
            "path must be absolute (a state file holds credentials: name the file explicitly)",
        ));
    }
    if path.ends_with('/')
        || parsed.components().any(|component| {
            matches!(
                component,
                std::path::Component::ParentDir | std::path::Component::CurDir
            )
        })
        || path
            .split('/')
            .any(|segment| segment == "." || segment == "..")
    {
        return Err(path_error(
            "path must name a file without . or .. components",
        ));
    }
    Ok(())
}

/// Spec 033 (R3): a file name inside the `state` folder: 1..=128 bytes of
/// `[A-Za-z0-9._-]`, starting with a letter or digit, no `..`, ending in `.json`. No
/// separators, so it can never leave the folder.
pub fn validate_state_name(name: &str) -> Result<(), CommandError> {
    let valid = name.len() > ".json".len()
        && name.len() <= MAX_STATE_NAME_BYTES
        && name.as_bytes()[0].is_ascii_alphanumeric()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        && !name.contains("..")
        && name.ends_with(".json");
    if valid {
        Ok(())
    } else {
        Err(path_error(format!(
            "name must be a file name in the state folder: 1..={MAX_STATE_NAME_BYTES} letters, digits, '.', '_' or '-', starting with a letter or digit and ending in .json (no folders, no absolute paths, no ..)"
        )))
    }
}

/// Spec 033 (R3): the absolute path of `name` in the state folder `state_dir`.
pub fn state_name_path(state_dir: &Path, name: &str) -> Result<String, CommandError> {
    validate_state_name(name)?;
    Ok(state_dir.join(name).display().to_string())
}

/// The file `save`/`load` may use: explicit absolute path without `.`/`..`, an existing
/// parent folder, no symlink as last component, a regular file (`load`: existing; `save`:
/// absent unless `overwrite`) and outside `forbidden` (Nautaz artifacts, evidence and
/// profile folders). Returns the path with its parent canonicalized.
///
/// Spec 033 (R3): a file directly inside `state_dir` (the configured `state` folder,
/// itself under the artifacts base by default) is allowed whatever `forbidden` says;
/// `name` (MCP) is always resolved there.
pub fn check_state_path(
    path: &str,
    action: StateAction,
    overwrite: bool,
    forbidden: &[PathBuf],
    state_dir: Option<&Path>,
) -> Result<PathBuf, CommandError> {
    validate_state_path_syntax(path)?;
    let parsed = Path::new(path);
    let name = parsed
        .file_name()
        .ok_or_else(|| path_error("path must name a file"))?;
    let parent = parsed
        .parent()
        .ok_or_else(|| path_error("path must name a file inside a folder"))?;
    let parent = parent
        .canonicalize()
        .ok()
        .filter(|parent| parent.is_dir())
        .ok_or_else(|| path_error("the folder of path does not exist"))?;
    let resolved = parent.join(name);
    let in_state_dir = state_dir
        .map(|dir| dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf()))
        .is_some_and(|dir| dir == parent);
    for root in forbidden.iter().filter(|_| !in_state_dir) {
        let root = root.canonicalize().unwrap_or_else(|_| root.clone());
        if resolved.starts_with(&root) {
            return Err(path_error(format!(
                "path is inside a Nautaz folder ({}); keep state files out of artifacts, evidence and the profile",
                root.display()
            )));
        }
    }
    match std::fs::symlink_metadata(&resolved) {
        Ok(meta) if meta.file_type().is_symlink() => {
            Err(path_error("path is a symbolic link; name the real file"))
        }
        Ok(meta) if !meta.is_file() => Err(path_error("path is not a regular file")),
        Ok(_) if action == StateAction::Save && !overwrite => Err(CommandError::new(
            "STATE_EXISTS",
            "the state file already exists; pass overwrite:true to replace it",
        )),
        Ok(_) => Ok(resolved),
        Err(_) if action == StateAction::Load => Err(path_error("the state file does not exist")),
        Err(_) => Ok(resolved),
    }
}

/// What one `save`/`load` keeps after the domain filter and the spec 017 policy.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StateSelection {
    pub cookies: Vec<StateCookie>,
    pub origins: Vec<StateOrigin>,
    /// Cookies left out by reason (`domain`, `expired`, `deviceBound`, `sensitive`).
    pub cookies_skipped: BTreeMap<String, u32>,
    /// Origins left out by reason (`domain`, `sensitive`).
    pub origins_skipped: BTreeMap<String, u32>,
    pub policy: PolicySkips,
    pub origin_policy: PolicySkips,
}
impl StateSelection {
    pub fn local_storage_items(&self) -> usize {
        self.origins
            .iter()
            .map(|origin| origin.local_storage.len())
            .sum()
    }
    /// Non-blocking warnings: sensitive/device-bound skips and the risks of what is kept
    /// (`SOURCE_SIGNOUT_RISK`, `SENSITIVE_IMPORTED`), as `cookies import`.
    pub fn warnings(&self) -> Vec<ImportWarning> {
        let cookie_hosts: Vec<String> = self.cookies.iter().map(StateCookie::host).collect();
        let origin_hosts: Vec<String> = self.origins.iter().map(StateOrigin::host).collect();
        let mut warnings = import_warnings(
            cookie_hosts
                .iter()
                .chain(origin_hosts.iter())
                .map(String::as_str),
            &self.policy,
        );
        if !self.origin_policy.sensitive.is_empty() {
            let categories: Vec<SensitivityCategory> =
                self.origin_policy.sensitive.keys().copied().collect();
            let domains: BTreeSet<String> = self
                .origin_policy
                .sensitive
                .values()
                .flat_map(|bucket| bucket.domains.iter().cloned())
                .collect();
            let count: u32 = self
                .origin_policy
                .sensitive
                .values()
                .map(|bucket| bucket.count)
                .sum();
            let names: Vec<&str> = categories.iter().map(|c| c.as_str()).collect();
            warnings.push(ImportWarning {
                code: SENSITIVE_SKIPPED.into(),
                message: format!(
                    "the localStorage of {count} origins of sensitive sites ({}) was left out; only if the user \
                     explicitly asks, repeat with allowSensitive:[\"{}\"] (or allowSensitive:true)",
                    domains.iter().cloned().collect::<Vec<_>>().join(", "),
                    names.join("\",\"")
                ),
                categories,
                domains: domains.into_iter().collect(),
                count: Some(count),
            });
        }
        warnings
    }
    /// Counts of the response (never values or cookie names).
    pub fn report(&self) -> Value {
        let mut sensitive = self.policy.sensitive_counts();
        for (category, count) in self.origin_policy.sensitive_counts() {
            *sensitive.entry(category).or_default() += count;
        }
        json!({
            "cookies": self.cookies.len(),
            "origins": self.origins.len(),
            "localStorageItems": self.local_storage_items(),
            "skipped": {"cookies": self.cookies_skipped, "origins": self.origins_skipped},
            "sensitiveSkipped": sensitive,
            "warnings": self.warnings(),
            "values": "never-returned",
        })
    }
}

/// The `status.cookieSessions` entry of a `state load` (`source:"stateFile"`, the file
/// name as profile); `cookies clear session:<id>` removes exactly `keys`.
pub fn state_cookie_session(
    id: String,
    path: &Path,
    query: &StateQuery,
    keys: Vec<CookieKey>,
    now_unix_ms: u64,
) -> CookieSession {
    let file = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let folder = path.parent().map(|dir| dir.display().to_string());
    let count = keys.len() as u32;
    CookieSession {
        id,
        source: Some("stateFile".into()),
        browser: None,
        user_data_dir: folder.clone(),
        profile: file.clone(),
        domains: (!query.all_domains()).then(|| query.domain_filters().unwrap_or_default()),
        all_domains: query.all_domains(),
        include_session: true,
        imported_at: now_unix_ms,
        imported: count,
        cookies: count,
        resolved_from: ResolvedFrom {
            browser: None,
            user_data_dir: folder,
            profile: file,
            via: SourceVia::StateFile,
        },
        local_storage: None,
        session_storage: None,
        keys,
        storage_keys: Vec::new(),
    }
}

/// Apply the domain filter (`domains` or `allDomains:true`) and the cookie policy of spec
/// 017 to cookies and origins. Expired cookies are dropped.
pub fn select_state(
    cookies: Vec<StateCookie>,
    origins: Vec<StateOrigin>,
    query: &StateQuery,
    now_unix_ms: u64,
) -> Result<StateSelection, CommandError> {
    let filters = if query.all_domains() {
        None
    } else {
        Some(query.domain_filters()?)
    };
    let allowance = query.sensitive_allowance()?;
    let mut selection = StateSelection::default();
    let skip = |map: &mut BTreeMap<String, u32>, reason: &str| {
        *map.entry(reason.to_string()).or_default() += 1;
    };
    for cookie in cookies {
        if cookie
            .expires
            .is_some_and(|expires| expires >= 0.0 && expires * 1_000.0 <= now_unix_ms as f64)
        {
            skip(&mut selection.cookies_skipped, "expired");
            continue;
        }
        if let Some(filters) = &filters
            && !cookie_matches_any(&cookie.domain, filters)
        {
            skip(&mut selection.cookies_skipped, "domain");
            continue;
        }
        let host = cookie.host();
        let verdict = cookie_verdict(&cookie.name, &host, &allowance);
        if let Some(reason) = selection.policy.record(&verdict, &host) {
            skip(&mut selection.cookies_skipped, reason);
            continue;
        }
        selection.cookies.push(cookie);
    }
    for origin in origins {
        let host = origin.host();
        if let Some(filters) = &filters
            && !filters
                .iter()
                .any(|filter| cookie_domain_matches(&host, filter))
        {
            skip(&mut selection.origins_skipped, "domain");
            continue;
        }
        if let Some(site) = classify_host(&host)
            && !allowance.allows(site.category)
        {
            selection
                .origin_policy
                .record(&CookieVerdict::Sensitive(site), &host);
            skip(&mut selection.origins_skipped, SKIP_SENSITIVE);
            continue;
        }
        selection.origins.push(origin);
    }
    Ok(selection)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static NEXT: AtomicU32 = AtomicU32::new(0);

    fn temp_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "nautaz-s027-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir.canonicalize().unwrap()
    }

    fn code(result: Result<PathBuf, CommandError>) -> String {
        result.map(|_| "OK".to_string()).unwrap_or_else(|e| e.code)
    }

    fn query(value: Value) -> Result<StateQuery, CommandError> {
        let query: StateQuery = serde_json::from_value(value)
            .map_err(|error| CommandError::invalid_argument(error.to_string()))?;
        query.validate()?;
        Ok(query)
    }

    fn cookie(name: &str, domain: &str, value: &str) -> StateCookie {
        StateCookie {
            name: name.into(),
            value: value.into(),
            domain: domain.into(),
            path: "/".into(),
            expires: None,
            http_only: true,
            secure: true,
            same_site: StateSameSite::Lax,
        }
    }

    fn origin(origin: &str, items: &[(&str, &str)]) -> StateOrigin {
        StateOrigin {
            origin: origin.into(),
            local_storage: items
                .iter()
                .map(|(name, value)| StateItem {
                    name: (*name).into(),
                    value: (*value).into(),
                })
                .collect(),
        }
    }

    #[test]
    fn s027_r5_state_path_rules() {
        let root = temp_dir();
        let artifacts = root.join("artifacts");
        let profile = root.join("profile");
        std::fs::create_dir_all(&artifacts).unwrap();
        std::fs::create_dir_all(&profile).unwrap();
        let forbidden = vec![artifacts.clone(), profile.clone()];
        let save = |path: &str, overwrite: bool| {
            check_state_path(path, StateAction::Save, overwrite, &forbidden, None)
        };
        let load = |path: &str| check_state_path(path, StateAction::Load, false, &forbidden, None);
        let file = root.join("tienda.json");
        let file_text = file.to_str().unwrap();
        // A new file in an existing folder.
        assert_eq!(save(file_text, false).unwrap(), file);
        // Relative, `.`/`..`, empty, NUL, a folder.
        for bad in [
            "tienda.json",
            "./tienda.json",
            "",
            &format!("{}/../tienda.json", root.display()),
            &format!("{}/./tienda.json", root.display()),
            &format!("{}/a\0b.json", root.display()),
            &format!("{}/", root.display()),
        ] {
            assert_eq!(code(save(bad, false)), "STATE_PATH_INVALID", "{bad:?}");
        }
        assert_eq!(code(save(&"/x".repeat(3000), false)), "STATE_PATH_INVALID");
        // Missing parent folder.
        let missing = root.join("missing").join("tienda.json");
        assert_eq!(
            code(save(missing.to_str().unwrap(), false)),
            "STATE_PATH_INVALID"
        );
        // Inside the artifacts or the profile folder (also through a symlinked parent).
        for inside in [artifacts.join("state.json"), profile.join("state.json")] {
            assert_eq!(
                code(save(inside.to_str().unwrap(), false)),
                "STATE_PATH_INVALID"
            );
        }
        #[cfg(unix)]
        {
            let alias = root.join("alias");
            std::os::unix::fs::symlink(&artifacts, &alias).unwrap();
            assert_eq!(
                code(save(alias.join("state.json").to_str().unwrap(), false)),
                "STATE_PATH_INVALID"
            );
        }
        // Existing file: STATE_EXISTS unless overwrite.
        std::fs::write(&file, b"{}").unwrap();
        assert_eq!(code(save(file_text, false)), "STATE_EXISTS");
        assert_eq!(save(file_text, true).unwrap(), file);
        assert_eq!(load(file_text).unwrap(), file);
        // A symlink as last component, for save and load.
        #[cfg(unix)]
        {
            let link = root.join("link.json");
            std::os::unix::fs::symlink(&file, &link).unwrap();
            assert_eq!(
                code(save(link.to_str().unwrap(), true)),
                "STATE_PATH_INVALID"
            );
            assert_eq!(code(load(link.to_str().unwrap())), "STATE_PATH_INVALID");
        }
        // Load: missing file or a folder.
        assert_eq!(
            code(load(root.join("nope.json").to_str().unwrap())),
            "STATE_PATH_INVALID"
        );
        assert_eq!(
            code(load(artifacts.to_str().unwrap())),
            "STATE_PATH_INVALID"
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn s027_state_format_roundtrip_and_version_check() {
        assert_eq!(rfc3339_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(rfc3339_utc(1_796_551_200_000), "2026-12-06T10:00:00Z");
        assert_eq!(rfc3339_utc(951_782_400_999), "2000-02-29T00:00:00Z");
        let mut session = cookie("sid", ".tienda.example.test", "s3cr3t-value");
        session.expires = Some(1_900_000_000.0);
        let file = StateFile::new(
            1_796_551_200_000,
            "0.1.6",
            vec![session, cookie("theme", "tienda.example.test", "dark")],
            vec![origin(
                "https://tienda.example.test",
                &[("cart", "[1,2]"), ("auth_token", "tok-123456")],
            )],
        );
        assert_eq!(file.format, STATE_FORMAT);
        assert_eq!(file.created_at, "2026-12-06T10:00:00Z");
        assert_eq!(file.nautaz_version, "0.1.6");
        assert_eq!(file.local_storage_items(), 2);
        let bytes = file.to_bytes();
        let text = String::from_utf8(bytes.clone()).unwrap();
        assert!(text.contains("\"format\": \"nautaz.state/v1\""));
        assert!(text.contains("\"localStorage\""));
        assert!(text.contains("\"httpOnly\": true"));
        assert!(text.contains("\"sameSite\": \"lax\""));
        assert_eq!(parse_state_file(&bytes).unwrap(), file);
        // Debug never prints values.
        let debug = format!("{file:?}");
        assert!(!debug.contains("s3cr3t-value") && !debug.contains("tok-123456"));
        // Version and shape.
        let mut value: Value = serde_json::from_slice(&bytes).unwrap();
        value["format"] = json!("nautaz.state/v2");
        let error = parse_state_file(value.to_string().as_bytes()).unwrap_err();
        assert_eq!(error.code, "STATE_FORMAT");
        assert!(error.message.contains("nautaz.state/v2"));
        for bad in [
            b"not json".to_vec(),
            b"[]".to_vec(),
            json!({"format": STATE_FORMAT}).to_string().into_bytes(),
            {
                let mut v: Value = serde_json::from_slice(&bytes).unwrap();
                v["extra"] = json!(1);
                v.to_string().into_bytes()
            },
            {
                let mut v: Value = serde_json::from_slice(&bytes).unwrap();
                v["origins"][0]["origin"] = json!("https://tienda.example.test/path");
                v.to_string().into_bytes()
            },
            {
                let mut v: Value = serde_json::from_slice(&bytes).unwrap();
                v["cookies"][0]["name"] = json!("");
                v.to_string().into_bytes()
            },
            {
                let mut v: Value = serde_json::from_slice(&bytes).unwrap();
                v["cookies"][0]["domain"] = json!("bad domain");
                v.to_string().into_bytes()
            },
            {
                let mut v: Value = serde_json::from_slice(&bytes).unwrap();
                v["cookies"][0]["path"] = json!("relative");
                v.to_string().into_bytes()
            },
            {
                let mut v: Value = serde_json::from_slice(&bytes).unwrap();
                v["cookies"][0]["value"] = json!("line\nbreak");
                v.to_string().into_bytes()
            },
            {
                let mut v: Value = serde_json::from_slice(&bytes).unwrap();
                let first = v["origins"][0].clone();
                v["origins"].as_array_mut().unwrap().push(first);
                v.to_string().into_bytes()
            },
        ] {
            let error = parse_state_file(&bad).unwrap_err();
            assert_eq!(
                error.code,
                "STATE_FORMAT",
                "{}",
                String::from_utf8_lossy(&bad)
            );
            assert!(!error.message.contains("s3cr3t-value"));
            assert!(!error.message.contains("tok-123456"));
        }
        let too_big = vec![b' '; MAX_STATE_FILE_BYTES as usize + 1];
        assert_eq!(parse_state_file(&too_big).unwrap_err().code, "STATE_FORMAT");
    }

    // Unix paths and sockets; on Windows they are not absolute (spec 034).
    #[cfg(unix)]
    #[test]
    fn s027_r7_state_load_is_a_clearable_cookie_session() {
        let load = query(
            json!({"space":"s","action":"load","path":"/home/me/.auth/tienda.json",
            "domains":["tienda.example.test"]}),
        )
        .unwrap();
        let keys = vec![CookieKey {
            name: "sid".into(),
            domain: ".tienda.example.test".into(),
            path: "/".into(),
        }];
        let session = state_cookie_session(
            "id-1".into(),
            Path::new("/home/me/.auth/tienda.json"),
            &load,
            keys.clone(),
            42,
        );
        assert_eq!(session.keys, keys);
        assert_eq!(session.imported, 1);
        assert_eq!(session.cookies, 1);
        assert_eq!(session.resolved_from.via, SourceVia::StateFile);
        let wire = serde_json::to_value(&session).unwrap();
        assert_eq!(wire["source"], "stateFile");
        assert_eq!(wire["profile"], "tienda.json");
        assert_eq!(wire["resolvedFrom"]["via"], "stateFile");
        assert_eq!(wire["domains"], json!(["tienda.example.test"]));
        assert_eq!(wire["importedAt"], 42);
        assert_eq!(wire["userDataDir"], "/home/me/.auth");
        assert!(wire.get("keys").is_none() && wire.get("browser").is_none());
        // Registered like an import: clear by session removes it.
        let mut sessions = CookieSessions::default();
        sessions.upsert(session).unwrap();
        assert!(sessions.remove("id-1").is_some());
    }

    // Unix paths and sockets; on Windows they are not absolute (spec 034).
    #[cfg(unix)]
    #[test]
    fn s027_r6_state_applies_cookie_policy_and_domains_required() {
        // Domains are required in save and load (domains or allDomains:true, not both).
        let base = json!({"space":"s","action":"save","path":"/tmp/x.json"});
        assert!(query(base.clone()).is_err());
        let mut both = base.clone();
        both["domains"] = json!(["tienda.example.test"]);
        both["allDomains"] = json!(true);
        assert!(query(both).is_err());
        let mut empty = base.clone();
        empty["domains"] = json!([]);
        assert!(query(empty).is_err());
        let mut ok = base.clone();
        ok["domains"] = json!(["tienda.example.test"]);
        let save = query(ok.clone()).unwrap();
        assert!(save.requires_lease());
        let mut load = ok.clone();
        load["action"] = json!("load");
        assert!(query(load.clone()).is_ok());
        load["overwrite"] = json!(true);
        assert!(query(load).is_err(), "overwrite is a save option");
        let mut relative = ok.clone();
        relative["path"] = json!("x.json");
        assert!(query(relative).is_err());
        let mut space = ok.clone();
        space["space"] = json!("");
        assert!(query(space).is_err());
        let mut unknown = ok.clone();
        unknown["allowSensitive"] = json!(["nope"]);
        assert!(query(unknown).is_err());

        let cookies = vec![
            cookie("sid", ".tienda.example.test", "v1"),
            cookie("cf_clearance", ".tienda.example.test", "v2"),
            cookie("__cf_bm", "tienda.example.test", "v3"),
            cookie("SID", ".google.com", "v4"),
            cookie("other", "otro.example.test", "v5"),
            {
                let mut old = cookie("old", "tienda.example.test", "v6");
                old.expires = Some(10.0);
                old
            },
        ];
        let origins = vec![
            origin("https://tienda.example.test", &[("cart", "1")]),
            origin("https://accounts.google.com", &[("g", "1")]),
            origin("https://otro.example.test", &[("x", "1")]),
        ];
        let now = 1_796_551_200_000;
        // Only the requested domains; device-bound never; expired dropped.
        let selection = select_state(cookies.clone(), origins.clone(), &save, now).unwrap();
        let names: Vec<&str> = selection.cookies.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, vec!["sid"]);
        assert_eq!(selection.cookies_skipped["deviceBound"], 2);
        assert_eq!(selection.cookies_skipped["domain"], 2);
        assert_eq!(selection.cookies_skipped["expired"], 1);
        assert_eq!(selection.origins.len(), 1);
        assert_eq!(selection.origins_skipped["domain"], 2);
        assert_eq!(selection.local_storage_items(), 1);
        let codes: Vec<String> = selection.warnings().into_iter().map(|w| w.code).collect();
        assert_eq!(codes, vec![DEVICE_BOUND_SKIPPED.to_string()]);
        // allDomains: sensitive sites (Google) stay out unless allowSensitive; device-bound
        // cookies never, even with allowSensitive:true.
        let all =
            query(json!({"space":"s","action":"load","path":"/tmp/x.json","allDomains":true}))
                .unwrap();
        let selection = select_state(cookies.clone(), origins.clone(), &all, now).unwrap();
        let names: Vec<&str> = selection.cookies.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, vec!["sid", "other"]);
        assert_eq!(selection.cookies_skipped["sensitive"], 1);
        assert_eq!(selection.origins_skipped["sensitive"], 1);
        assert_eq!(selection.origins.len(), 2);
        let codes: Vec<String> = selection.warnings().into_iter().map(|w| w.code).collect();
        assert!(codes.contains(&SENSITIVE_SKIPPED.to_string()), "{codes:?}");
        assert!(!codes.contains(&SOURCE_SIGNOUT_RISK.to_string()));
        let opted = query(json!({"space":"s","action":"load","path":"/tmp/x.json",
            "allDomains":true,"allowSensitive":true}))
        .unwrap();
        let selection = select_state(cookies, origins, &opted, now).unwrap();
        let names: Vec<&str> = selection.cookies.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, vec!["sid", "SID", "other"]);
        assert_eq!(selection.cookies_skipped["deviceBound"], 2);
        assert_eq!(selection.origins.len(), 3);
        let codes: Vec<String> = selection.warnings().into_iter().map(|w| w.code).collect();
        assert!(
            codes.contains(&SOURCE_SIGNOUT_RISK.to_string()),
            "{codes:?}"
        );
        // The report carries counts, never values or cookie names.
        let report = selection.report();
        assert_eq!(report["cookies"], 3);
        assert_eq!(report["origins"], 3);
        assert_eq!(report["localStorageItems"], 3);
        assert_eq!(report["skipped"]["cookies"]["deviceBound"], 2);
        let text = report.to_string();
        for value in ["v1", "v2", "v4", "cf_clearance\":"] {
            assert!(!text.contains(&format!("\"{value}\"")), "{text}");
        }
    }

    #[test]
    fn s033_r2_encrypt_is_a_save_option_and_the_envelope_shape_is_checked() {
        // encrypt only on save; load detects the format.
        let save = query(json!({"space":"s","action":"save","name":"tienda.json",
            "domains":["tienda.example.test"],"encrypt":true}))
        .unwrap();
        assert!(save.encrypt());
        assert!(
            query(json!({"space":"s","action":"load","name":"tienda.json",
            "domains":["tienda.example.test"],"encrypt":true}))
            .is_err()
        );
        // A new envelope: header in clear, no key material, v2 id.
        let mut envelope = StateEnvelope::new(
            1_796_551_200_000,
            "0.3.0",
            "6f1c3a2e-0d4b-4c49-9a59-2b1d8f6c7e10",
            "AAECAwQFBgcICQoL",
        );
        envelope.ciphertext = "c2VhbGVkIGJ5dGVz".into();
        assert_eq!(envelope.format, STATE_FORMAT_ENCRYPTED);
        assert_eq!(envelope.encryption.algorithm, STATE_CIPHER);
        assert_eq!(envelope.encryption.key_source, STATE_KEY_SOURCE);
        let bytes = envelope.to_bytes();
        let text = String::from_utf8(bytes.clone()).unwrap();
        assert!(text.contains("\"format\": \"nautaz.state/v2\""), "{text}");
        assert!(text.contains("\"keyId\""), "{text}");
        assert_eq!(
            parse_state_document(&bytes).unwrap(),
            StateDocument::Encrypted(envelope.clone())
        );
        // The associated data covers every header field, never the ciphertext.
        let aad = envelope.aad();
        let mut changed = envelope.clone();
        changed.ciphertext = "b3RoZXI=".into();
        assert_eq!(changed.aad(), aad);
        for edit in [
            |e: &mut StateEnvelope| e.created_at = "2027-01-01T00:00:00Z".into(),
            |e: &mut StateEnvelope| e.nautaz_version = "9.9.9".into(),
            |e: &mut StateEnvelope| e.encryption.key_id = "other".into(),
            |e: &mut StateEnvelope| e.encryption.nonce = "BBECAwQFBgcICQoL".into(),
        ] {
            let mut copy = envelope.clone();
            edit(&mut copy);
            assert_ne!(copy.aad(), aad);
        }
        // Debug shows no ciphertext.
        assert!(!format!("{envelope:?}").contains("c2VhbGVk"));
        // A plain v1 document still parses as before.
        let plain = StateFile::new(0, "0.3.0", vec![cookie("a", "x.test", "v")], vec![]);
        assert_eq!(
            parse_state_document(&plain.to_bytes()).unwrap(),
            StateDocument::Plain(plain)
        );
        // Shape problems of the envelope are STATE_FORMAT.
        let good: Value = serde_json::from_slice(&bytes).unwrap();
        let broken = |path: &[&str], value: Value| {
            let mut v = good.clone();
            let mut slot = &mut v;
            for key in &path[..path.len() - 1] {
                slot = &mut slot[*key];
            }
            slot[path[path.len() - 1]] = value;
            v.to_string().into_bytes()
        };
        for bad in [
            broken(&["encryption", "algorithm"], json!("AES-128-CBC")),
            broken(&["encryption", "keySource"], json!("file")),
            broken(&["encryption", "keyId"], json!("bad id/../x")),
            broken(&["encryption", "keyId"], json!("")),
            broken(&["encryption", "nonce"], json!("short")),
            broken(&["encryption", "nonce"], json!("AAECAwQFBgcICQoLDA==")),
            broken(&["ciphertext"], json!("not base64!")),
            broken(&["ciphertext"], json!("")),
            broken(&["createdAt"], json!("line\nbreak")),
            broken(&["extra"], json!(1)),
            json!({"format": STATE_FORMAT_ENCRYPTED})
                .to_string()
                .into_bytes(),
        ] {
            let error = parse_state_document(&bad).unwrap_err();
            assert_eq!(
                error.code,
                "STATE_FORMAT",
                "{}",
                String::from_utf8_lossy(&bad)
            );
        }
        // Errors of the encrypted path name the cause and carry no key material.
        let invalid = state_file_invalid();
        assert_eq!(invalid.code, "STATE_FILE_INVALID");
        let missing = state_key_unavailable("k-1", "the Secret Service is not running");
        assert_eq!(missing.code, "STATE_KEY_UNAVAILABLE");
        assert!(missing.message.contains("Secret Service is not running"));
        assert!(missing.message.contains("k-1"));
        assert_eq!(missing.details.unwrap()["keyId"], "k-1");
        assert!(valid_state_key_id("6f1c3a2e-0d4b-4c49-9a59-2b1d8f6c7e10"));
        assert!(!valid_state_key_id(&"a".repeat(65)));
    }

    #[test]
    fn s033_r3_state_name_rules() {
        // Exactly one of path or name.
        assert!(
            query(json!({"space":"s","action":"save","name":"tienda.json","allDomains":true}))
                .is_ok()
        );
        assert!(query(json!({"space":"s","action":"save","allDomains":true})).is_err());
        for good in ["tienda.json", "a.json", "Tienda_2026-12.json", "x.y.json"] {
            assert!(validate_state_name(good).is_ok(), "{good}");
        }
        for bad in [
            "",
            ".json",
            ".hidden.json",
            "-x.json",
            "tienda",
            "tienda.txt",
            "../tienda.json",
            "a/b.json",
            "a\\b.json",
            "/abs.json",
            "a..json",
            "espa ce.json",
            "ñ.json",
            "a\0.json",
            &format!("{}.json", "a".repeat(MAX_STATE_NAME_BYTES)),
        ] {
            let error = validate_state_name(bad).unwrap_err();
            assert_eq!(error.code, "STATE_PATH_INVALID", "{bad:?}");
            assert!(
                query(json!({"space":"s","action":"load","name":bad,"allDomains":true})).is_err(),
                "{bad:?}"
            );
        }
        // The name resolves inside the state folder, which may sit under a forbidden root
        // (the artifacts base): files directly in it are allowed, nothing else is.
        let root = temp_dir();
        let artifacts = root.join("artifacts");
        let state_dir = artifacts.join("state");
        std::fs::create_dir_all(&state_dir).unwrap();
        std::fs::create_dir_all(state_dir.join("nested")).unwrap();
        let forbidden = vec![artifacts.clone()];
        let path = state_name_path(&state_dir, "tienda.json").unwrap();
        assert_eq!(
            check_state_path(
                &path,
                StateAction::Save,
                false,
                &forbidden,
                Some(&state_dir)
            )
            .unwrap(),
            state_dir.join("tienda.json")
        );
        // Without the state folder exception the artifacts base still refuses it.
        assert_eq!(
            check_state_path(&path, StateAction::Save, false, &forbidden, None)
                .unwrap_err()
                .code,
            "STATE_PATH_INVALID"
        );
        // A sub-folder of the state folder or another artifact folder stays forbidden.
        let nested = state_dir.join("nested").join("x.json");
        assert_eq!(
            check_state_path(
                nested.to_str().unwrap(),
                StateAction::Save,
                false,
                &forbidden,
                Some(&state_dir)
            )
            .unwrap_err()
            .code,
            "STATE_PATH_INVALID"
        );
        assert!(state_name_path(&state_dir, "../x.json").is_err());
        // A symlink named like a state file is refused (no escaping through a link).
        #[cfg(unix)]
        {
            let outside = root.join("outside.json");
            std::fs::write(&outside, b"{}").unwrap();
            std::os::unix::fs::symlink(&outside, state_dir.join("link.json")).unwrap();
            let link = state_name_path(&state_dir, "link.json").unwrap();
            assert_eq!(
                check_state_path(
                    &link,
                    StateAction::Load,
                    false,
                    &forbidden,
                    Some(&state_dir)
                )
                .unwrap_err()
                .code,
                "STATE_PATH_INVALID"
            );
        }
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn s039_r2_key_actions_take_no_space_and_delete_needs_an_id_and_confirm() {
        // keyStatus: no space, no file, no domains; never gated by a lease.
        let status = query(json!({"action":"keyStatus"})).unwrap();
        assert_eq!(status.action, StateAction::KeyStatus);
        assert!(status.action.is_key());
        assert!(!status.requires_lease());
        assert_eq!(status.space(), None);
        for extra in [
            json!({"space":"s"}),
            json!({"name":"t.json"}),
            json!({"path":"/tmp/t.json"}),
            json!({"allDomains":true}),
            json!({"domains":["tienda.example.test"]}),
            json!({"encrypt":true}),
            json!({"overwrite":true}),
            json!({"lease":"t"}),
            json!({"keyId":"0123abcd"}),
            json!({"confirm":true}),
        ] {
            let mut bad = json!({"action":"keyStatus"});
            for (key, value) in extra.as_object().unwrap() {
                bad[key] = value.clone();
            }
            assert_eq!(
                query(bad.clone()).unwrap_err().code,
                "INVALID_ARGUMENT",
                "{bad}"
            );
        }
        // keyDelete: an explicit key id and confirm:true; without confirm the error warns
        // that the files encrypted with that key become unreadable.
        let delete =
            query(json!({"action":"keyDelete","keyId":"0123abcd","confirm":true})).unwrap();
        assert_eq!(delete.key_id.as_deref(), Some("0123abcd"));
        assert!(!delete.requires_lease());
        let error = query(json!({"action":"keyDelete","keyId":"0123abcd"})).unwrap_err();
        assert_eq!(error.code, "STATE_KEY_CONFIRM_REQUIRED");
        assert!(
            error.message.contains("cannot be opened"),
            "{}",
            error.message
        );
        assert_eq!(error.details.as_ref().unwrap()["keyId"], "0123abcd");
        assert_eq!(
            query(json!({"action":"keyDelete","keyId":"0123abcd","confirm":false}))
                .unwrap_err()
                .code,
            "STATE_KEY_CONFIRM_REQUIRED"
        );
        for bad in [
            json!({"action":"keyDelete","confirm":true}),
            json!({"action":"keyDelete","keyId":"","confirm":true}),
            json!({"action":"keyDelete","keyId":"../x","confirm":true}),
            json!({"action":"keyDelete","keyId":"a".repeat(65),"confirm":true}),
            json!({"action":"keyDelete","keyId":"0123abcd","confirm":true,"space":"s"}),
            json!({"action":"keyDelete","keyId":"0123abcd","confirm":true,"name":"t.json"}),
        ] {
            assert_eq!(
                query(bad.clone()).unwrap_err().code,
                "INVALID_ARGUMENT",
                "{bad}"
            );
        }
        // save/load still need a space; keyId and confirm are key options only.
        assert!(query(json!({"action":"save","name":"t.json","allDomains":true})).is_err());
        assert!(
            query(json!({"space":"s","action":"save","name":"t.json","allDomains":true,"confirm":true}))
                .is_err()
        );
        assert!(
            query(json!({"space":"s","action":"load","name":"t.json","allDomains":true,"keyId":"0123abcd"}))
                .is_err()
        );
        let save =
            query(json!({"space":"s","action":"save","name":"t.json","allDomains":true})).unwrap();
        assert_eq!(save.space(), Some("s"));
        assert!(!save.action.is_key());
    }

    #[test]
    fn s039_r2_key_reports_name_ids_never_key_material() {
        let report = state_key_status_report(
            "test-keyring",
            Ok(vec![StateKeyInfo {
                key_id: "0123abcd".into(),
                current: true,
            }]),
        );
        assert_eq!(report["action"], "keyStatus");
        assert_eq!(report["keySource"], "test-keyring");
        assert_eq!(report["available"], true);
        assert_eq!(report["present"], true);
        assert_eq!(report["current"], "0123abcd");
        assert_eq!(report["keys"][0]["keyId"], "0123abcd");
        assert_eq!(report["label"], STATE_KEY_LABEL);
        assert!(report["warning"].as_str().unwrap().contains("keyDelete"));
        // No key yet: present false, current null.
        let empty = state_key_status_report("secret-service", Ok(vec![]));
        assert_eq!(empty["present"], false);
        assert!(empty["current"].is_null());
        assert_eq!(empty["keys"], json!([]));
        // The store did not answer: a report (not an error) with the reason.
        let down = state_key_status_report(
            "secret-service",
            Err(CommandError::new("STATE_KEY_UNAVAILABLE", "no session bus")),
        );
        assert_eq!(down["available"], false);
        assert!(down["present"].is_null());
        assert!(down["reason"].as_str().unwrap().contains("no session bus"));
        // Delete: names the id and the consequence.
        let deleted = state_key_delete_report("test-keyring", "0123abcd");
        assert_eq!(deleted["action"], "keyDelete");
        assert_eq!(deleted["deleted"], true);
        assert_eq!(deleted["keyId"], "0123abcd");
        assert!(
            deleted["warning"]
                .as_str()
                .unwrap()
                .contains("cannot be opened")
        );
        let missing = state_key_not_found("0123abcd");
        assert_eq!(missing.code, "STATE_KEY_NOT_FOUND");
        assert_eq!(missing.details.as_ref().unwrap()["keyId"], "0123abcd");
    }
}
