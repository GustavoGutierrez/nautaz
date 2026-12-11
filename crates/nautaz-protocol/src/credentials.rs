//! Spec 052: the credential vault model (pure).
//!
//! - C01: a credential (name, origins, username, password, optional TOTP, optional login
//!   recipe, note) and its validation; the vault document sealed by `nautaz-import`.
//! - C03/C04: only `credentials list` exists over the daemon; the list view has no values.
//! - C05: login form detection from the fields a page probe reports.
//! - C06: origin binding (exact origin or a one-label `*.` wildcard, default ports).
//! - C08: the `login` result and `LOGIN_NOT_VERIFIED`.
//! - C09: TOTP parameters, base32 and the RFC 4226 truncation (the HMAC lives in
//!   `nautaz-import`, next to the other crypto).
//! - C10: `policy credentials` (`deny` by default, never over MCP).
//!
//! No value (username, password, TOTP secret) reaches `Debug`, errors or list views.

use super::*;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use zeroize::Zeroize;

/// Format of the sealed vault file (`<config>/credentials.json`).
pub const CREDENTIALS_FORMAT: &str = "nautaz.credentials/v1";
/// Key derivation from the per-user state key (domain separation from state files).
pub const CREDENTIALS_KDF: &str = "HKDF-SHA256";
/// `info` of the HKDF expansion: binds the derived key to this purpose and version.
pub const CREDENTIALS_KDF_INFO: &str = "nautaz.credentials/v1 vault key";
pub const MAX_CREDENTIAL_NAME_CHARS: usize = 64;
pub const MAX_CREDENTIALS: usize = 256;
pub const MAX_CREDENTIAL_ORIGINS: usize = 16;
pub const MAX_CREDENTIAL_USERNAME_CHARS: usize = 512;
pub const MAX_CREDENTIAL_NOTE_CHARS: usize = 1_000;
pub const DEFAULT_LOGIN_TIMEOUT_MS: u64 = 15_000;
pub const MIN_LOGIN_TIMEOUT_MS: u64 = 1_000;
pub const MAX_LOGIN_TIMEOUT_MS: u64 = 60_000;
/// Longest page error text a `LOGIN_NOT_VERIFIED` carries.
pub const MAX_LOGIN_PAGE_ERROR_CHARS: usize = 300;
pub const DEFAULT_TOTP_DIGITS: u32 = 6;
pub const DEFAULT_TOTP_PERIOD: u64 = 30;
/// Shortest TOTP key accepted (80 bits, the common authenticator size).
pub const MIN_TOTP_SECRET_BYTES: usize = 10;
pub const MAX_TOTP_SECRET_BYTES: usize = 128;
/// C03: the only `credentials` action the daemon answers. Adding, editing and removing
/// exist only in the CLI (`nautaz credentials`) and the window's settings.
pub const CREDENTIALS_DAEMON_ACTIONS: [&str; 1] = ["list"];
/// C03: actions of the user's CLI (never daemon commands).
pub const CREDENTIALS_CLI_ACTIONS: [&str; 4] = ["add", "edit", "remove", "list"];

pub fn credentials_action_over_daemon(action: &str) -> bool {
    CREDENTIALS_DAEMON_ACTIONS.contains(&action)
}

// ---------------------------------------------------------------------------------------
// Values
// ---------------------------------------------------------------------------------------

/// A secret string: serialized as is (only inside the sealed vault), never in `Debug`,
/// wiped on drop.
#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(transparent)]
pub struct SecretText(String);
impl SecretText {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }
    pub fn expose(&self) -> &str {
        &self.0
    }
}
impl std::fmt::Debug for SecretText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("[redacted]")
    }
}
impl Drop for SecretText {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

/// C09: HMAC of the TOTP (RFC 6238).
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum TotpAlgorithm {
    #[default]
    Sha1,
    Sha256,
    Sha512,
}
impl TotpAlgorithm {
    pub const ALL: [Self; 3] = [Self::Sha1, Self::Sha256, Self::Sha512];
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Sha1 => "sha1",
            Self::Sha256 => "sha256",
            Self::Sha512 => "sha512",
        }
    }
    pub fn parse(value: &str) -> Result<Self, CommandError> {
        Self::ALL
            .into_iter()
            .find(|algorithm| algorithm.as_str() == value.to_ascii_lowercase())
            .ok_or_else(|| {
                CommandError::invalid_argument(format!(
                    "totp algorithm must be sha1, sha256 or sha512, got {value:?}"
                ))
            })
    }
}

fn default_totp_digits() -> u32 {
    DEFAULT_TOTP_DIGITS
}
fn default_totp_period() -> u64 {
    DEFAULT_TOTP_PERIOD
}

/// C09: an optional second factor: a base32 key and the RFC 6238 parameters.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TotpConfig {
    /// Base32 (RFC 4648), as authenticator apps show it.
    pub secret: SecretText,
    #[serde(default)]
    pub algorithm: TotpAlgorithm,
    #[serde(default = "default_totp_digits")]
    pub digits: u32,
    /// Seconds per code.
    #[serde(default = "default_totp_period")]
    pub period: u64,
}
impl TotpConfig {
    pub fn validate(&self) -> Result<(), CommandError> {
        if !(6..=8).contains(&self.digits) {
            return Err(CommandError::invalid_argument("totp digits must be 6..=8"));
        }
        if !(15..=300).contains(&self.period) {
            return Err(CommandError::invalid_argument(
                "totp period must be 15..=300 seconds",
            ));
        }
        let mut key = self.key()?;
        let len = key.len();
        key.zeroize();
        if !(MIN_TOTP_SECRET_BYTES..=MAX_TOTP_SECRET_BYTES).contains(&len) {
            return Err(CommandError::invalid_argument(format!(
                "the totp secret must decode to {MIN_TOTP_SECRET_BYTES}..={MAX_TOTP_SECRET_BYTES} bytes"
            )));
        }
        Ok(())
    }
    /// The decoded key (the caller wipes it).
    pub fn key(&self) -> Result<Vec<u8>, CommandError> {
        decode_base32(self.secret.expose())
    }
}

/// RFC 4648 base32 (case-insensitive; spaces, dashes and `=` padding ignored). Errors
/// never echo the input.
pub fn decode_base32(text: &str) -> Result<Vec<u8>, CommandError> {
    let invalid = || CommandError::invalid_argument("the totp secret is not valid base32");
    let mut bits: u64 = 0;
    let mut count = 0u32;
    let mut out = Vec::with_capacity(text.len() * 5 / 8);
    let mut any = false;
    for byte in text.bytes() {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a',
            b'2'..=b'7' => byte - b'2' + 26,
            b' ' | b'-' | b'=' => continue,
            _ => {
                bits.zeroize();
                out.zeroize();
                return Err(invalid());
            }
        };
        any = true;
        bits = (bits << 5) | u64::from(value);
        count += 5;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
            bits &= (1 << count) - 1;
        }
    }
    bits.zeroize();
    if !any {
        return Err(invalid());
    }
    Ok(out)
}

/// RFC 6238: the moving factor at `unix_seconds`.
pub fn totp_counter(unix_seconds: u64, period: u64) -> u64 {
    unix_seconds / period.max(1)
}

/// RFC 4226 §5.3 dynamic truncation of an HMAC into `digits` decimal digits.
pub fn hotp_truncate(mac: &[u8], digits: u32) -> String {
    let offset = (mac[mac.len() - 1] & 0x0f) as usize;
    let binary = (u32::from(mac[offset] & 0x7f) << 24)
        | (u32::from(mac[offset + 1]) << 16)
        | (u32::from(mac[offset + 2]) << 8)
        | u32::from(mac[offset + 3]);
    let modulo = 10u32.pow(digits);
    format!("{:0width$}", binary % modulo, width = digits as usize)
}

// ---------------------------------------------------------------------------------------
// Origins (C01, C06)
// ---------------------------------------------------------------------------------------

/// A credential origin: `scheme://host[:port]`, or `scheme://*.domain[:port]` (exactly one
/// subdomain label). Host normalized by the URL parser (case, IDNA); default ports dropped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OriginPattern {
    scheme: String,
    /// The host, or the suffix after `*.` when `wildcard`.
    host: String,
    wildcard: bool,
    port: Option<u16>,
}

impl OriginPattern {
    pub fn parse(input: &str) -> Result<Self, CommandError> {
        let invalid = |why: &str| {
            CommandError::invalid_argument(format!("origin {input:?} is not valid: {why}"))
        };
        let trimmed = input.trim();
        let (scheme, rest) = trimmed
            .split_once("://")
            .ok_or_else(|| invalid("expected http(s)://host[:port]"))?;
        let scheme = scheme.to_ascii_lowercase();
        if scheme != "http" && scheme != "https" {
            return Err(invalid("only http and https origins"));
        }
        let authority = rest.strip_suffix('/').unwrap_or(rest);
        if authority.is_empty() {
            return Err(invalid("no host"));
        }
        if authority.contains(['/', '?', '#', '@', '\\']) || authority.contains(char::is_whitespace)
        {
            return Err(invalid("an origin has no path, query, fragment or user"));
        }
        let (wildcard, authority) = match authority.strip_prefix("*.") {
            Some(suffix) => (true, suffix),
            None => (false, authority),
        };
        if authority.contains('*') {
            return Err(invalid(
                "only one leading `*.` label is allowed (https://*.example.com)",
            ));
        }
        let probe = if wildcard {
            format!("{scheme}://x.{authority}/")
        } else {
            format!("{scheme}://{authority}/")
        };
        let url = url::Url::parse(&probe).map_err(|error| invalid(&error.to_string()))?;
        let host = match url.host() {
            Some(url::Host::Domain(domain)) => domain.to_string(),
            Some(url::Host::Ipv4(_) | url::Host::Ipv6(_)) if !wildcard => {
                url.host_str().unwrap_or_default().to_string()
            }
            _ => return Err(invalid("a wildcard needs a domain")),
        };
        let host = if wildcard {
            let suffix = host
                .strip_prefix("x.")
                .ok_or_else(|| invalid("bad wildcard"))?
                .to_string();
            // `*.com` would cover a whole top-level domain: at least two labels after `*.`.
            if suffix.split('.').filter(|label| !label.is_empty()).count() < 2 {
                return Err(invalid(
                    "a wildcard covers at most one subdomain of a registrable domain (https://*.example.com)",
                ));
            }
            suffix
        } else {
            host
        };
        Ok(Self {
            scheme,
            host,
            wildcard,
            port: url.port(),
        })
    }

    /// Whether the serialized origin of a document (`https://a.b:8443`) matches.
    pub fn matches(&self, origin: &str) -> bool {
        let Ok(url) = url::Url::parse(origin.trim()) else {
            return false;
        };
        if url.scheme() != self.scheme || url.port() != self.port {
            return false;
        }
        let Some(host) = url.host_str() else {
            return false;
        };
        if self.wildcard {
            host.strip_suffix(&self.host)
                .and_then(|label| label.strip_suffix('.'))
                .is_some_and(|label| !label.is_empty() && !label.contains('.'))
        } else {
            host == self.host
        }
    }
}

impl std::fmt::Display for OriginPattern {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}://", self.scheme)?;
        if self.wildcard {
            f.write_str("*.")?;
        }
        f.write_str(&self.host)?;
        if let Some(port) = self.port {
            write!(f, ":{port}")?;
        }
        Ok(())
    }
}

/// The serialized origin of a URL (`https://a.b:8443`), `None` for opaque origins.
fn serialized_origin(input: &str) -> Option<String> {
    let url = url::Url::parse(input.trim()).ok()?;
    let origin = url.origin();
    origin.is_tuple().then(|| origin.ascii_serialization())
}

/// C06: a credential acts only when the document of the field's frame AND the top-level
/// document both have one of its origins. Returns the field's origin.
pub fn check_credential_origin(
    credential: &Credential,
    field_origin: &str,
    top_origin: &str,
) -> Result<String, CommandError> {
    let patterns = credential.origin_patterns()?;
    let matches = |origin: &str| patterns.iter().any(|pattern| pattern.matches(origin));
    for (frame, origin) in [("field", field_origin), ("top", top_origin)] {
        if !matches(origin) {
            return Err(credential_origin_mismatch(
                &credential.name,
                origin,
                frame,
                &patterns,
            ));
        }
    }
    Ok(serialized_origin(field_origin).unwrap_or_else(|| field_origin.to_string()))
}

pub fn credential_origin_mismatch(
    name: &str,
    origin: &str,
    frame: &str,
    allowed: &[OriginPattern],
) -> CommandError {
    let shown = serialized_origin(origin).unwrap_or_else(|| "opaque".into());
    let place = if frame == "top" {
        "the page"
    } else {
        "the frame of the field"
    };
    CommandError::new(
        "CREDENTIAL_ORIGIN_MISMATCH",
        format!(
            "the credential {name} is bound to other origins than {place} ({shown}); nothing was written"
        ),
    )
    .with_details(json!({
        "credential": name,
        "origin": shown,
        "frame": frame,
        "allowed": allowed.iter().map(ToString::to_string).collect::<Vec<_>>(),
    }))
}

// ---------------------------------------------------------------------------------------
// Credential and vault (C01)
// ---------------------------------------------------------------------------------------

/// C05: how the recipe knows the login worked (exactly one).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LoginSuccess {
    /// The final URL contains this text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// The page shows this text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Any `expect` assertion except `screenshot`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expect: Option<Box<Assertion>>,
}
impl LoginSuccess {
    pub fn validate(&self) -> Result<(), CommandError> {
        let set = [
            self.url.is_some(),
            self.text.is_some(),
            self.expect.is_some(),
        ]
        .into_iter()
        .filter(|set| *set)
        .count();
        if set != 1 {
            return Err(CommandError::invalid_argument(
                "recipe success needs exactly one of url, text or expect",
            ));
        }
        for value in [&self.url, &self.text].into_iter().flatten() {
            if value.trim().is_empty() || value.chars().count() > MAX_LOCATOR_TEXT_CHARS {
                return Err(CommandError::invalid_argument(format!(
                    "recipe success url/text must be 1..={MAX_LOCATOR_TEXT_CHARS} characters"
                )));
            }
        }
        if let Some(assertion) = &self.expect {
            if matches!(**assertion, Assertion::Screenshot { .. }) {
                return Err(CommandError::invalid_argument(
                    "a screenshot assertion cannot be a login success condition",
                ));
            }
            let query: ExpectQuery =
                serde_json::from_value(json!({"space": "s", "assert": assertion}))
                    .map_err(|error| CommandError::invalid_argument(error.to_string()))?;
            query.validate()?;
        }
        Ok(())
    }
}

/// C05: the fields and buttons of a login, by locator (never `ref`: refs die with the
/// page). `next` is the button between a username step and a password step.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LoginRecipe {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<Locator>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<Locator>,
    pub password: Locator,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub submit: Option<Locator>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub totp: Option<Locator>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub success: Option<LoginSuccess>,
}
impl LoginRecipe {
    pub fn validate(&self) -> Result<(), CommandError> {
        let locators = [
            ("username", self.username.as_ref()),
            ("next", self.next.as_ref()),
            ("password", Some(&self.password)),
            ("submit", self.submit.as_ref()),
            ("totp", self.totp.as_ref()),
        ];
        for (field, locator) in locators {
            let Some(locator) = locator else { continue };
            match locator.strategy() {
                Ok(LocatorStrategy::Ref { .. }) => {
                    return Err(CommandError::invalid_argument(format!(
                        "recipe {field}: a stored recipe cannot use ref (refs belong to one page); use role+name, text or selector"
                    )));
                }
                Ok(_) => locator.validate().map_err(|error| {
                    CommandError::invalid_argument(format!("recipe {field}: {}", error.message))
                })?,
                Err(error) => {
                    return Err(CommandError::invalid_argument(format!(
                        "recipe {field}: {}",
                        error.message
                    )));
                }
            }
        }
        if let Some(success) = &self.success {
            success.validate()?;
        }
        Ok(())
    }
}

/// C01: one named credential. Only the sealed vault and the engine see the values.
#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Credential {
    pub name: String,
    pub origins: Vec<String>,
    pub username: String,
    pub password: SecretText,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub totp: Option<TotpConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipe: Option<LoginRecipe>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}
impl std::fmt::Debug for Credential {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Credential")
            .field("name", &self.name)
            .field("origins", &self.origins)
            .field("totp", &self.totp.is_some())
            .field("recipe", &self.recipe.is_some())
            .finish_non_exhaustive()
    }
}
pub fn validate_credential_name(name: &str) -> Result<(), CommandError> {
    let valid = !name.is_empty()
        && name.chars().count() <= MAX_CREDENTIAL_NAME_CHARS
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    if valid {
        Ok(())
    } else {
        Err(CommandError::invalid_argument(format!(
            "a credential name is 1..={MAX_CREDENTIAL_NAME_CHARS} lowercase letters, digits or dashes"
        )))
    }
}

impl Credential {
    pub fn validate(&self) -> Result<(), CommandError> {
        validate_credential_name(&self.name)?;
        if self.origins.is_empty() || self.origins.len() > MAX_CREDENTIAL_ORIGINS {
            return Err(CommandError::invalid_argument(format!(
                "a credential needs 1..={MAX_CREDENTIAL_ORIGINS} origins"
            )));
        }
        self.origin_patterns()?;
        let username = self.username.trim();
        if username.is_empty()
            || self.username.chars().count() > MAX_CREDENTIAL_USERNAME_CHARS
            || self.username.chars().any(char::is_control)
        {
            return Err(CommandError::invalid_argument(format!(
                "the username must be 1..={MAX_CREDENTIAL_USERNAME_CHARS} characters without control characters"
            )));
        }
        let password = self.password.expose();
        // C07: a value shorter than MIN_SECRET_BYTES is not redacted by SecretValues, and
        // a longer one than MAX_SECRET_BYTES only in part: neither could be stored safely.
        if password.trim().len() < MIN_SECRET_BYTES
            || password.len() > MAX_SECRET_BYTES
            || password.chars().any(char::is_control)
        {
            return Err(CommandError::invalid_argument(format!(
                "the password must be {MIN_SECRET_BYTES}..={MAX_SECRET_BYTES} bytes without control characters (shorter values could not be redacted)"
            )));
        }
        if let Some(totp) = &self.totp {
            totp.validate()?;
        }
        if let Some(recipe) = &self.recipe {
            recipe.validate()?;
        }
        if let Some(note) = &self.note
            && note.chars().count() > MAX_CREDENTIAL_NOTE_CHARS
        {
            return Err(CommandError::invalid_argument(format!(
                "the note is at most {MAX_CREDENTIAL_NOTE_CHARS} characters"
            )));
        }
        Ok(())
    }

    pub fn origin_patterns(&self) -> Result<Vec<OriginPattern>, CommandError> {
        self.origins
            .iter()
            .map(|origin| OriginPattern::parse(origin))
            .collect()
    }

    /// The origins normalized (what the vault stores and `list` shows).
    pub fn normalize_origins(&mut self) -> Result<(), CommandError> {
        let mut normalized: Vec<String> = Vec::new();
        for pattern in self.origin_patterns()? {
            let text = pattern.to_string();
            if !normalized.contains(&text) {
                normalized.push(text);
            }
        }
        self.origins = normalized;
        Ok(())
    }

    /// The value of one field (the engine writes it; TOTP needs the clock: `nautaz-import`).
    pub fn field_value(&self, field: CredentialField) -> Option<&str> {
        match field {
            CredentialField::Username => Some(&self.username),
            CredentialField::Password => Some(self.password.expose()),
            CredentialField::Totp => None,
        }
    }
}

/// The plain vault (only ever on disk sealed).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CredentialVault {
    pub credentials: Vec<Credential>,
}

impl CredentialVault {
    pub fn validate(&self) -> Result<(), CommandError> {
        if self.credentials.len() > MAX_CREDENTIALS {
            return Err(CommandError::invalid_argument(format!(
                "the vault holds at most {MAX_CREDENTIALS} credentials"
            )));
        }
        let mut names = std::collections::BTreeSet::new();
        for credential in &self.credentials {
            credential.validate()?;
            if !names.insert(credential.name.as_str()) {
                return Err(CommandError::invalid_argument(format!(
                    "the credential name {} is used twice",
                    credential.name
                )));
            }
        }
        Ok(())
    }
    pub fn get(&self, name: &str) -> Option<&Credential> {
        self.credentials.iter().find(|c| c.name == name)
    }
    /// Add or replace by name (validated, origins normalized).
    pub fn upsert(&mut self, mut credential: Credential) -> Result<(), CommandError> {
        credential.validate()?;
        credential.normalize_origins()?;
        match self
            .credentials
            .iter_mut()
            .find(|c| c.name == credential.name)
        {
            Some(existing) => *existing = credential,
            None => {
                if self.credentials.len() >= MAX_CREDENTIALS {
                    return Err(CommandError::invalid_argument(format!(
                        "the vault holds at most {MAX_CREDENTIALS} credentials"
                    )));
                }
                self.credentials.push(credential);
                self.credentials.sort_by(|a, b| a.name.cmp(&b.name));
            }
        }
        Ok(())
    }
    pub fn remove(&mut self, name: &str) -> bool {
        let before = self.credentials.len();
        self.credentials.retain(|c| c.name != name);
        self.credentials.len() != before
    }
    /// The plain document (sealed by `nautaz-import` before it touches the disk).
    pub fn to_bytes(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }
}

/// The plain document opened from a sealed vault.
pub fn parse_credential_vault(bytes: &[u8]) -> Result<CredentialVault, CommandError> {
    let vault: CredentialVault =
        serde_json::from_slice(bytes).map_err(|_| credentials_file_invalid())?;
    vault.validate().map_err(|_| credentials_file_invalid())?;
    Ok(vault)
}

/// C04: `credentials list`: names, origins, whether there is a TOTP and a recipe, and the
/// last use. Never the username, the password, the TOTP secret nor the note (free text
/// the user may fill with hints; only the CLI shows it).
pub fn credentials_list_view(vault: &CredentialVault, last_used: &BTreeMap<String, u64>) -> Value {
    let items: Vec<Value> = vault
        .credentials
        .iter()
        .map(|credential| {
            json!({
                "name": credential.name,
                "origins": credential.origins,
                "totp": credential.totp.is_some(),
                "recipe": credential.recipe.is_some(),
                "lastUsedMs": last_used.get(&credential.name),
            })
        })
        .collect();
    json!({"count": items.len(), "credentials": items})
}

// ---------------------------------------------------------------------------------------
// Sealed file envelope (C02)
// ---------------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CredentialsEncryption {
    pub algorithm: String,
    pub key_source: String,
    pub key_id: String,
    pub kdf: String,
    pub nonce: String,
}

/// C02: `<config>/credentials.json`. `ciphertext` is the AES-256-GCM sealing of the whole
/// [`CredentialVault`] with [`Self::aad`] as associated data.
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CredentialsEnvelope {
    pub format: String,
    pub updated_at: String,
    pub nautaz_version: String,
    pub encryption: CredentialsEncryption,
    pub ciphertext: String,
}
impl std::fmt::Debug for CredentialsEnvelope {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CredentialsEnvelope")
            .field("format", &self.format)
            .field("encryption", &self.encryption)
            .field("ciphertextBytes", &self.ciphertext.len())
            .finish()
    }
}
impl CredentialsEnvelope {
    pub fn new(updated_at_unix_ms: u64, version: &str, key_id: &str, nonce_b64: &str) -> Self {
        Self {
            format: CREDENTIALS_FORMAT.into(),
            updated_at: rfc3339_utc(updated_at_unix_ms),
            nautaz_version: version.into(),
            encryption: CredentialsEncryption {
                algorithm: STATE_CIPHER.into(),
                key_source: STATE_KEY_SOURCE.into(),
                key_id: key_id.into(),
                kdf: CREDENTIALS_KDF.into(),
                nonce: nonce_b64.into(),
            },
            ciphertext: String::new(),
        }
    }
    /// Every header field, one per line (none holds a control character).
    pub fn aad(&self) -> Vec<u8> {
        [
            self.format.as_str(),
            &self.updated_at,
            &self.nautaz_version,
            &self.encryption.algorithm,
            &self.encryption.key_source,
            &self.encryption.key_id,
            &self.encryption.kdf,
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

/// The shape of a sealed vault file (authentication needs the key: `nautaz-import`).
pub fn parse_credentials_envelope(bytes: &[u8]) -> Result<CredentialsEnvelope, CommandError> {
    let envelope: CredentialsEnvelope =
        serde_json::from_slice(bytes).map_err(|_| credentials_file_invalid())?;
    let header = [
        envelope.updated_at.as_str(),
        &envelope.nautaz_version,
        &envelope.encryption.nonce,
    ];
    if envelope.format != CREDENTIALS_FORMAT
        || envelope.encryption.algorithm != STATE_CIPHER
        || envelope.encryption.key_source != STATE_KEY_SOURCE
        || envelope.encryption.kdf != CREDENTIALS_KDF
        || !valid_state_key_id(&envelope.encryption.key_id)
        || header
            .iter()
            .any(|field| field.chars().any(char::is_control))
    {
        return Err(credentials_file_invalid());
    }
    Ok(envelope)
}

// ---------------------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------------------

/// C02: the vault cannot be opened or written here. `reason` names the cause (no Secret
/// Service, locked, key deleted, platform); never a value.
pub fn credentials_unavailable(reason: &str) -> CommandError {
    CommandError::new(
        "CREDENTIALS_UNAVAILABLE",
        format!("the credential vault is not available: {reason}"),
    )
    .with_details(json!({"reason": reason, "keySource": STATE_KEY_SOURCE}))
}

pub fn credential_not_found(name: &str) -> CommandError {
    CommandError::new(
        "CREDENTIAL_NOT_FOUND",
        format!(
            "there is no credential {name}; `credentials list` shows the names (the user adds them with `nautaz credentials add`)"
        ),
    )
    .with_details(json!({"credential": name}))
}

/// C09: `fill {field:"totp"}` or a TOTP field with a credential that has no TOTP secret.
pub fn credential_without_totp(name: &str) -> CommandError {
    CommandError::new(
        "CREDENTIAL_NO_TOTP",
        format!(
            "the credential {name} has no TOTP secret; the user adds one with `nautaz credentials edit {name} --totp-stdin`"
        ),
    )
    .with_details(json!({"credential": name}))
}

pub fn credentials_file_invalid() -> CommandError {
    CommandError::new(
        "CREDENTIALS_FILE_INVALID",
        "the credential vault failed authentication: it was changed outside Nautaz, or it is damaged",
    )
}

// ---------------------------------------------------------------------------------------
// Policy (C10)
// ---------------------------------------------------------------------------------------

/// `policy.credentials`: `deny` (default) | `allow`. Lease-gated, never over MCP.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum CredentialsPolicy {
    #[default]
    Deny,
    Allow,
}
impl CredentialsPolicy {
    pub fn parse(value: &str) -> Result<Self, CommandError> {
        match value {
            "deny" => Ok(Self::Deny),
            "allow" => Ok(Self::Allow),
            other => Err(CommandError::invalid_argument(format!(
                "credentials must be deny or allow, got {other:?}"
            ))),
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Deny => "deny",
            Self::Allow => "allow",
        }
    }
}

/// C10: checked before the credential is even looked up.
pub fn credentials_allowed(policy: CredentialsPolicy) -> Result<(), CommandError> {
    match policy {
        CredentialsPolicy::Allow => Ok(()),
        CredentialsPolicy::Deny => Err(CommandError::new(
            "POLICY_DENY",
            "signing in with a stored credential is denied in this space; the user can allow it \
             with `nautaz cli policy '{\"space\":\"…\",\"credentials\":\"allow\"}'` or from the window",
        )
        .with_details(json!({"policy": "credentials", "value": "deny"}))),
    }
}

// ---------------------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------------------

/// `fill {credential, field}`: which value of the credential to write.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum CredentialField {
    Username,
    Password,
    Totp,
}
impl CredentialField {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Username => "username",
            Self::Password => "password",
            Self::Totp => "totp",
        }
    }
}

/// `login {space, credential, lease?, verify?, timeoutMs?}`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LoginQuery {
    pub space: String,
    pub credential: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lease: Option<String>,
    /// Check the success condition after submitting (default `true`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verify: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
}
impl LoginQuery {
    pub fn validate(&self) -> Result<(), CommandError> {
        if self.space.is_empty() {
            return Err(CommandError::invalid_argument("space is required"));
        }
        validate_credential_name(&self.credential)?;
        if let Some(timeout) = self.timeout_ms
            && !(MIN_LOGIN_TIMEOUT_MS..=MAX_LOGIN_TIMEOUT_MS).contains(&timeout)
        {
            return Err(CommandError::invalid_argument(format!(
                "login timeoutMs must be {MIN_LOGIN_TIMEOUT_MS}..={MAX_LOGIN_TIMEOUT_MS}"
            )));
        }
        Ok(())
    }
    pub fn verify(&self) -> bool {
        self.verify.unwrap_or(true)
    }
    pub fn timeout_ms(&self) -> u64 {
        self.timeout_ms.unwrap_or(DEFAULT_LOGIN_TIMEOUT_MS)
    }
}

/// `credentials {action:"list"}` (C03/C04: the only daemon action).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CredentialsQuery {
    pub action: String,
}
impl CredentialsQuery {
    pub fn validate(&self) -> Result<(), CommandError> {
        if credentials_action_over_daemon(&self.action) {
            return Ok(());
        }
        Err(CommandError::invalid_argument(format!(
            "credentials {:?} is not available here: only list is; the user adds, edits and removes credentials with `nautaz credentials add|edit|remove` or in the window's settings",
            self.action
        )))
    }
}

/// `fill` with a credential: exactly one of `text` or `credential`+`field`, and a `ref`
/// (a credential is written into a known element, never into whatever has the focus).
pub fn validate_fill_source(
    text: Option<&str>,
    credential: Option<&str>,
    field: Option<CredentialField>,
    reference: Option<&str>,
) -> Result<(), CommandError> {
    match (text, credential, field) {
        (Some(text), None, None) => validate_text(text),
        (None, Some(name), Some(_)) => {
            validate_credential_name(name)?;
            if reference.is_none() {
                return Err(CommandError::invalid_argument(
                    "fill with a credential needs the ref of the field",
                ));
            }
            Ok(())
        }
        (Some(_), Some(_), _) => Err(CommandError::invalid_argument(
            "fill takes text or credential+field, never both",
        )),
        (_, Some(_), None) => Err(CommandError::invalid_argument(
            "fill with a credential needs field: username, password or totp",
        )),
        (_, None, Some(_)) => Err(CommandError::invalid_argument(
            "field is only valid with credential",
        )),
        (None, None, None) => Err(CommandError::invalid_argument(
            "fill needs text, or credential and field",
        )),
    }
}

// ---------------------------------------------------------------------------------------
// Form detection (C05)
// ---------------------------------------------------------------------------------------

/// One `<input>` the page probe reports for detection: never its value.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FormField {
    /// The element's ref (`r<n>` or `f<n>:r<m>`).
    #[serde(rename = "ref")]
    pub reference: String,
    /// `type` attribute, lowercased (`text` when absent).
    #[serde(rename = "type")]
    pub input_type: String,
    /// Rendered and not `hidden`/`display:none`/zero-size.
    pub visible: bool,
    /// Document order (tree order across the frames the probe walked).
    pub order: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub autocomplete: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_origin: Option<String>,
    /// Identity of the owning `<form>` (any stable key the probe picks).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub form: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}
impl FormField {
    fn has_token(&self, token: &str) -> bool {
        self.autocomplete.as_deref().is_some_and(|value| {
            value
                .split_whitespace()
                .any(|t| t.eq_ignore_ascii_case(token))
        })
    }
    fn is_password(&self) -> bool {
        self.input_type.eq_ignore_ascii_case("password")
    }
    fn is_text_like(&self) -> bool {
        matches!(
            self.input_type.to_ascii_lowercase().as_str(),
            "" | "text" | "email" | "tel"
        )
    }
    fn is_email(&self) -> bool {
        self.input_type.eq_ignore_ascii_case("email") || self.has_token("email")
    }
    fn candidate(&self) -> Value {
        let mut value = json!({"ref": self.reference, "type": self.input_type});
        for (key, field) in [
            ("autocomplete", &self.autocomplete),
            ("name", &self.name),
            ("id", &self.id),
            ("label", &self.label),
            ("frameId", &self.frame_id),
        ] {
            if let Some(field) = field {
                value[key] = json!(field);
            }
        }
        value
    }
}

/// What detection found: refs of the username and password fields.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DetectedLoginForm {
    pub username: Option<String>,
    pub password: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginFormStep {
    /// Username (when present) and password on the same page.
    Complete,
    /// First step of a two-step login: only the username.
    UsernameOnly,
    /// Second step: only the password.
    PasswordOnly,
}

impl DetectedLoginForm {
    pub fn step(&self) -> LoginFormStep {
        match (&self.username, &self.password) {
            (Some(_), Some(_)) => LoginFormStep::Complete,
            (None, Some(_)) => LoginFormStep::PasswordOnly,
            _ => LoginFormStep::UsernameOnly,
        }
    }
}

pub fn login_form_ambiguous(reason: &str, candidates: &[&FormField]) -> CommandError {
    let message = match reason {
        "notFound" => {
            "no login form was found on the page (no visible password or username field); give the credential a recipe"
        }
        "multiplePasswords" => {
            "several visible password fields; nothing was filled. Give the credential a recipe with the password locator"
        }
        "multipleCodes" => {
            "several fields could take the TOTP code; nothing was filled. Give the credential a recipe with the totp locator"
        }
        _ => {
            "several fields could be the username; nothing was filled. Give the credential a recipe with the username locator"
        }
    };
    CommandError::new("LOGIN_FORM_AMBIGUOUS", message).with_details(json!({
        "reason": reason,
        "candidates": candidates.iter().map(|field| field.candidate()).collect::<Vec<_>>(),
    }))
}

/// C05: a visible `input[type=password]` and the username before it (`autocomplete`
/// `username`, then `email`, then the closest text input); a page with only a username
/// field is the first step of a two-step login. Any doubt is `LOGIN_FORM_AMBIGUOUS`.
pub fn detect_login_form(fields: &[FormField]) -> Result<DetectedLoginForm, CommandError> {
    let mut visible: Vec<&FormField> = fields.iter().filter(|field| field.visible).collect();
    visible.sort_by_key(|field| field.order);
    let passwords: Vec<&FormField> = visible
        .iter()
        .copied()
        .filter(|f| f.is_password())
        .collect();
    let password = match passwords.len() {
        0 => None,
        1 => Some(passwords[0]),
        _ => {
            let current: Vec<&FormField> = passwords
                .iter()
                .copied()
                .filter(|f| f.has_token("current-password"))
                .collect();
            if current.len() == 1 {
                Some(current[0])
            } else {
                return Err(login_form_ambiguous("multiplePasswords", &passwords));
            }
        }
    };
    let text_like = visible.iter().copied().filter(|f| f.is_text_like());
    match password {
        Some(password) => {
            let mut before: Vec<&FormField> =
                text_like.filter(|f| f.order < password.order).collect();
            if password.form.is_some() && before.iter().any(|f| f.form == password.form) {
                before.retain(|f| f.form == password.form);
            }
            let marked: Vec<&FormField> = before
                .iter()
                .copied()
                .filter(|f| f.has_token("username"))
                .collect();
            let username = match marked.len() {
                0 => before
                    .iter()
                    .rev()
                    .find(|f| f.is_email())
                    .or_else(|| before.last())
                    .copied(),
                1 => Some(marked[0]),
                _ => return Err(login_form_ambiguous("multipleUsernames", &marked)),
            };
            Ok(DetectedLoginForm {
                username: username.map(|f| f.reference.clone()),
                password: Some(password.reference.clone()),
            })
        }
        None => {
            let candidates: Vec<&FormField> = text_like.collect();
            let pick = |subset: Vec<&FormField>| -> Option<Result<String, CommandError>> {
                match subset.len() {
                    0 => None,
                    1 => Some(Ok(subset[0].reference.clone())),
                    _ => Some(Err(login_form_ambiguous("multipleUsernames", &subset))),
                }
            };
            let marked: Vec<&FormField> = candidates
                .iter()
                .copied()
                .filter(|f| f.has_token("username"))
                .collect();
            let emails: Vec<&FormField> = candidates
                .iter()
                .copied()
                .filter(|f| f.is_email())
                .collect();
            let username = pick(marked)
                .or_else(|| pick(emails))
                .or_else(|| pick(candidates.clone()))
                .ok_or_else(|| login_form_ambiguous("notFound", &[]))??;
            Ok(DetectedLoginForm {
                username: Some(username),
                password: None,
            })
        }
    }
}

/// C05 + C06: detection over the fields a credential may fill. The page itself must be
/// on one of its origins; fields of other frames are left out, and a login form found only
/// in a foreign frame is `CREDENTIAL_ORIGIN_MISMATCH` (never filled, never ambiguous with
/// the page's own form). A field without a known frame origin is foreign.
pub fn detect_login_form_for(
    credential: &Credential,
    fields: &[FormField],
    top_origin: &str,
) -> Result<DetectedLoginForm, CommandError> {
    let patterns = credential.origin_patterns()?;
    if !patterns.iter().any(|pattern| pattern.matches(top_origin)) {
        return Err(credential_origin_mismatch(
            &credential.name,
            top_origin,
            "top",
            &patterns,
        ));
    }
    let allowed = |field: &FormField| {
        field
            .frame_origin
            .as_deref()
            .is_some_and(|origin| patterns.iter().any(|pattern| pattern.matches(origin)))
    };
    let own: Vec<FormField> = fields.iter().filter(|f| allowed(f)).cloned().collect();
    match detect_login_form(&own) {
        Ok(form) => Ok(form),
        Err(own_error) => {
            if let Ok(form) = detect_login_form(fields) {
                let picked = form.password.as_ref().or(form.username.as_ref());
                if let Some(foreign) = fields
                    .iter()
                    .find(|f| Some(&f.reference) == picked && !allowed(f))
                {
                    return Err(credential_origin_mismatch(
                        &credential.name,
                        foreign.frame_origin.as_deref().unwrap_or("null"),
                        "field",
                        &patterns,
                    ));
                }
            }
            Err(own_error)
        }
    }
}

/// C09: the field that takes the TOTP code among the probe's one-time-code candidates
/// (`autocomplete="one-time-code"`, an otp/totp/code name…): visible ones on an origin of
/// the credential. None is `Ok(None)`; several is `LOGIN_FORM_AMBIGUOUS`.
pub fn pick_totp_field(
    credential: &Credential,
    candidates: &[FormField],
) -> Result<Option<String>, CommandError> {
    let patterns = credential.origin_patterns()?;
    let mut visible: Vec<&FormField> = candidates
        .iter()
        .filter(|field| field.visible)
        .filter(|field| {
            field
                .frame_origin
                .as_deref()
                .is_some_and(|origin| patterns.iter().any(|pattern| pattern.matches(origin)))
        })
        .collect();
    visible.sort_by_key(|field| field.order);
    match visible.len() {
        0 => Ok(None),
        1 => Ok(Some(visible[0].reference.clone())),
        _ => Err(login_form_ambiguous("multipleCodes", &visible)),
    }
}

// ---------------------------------------------------------------------------------------
// Login result (C08)
// ---------------------------------------------------------------------------------------

/// One thing `login` did: a field filled (`fill`) or a button pressed (`click`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginStep {
    pub action: &'static str,
    pub field: Option<CredentialField>,
    pub reference: String,
}
impl LoginStep {
    pub fn fill(field: CredentialField, reference: &str) -> Self {
        Self {
            action: "fill",
            field: Some(field),
            reference: reference.into(),
        }
    }
    pub fn click(reference: &str) -> Self {
        Self {
            action: "click",
            field: None,
            reference: reference.into(),
        }
    }
    pub fn to_json(&self) -> Value {
        let mut value = json!({"action": self.action, "ref": self.reference});
        if let Some(field) = self.field {
            value["field"] = json!(field.as_str());
        }
        value
    }
}

/// `login` answer: `{credential, origin, steps, verified, url}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginOutcome {
    pub credential: String,
    pub origin: String,
    pub steps: Vec<LoginStep>,
    pub verified: bool,
    /// Already redacted for display by the engine.
    pub url: String,
}
impl LoginOutcome {
    pub fn to_json(&self) -> Value {
        json!({
            "credential": self.credential,
            "origin": self.origin,
            "steps": self.steps.iter().map(LoginStep::to_json).collect::<Vec<_>>(),
            "verified": self.verified,
            "url": self.url,
        })
    }
}

/// C13: the latest login of a space (`status.credentialSession`): the credential's name,
/// the origin it was used on and whether the success condition held. Never a value.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CredentialSession {
    pub credential: String,
    pub origin: String,
    pub verified: bool,
    /// When the login was submitted (Unix milliseconds).
    pub at_ms: u64,
}

impl LoginOutcome {
    pub fn session(&self, at_ms: u64) -> CredentialSession {
        CredentialSession {
            credential: self.credential.clone(),
            origin: self.origin.clone(),
            verified: self.verified,
            at_ms,
        }
    }
}

/// C08: the success condition did not hold. `page_error` is the page's visible error
/// text (role `alert`, `aria-invalid` message…), scrubbed and shortened here. Never
/// retried.
pub fn login_not_verified(
    credential: &str,
    url: &str,
    page_error: Option<&str>,
    secrets: &SecretValues,
) -> CommandError {
    let page_error = page_error.map(|text| {
        let scrubbed = secrets.scrub(&text.split_whitespace().collect::<Vec<_>>().join(" "));
        if scrubbed.chars().count() > MAX_LOGIN_PAGE_ERROR_CHARS {
            let mut short: String = scrubbed.chars().take(MAX_LOGIN_PAGE_ERROR_CHARS).collect();
            short.push('…');
            short
        } else {
            scrubbed
        }
    });
    CommandError::new(
        "LOGIN_NOT_VERIFIED",
        format!(
            "the login with {credential} was submitted but its success condition did not hold; not retried"
        ),
    )
    .with_details(json!({
        "credential": credential,
        "url": secrets.scrub(&redact_display_url(url)),
        "pageError": page_error,
    }))
}

/// Recipe `success.url`: the final URL contains the text.
pub fn login_success_url_matches(expected: &str, url: &str) -> bool {
    url.contains(expected)
}

/// Without a success condition, a login is verified when no password field is visible
/// any more after submitting.
pub fn login_verified_without_condition(password_field_visible: bool) -> bool {
    !password_field_visible
}

/// `capabilities.credentials`.
pub fn credentials_capability() -> Value {
    json!({
        "actions": CREDENTIALS_DAEMON_ACTIONS,
        "manage": "nautaz credentials add|edit|remove|list (CLI) or the window's settings; never over the socket",
        "format": CREDENTIALS_FORMAT,
        "keySource": STATE_KEY_SOURCE,
        "kdf": CREDENTIALS_KDF,
        "policy": {"default": "deny", "values": ["deny", "allow"], "mcp": false, "lease": true},
        "fillFields": ["username", "password", "totp"],
        "originBinding": "the field's frame and the top-level document",
        "totp": {
            "algorithms": TotpAlgorithm::ALL.map(TotpAlgorithm::as_str),
            "digits": [6, 8],
            "periodSeconds": [15, 300],
            "default": {"algorithm": "sha1", "digits": DEFAULT_TOTP_DIGITS, "period": DEFAULT_TOTP_PERIOD},
        },
        "maxCredentials": MAX_CREDENTIALS,
        "login": true,
        "detection": "a visible password field and the username before it; two-step forms (username, then password); a TOTP field after the password when the credential has TOTP",
        "redaction": "the password and TOTP code are tracked secrets of the space before they are written",
    })
}

#[cfg(test)]
#[path = "credentials_tests.rs"]
mod tests;
