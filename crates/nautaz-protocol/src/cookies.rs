//! Spec 017: `cookies` command — import cookies from an installed Chromium-based browser
//! into a space, list/clear them and keep the per-space import sessions.
//!
//! Pure logic only: parameter validation, the shared import source (`from`), domain
//! filters, default-source bookkeeping types and the per-space session registry. The
//! browser profile reading and decryption live in `nautaz-import`; the CEF cookie manager
//! calls live in `nautaz-cef`. No cookie value ever crosses this module: sessions remember
//! `name`/`domain`/`path` only.

use super::*;

use serde::{Deserialize, Serialize};

/// Most domain filters one request may carry.
pub const MAX_COOKIE_DOMAINS: usize = 64;
/// Default and maximum of `cookies list` entries.
pub const DEFAULT_COOKIE_LIST_LIMIT: u32 = 200;
pub const MAX_COOKIE_LIST_LIMIT: u32 = 1_000;
/// Imported names (with their domain) echoed by `import`.
pub const MAX_IMPORTED_NAMES: usize = 200;
/// Import sessions one space may hold at the same time.
pub const MAX_COOKIE_SESSIONS: usize = 16;
/// Cookies one import may set (beyond this they are skipped as `limit`).
pub const MAX_IMPORT_COOKIES: usize = 10_000;
/// Budget for the CEF cookie-manager callbacks of one command.
pub const COOKIE_COMMAND_TIMEOUT_MS: u64 = 30_000;
const MAX_PROFILE_BYTES: usize = 128;
const MAX_PATH_BYTES: usize = 4_096;
const MAX_SESSION_ID_BYTES: usize = 128;

/// Chromium-based browsers whose Linux profile layout and keyring entry are known.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum BrowserKind {
    Chrome,
    Brave,
    Chromium,
    Edge,
    Vivaldi,
}
impl BrowserKind {
    /// Auto-detection order when the system default browser is not one of these.
    pub const ALL: [BrowserKind; 5] = [
        BrowserKind::Chrome,
        BrowserKind::Brave,
        BrowserKind::Chromium,
        BrowserKind::Edge,
        BrowserKind::Vivaldi,
    ];
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Chrome => "chrome",
            Self::Brave => "brave",
            Self::Chromium => "chromium",
            Self::Edge => "edge",
            Self::Vivaldi => "vivaldi",
        }
    }
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == name)
    }
}

/// The browser profile to read from. Shared by every import command (spec 017 imports
/// cookies; future stores reuse it). Unknown fields are rejected so new options can be
/// added compatibly. An absent `from` means "the configured default source".
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ImportSource {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub browser: Option<BrowserKind>,
    /// Profile directory name inside the user data dir (`Default`, `Profile 1`…).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// Explicit user data dir (absolute); excludes `browser`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_data_dir: Option<String>,
}
impl ImportSource {
    pub fn validate(&self) -> Result<(), CommandError> {
        if self.browser.is_none() && self.profile.is_none() && self.user_data_dir.is_none() {
            return Err(CommandError::invalid_argument(
                "from must name browser, profile or userDataDir; omit from to use the default source",
            ));
        }
        if self.browser.is_some() && self.user_data_dir.is_some() {
            return Err(CommandError::invalid_argument(
                "from takes browser or userDataDir, not both",
            ));
        }
        if let Some(profile) = &self.profile {
            validate_profile_name(profile)?;
        }
        if let Some(dir) = &self.user_data_dir {
            validate_user_data_dir(dir)?;
        }
        Ok(())
    }
}

/// An explicit user data dir: absolute, bounded, no NUL.
pub fn validate_user_data_dir(dir: &str) -> Result<(), CommandError> {
    if dir.is_empty() || dir.len() > MAX_PATH_BYTES || dir.contains('\0') {
        return Err(CommandError::invalid_argument(format!(
            "userDataDir must be 1..={MAX_PATH_BYTES} bytes"
        )));
    }
    if !std::path::Path::new(dir).is_absolute() {
        return Err(CommandError::invalid_argument(
            "userDataDir must be an absolute path",
        ));
    }
    Ok(())
}

/// A profile directory name: one path component, no traversal, no control characters.
pub fn validate_profile_name(profile: &str) -> Result<(), CommandError> {
    let bad = profile.is_empty()
        || profile.len() > MAX_PROFILE_BYTES
        || profile == "."
        || profile == ".."
        || profile.contains(['/', '\\'])
        || profile.chars().any(char::is_control);
    if bad {
        return Err(CommandError::invalid_argument(format!(
            "profile must be one directory name of 1..={MAX_PROFILE_BYTES} bytes (Default, Profile 1, ...)"
        )));
    }
    Ok(())
}

/// How the source of an import was chosen (precedence order).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SourceVia {
    /// `from` in the call.
    Explicit,
    /// `--cookie-source` at startup.
    Flag,
    /// `NAUTAZ_COOKIE_SOURCE` / `NAUTAZ_COOKIE_SOURCE_DIR`.
    Env,
    /// Saved with `cookies setDefault` (`<config>/cookies.json`).
    Config,
    /// System default browser, else the first installed one.
    Auto,
    /// Spec 027: a `nautaz.state/v1` file loaded with `state load`.
    #[serde(rename = "stateFile")]
    StateFile,
}

/// The concrete source an import used, echoed in responses and sessions.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedFrom {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub browser: Option<BrowserKind>,
    /// Only when the user data dir was given explicitly (call, env or saved default).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_data_dir: Option<String>,
    pub profile: String,
    pub via: SourceVia,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum CookiesAction {
    /// Detected browsers and profiles (no space, no lease).
    Sources,
    /// The effective default source and what auto-detection would pick.
    Default,
    /// Persist (`from`) or forget (`reset:true`) the default source.
    SetDefault,
    /// Import cookies into a space (lease-gated).
    Import,
    /// Cookies currently in a space, never values.
    List,
    /// Delete cookies of a space by import session, domain or all (lease-gated).
    Clear,
}
impl CookiesAction {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Sources => "sources",
            Self::Default => "default",
            Self::SetDefault => "setDefault",
            Self::Import => "import",
            Self::List => "list",
            Self::Clear => "clear",
        }
    }
    pub fn is_space_scoped(self) -> bool {
        matches!(self, Self::Import | Self::List | Self::Clear)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CookiesQuery {
    pub action: CookiesAction,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<ImportSource>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domains: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub all_domains: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub include_session: Option<bool>,
    /// `import`: opt in to sensitive-site categories (`true` = all). Absent = none: their
    /// cookies are skipped as `sensitive` (spec 017 R19, `cookie_policy.rs`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_sensitive: Option<AllowSensitive>,
    /// Spec 040 `import`: stores to read (`cookies`, `localStorage`, `sessionStorage`).
    /// Absent = `["cookies"]` (the spec 017 behavior, response unchanged).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub include: Option<Vec<String>>,
    /// Spec 040 `import`: exact web storage origins (`scheme://host[:port]`) under the
    /// domains; only with `localStorage`/`sessionStorage` in `include`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origins: Option<Vec<String>>,
    /// Spec 040 `import`: budget of the web storage of one import (Blink quota bytes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_storage_bytes: Option<u64>,
    /// `clear`: id of one import session (`status.cookieSessions[].id`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// `setDefault`: forget the saved default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lease: Option<String>,
}
impl CookiesQuery {
    pub fn validate(&self) -> Result<(), CommandError> {
        let action = self.action.as_str();
        let refuse = |field: &str| {
            Err(CommandError::invalid_argument(format!(
                "cookies {action} does not take {field}"
            )))
        };
        if self.action.is_space_scoped() {
            match &self.space {
                Some(space) if !space.is_empty() && space.len() <= 128 => {}
                _ => {
                    return Err(CommandError::invalid_argument(format!(
                        "cookies {action} requires a space (1-128 characters)"
                    )));
                }
            }
        } else if self.space.is_some() {
            return refuse("space");
        } else if self.lease.is_some() {
            return refuse("lease");
        }
        let uses_from = matches!(
            self.action,
            CookiesAction::Import | CookiesAction::SetDefault
        );
        let uses_domains = matches!(
            self.action,
            CookiesAction::Import | CookiesAction::List | CookiesAction::Clear
        );
        let uses_all = matches!(self.action, CookiesAction::Import | CookiesAction::Clear);
        if self.from.is_some() && !uses_from {
            return refuse("from");
        }
        if self.domains.is_some() && !uses_domains {
            return refuse("domains");
        }
        if self.all_domains.is_some() && !uses_all {
            return refuse("allDomains");
        }
        if self.include_session.is_some() && self.action != CookiesAction::Import {
            return refuse("includeSession");
        }
        if self.allow_sensitive.is_some() && self.action != CookiesAction::Import {
            return refuse("allowSensitive");
        }
        if let Some(allow) = &self.allow_sensitive {
            allow.allowance()?;
        }
        if self.session.is_some() && self.action != CookiesAction::Clear {
            return refuse("session");
        }
        if self.action != CookiesAction::Import {
            for (set, field) in [
                (self.include.is_some(), "include"),
                (self.origins.is_some(), "origins"),
                (self.max_storage_bytes.is_some(), "maxStorageBytes"),
            ] {
                if set {
                    return refuse(field);
                }
            }
        }
        if self.reset.is_some() && self.action != CookiesAction::SetDefault {
            return refuse("reset");
        }
        if self.limit.is_some() && self.action != CookiesAction::List {
            return refuse("limit");
        }
        if let Some(from) = &self.from {
            from.validate()?;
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
        match self.action {
            CookiesAction::Import => {
                if self.domains.is_some() == self.all_domains() {
                    return Err(CommandError::invalid_argument(
                        "cookies import requires non-empty domains or allDomains:true (not both)",
                    ));
                }
                self.import_stores()?;
                let web = self.imports_web_storage();
                if !web && (self.origins.is_some() || self.max_storage_bytes.is_some()) {
                    return Err(CommandError::invalid_argument(
                        "origins and maxStorageBytes need localStorage or sessionStorage in include",
                    ));
                }
                if let Some(bytes) = self.max_storage_bytes
                    && !(MIN_MAX_STORAGE_BYTES..=MAX_MAX_STORAGE_BYTES).contains(&bytes)
                {
                    return Err(CommandError::invalid_argument(format!(
                        "maxStorageBytes must be {MIN_MAX_STORAGE_BYTES}..={MAX_MAX_STORAGE_BYTES}"
                    )));
                }
                if let Some(origins) = self.import_origins()?
                    && !self.all_domains()
                {
                    let filters = self.domain_filters()?;
                    if let Some(outside) = origins
                        .iter()
                        .find(|origin| !origin_matches_domains(origin, &filters))
                    {
                        return Err(CommandError::invalid_argument(format!(
                            "origin {outside} is not under the domains of the import"
                        )));
                    }
                }
            }
            CookiesAction::Clear => {
                if let Some(session) = &self.session
                    && (session.is_empty() || session.len() > MAX_SESSION_ID_BYTES)
                {
                    return Err(CommandError::invalid_argument(
                        "session must be the id of a cookieSessions entry",
                    ));
                }
                let chosen = [
                    self.session.is_some(),
                    self.domains.is_some(),
                    self.all_domains(),
                ]
                .into_iter()
                .filter(|chosen| *chosen)
                .count();
                if chosen != 1 {
                    return Err(CommandError::invalid_argument(
                        "cookies clear takes exactly one of session, domains or allDomains:true",
                    ));
                }
            }
            CookiesAction::List => {
                if let Some(limit) = self.limit
                    && !(1..=MAX_COOKIE_LIST_LIMIT).contains(&limit)
                {
                    return Err(CommandError::invalid_argument(format!(
                        "limit must be 1..={MAX_COOKIE_LIST_LIMIT}"
                    )));
                }
            }
            CookiesAction::SetDefault => {
                if self.from.is_some() == (self.reset == Some(true)) {
                    return Err(CommandError::invalid_argument(
                        "cookies setDefault takes from (the new default) or reset:true",
                    ));
                }
            }
            CookiesAction::Sources | CookiesAction::Default => {}
        }
        Ok(())
    }
    /// `import` and `clear` change the space's cookie jar.
    pub fn requires_lease(&self) -> bool {
        matches!(self.action, CookiesAction::Import | CookiesAction::Clear)
    }
    /// Normalized domain filters (validated first).
    pub fn domain_filters(&self) -> Result<Vec<String>, CommandError> {
        self.domains
            .iter()
            .flatten()
            .map(|domain| normalize_domain_filter(domain))
            .collect()
    }
    pub fn all_domains(&self) -> bool {
        self.all_domains == Some(true)
    }
    /// Sensitive categories this `import` opted in to (validated first; none by default).
    pub fn sensitive_allowance(&self) -> Result<SensitiveAllowance, CommandError> {
        self.allow_sensitive
            .as_ref()
            .map_or(Ok(SensitiveAllowance::none()), AllowSensitive::allowance)
    }
    /// Spec 040: the stores of an `import` (sorted; `["cookies"]` when absent).
    pub fn import_stores(&self) -> Result<Vec<ImportStore>, CommandError> {
        match &self.include {
            None => Ok(vec![ImportStore::Cookies]),
            Some(raw) => parse_import_include(raw),
        }
    }
    /// Whether the `import` reads `localStorage` or `sessionStorage`.
    pub fn imports_web_storage(&self) -> bool {
        self.import_stores()
            .is_ok_and(|stores| stores.iter().any(|store| store.area().is_some()))
    }
    /// Normalized `origins` (`None` when absent).
    pub fn import_origins(&self) -> Result<Option<Vec<String>>, CommandError> {
        let Some(raw) = &self.origins else {
            return Ok(None);
        };
        if raw.is_empty() || raw.len() > MAX_IMPORT_ORIGINS {
            return Err(CommandError::invalid_argument(format!(
                "origins must hold 1..={MAX_IMPORT_ORIGINS} origins (scheme://host[:port])"
            )));
        }
        let mut origins: Vec<String> = Vec::new();
        for origin in raw {
            let origin = normalize_import_origin(origin)?;
            if !origins.contains(&origin) {
                origins.push(origin);
            }
        }
        Ok(Some(origins))
    }
    /// The web storage budget of the `import` (`maxStorageBytes` or the default).
    pub fn storage_budget_bytes(&self) -> u64 {
        self.max_storage_bytes.unwrap_or(DEFAULT_MAX_STORAGE_BYTES)
    }
    pub fn list_limit(&self) -> u32 {
        self.limit.unwrap_or(DEFAULT_COOKIE_LIST_LIMIT)
    }
}

/// Lowercase host filter without a leading dot: labels of `[a-z0-9_-]`, an IPv4 address
/// or `localhost`. Single-label names other than `localhost` are rejected (they would
/// match a whole top-level domain).
pub fn normalize_domain_filter(raw: &str) -> Result<String, CommandError> {
    let error = || {
        CommandError::invalid_argument(format!(
            "invalid domain {raw:?}: use a host such as gumroad.com (subdomains included)"
        ))
    };
    let lower = raw.trim().to_ascii_lowercase();
    let domain = lower.strip_prefix('.').unwrap_or(&lower);
    if domain.is_empty() || domain.len() > 253 {
        return Err(error());
    }
    let labels: Vec<&str> = domain.split('.').collect();
    let label_ok = |label: &&str| {
        !label.is_empty()
            && label.len() <= 63
            && label
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            && !label.starts_with('-')
            && !label.ends_with('-')
    };
    if !labels.iter().all(label_ok) {
        return Err(error());
    }
    if labels.len() == 1 && domain != "localhost" {
        return Err(error());
    }
    Ok(domain.to_string())
}

/// Whether a cookie (by its stored `domain`: leading dot = domain cookie) is sent to the
/// filter host or one of its subdomains. A domain cookie of a parent domain is included
/// too (`.gumroad.com` is sent to `creator.gumroad.com`); a host-only cookie of a parent
/// host is not.
pub fn cookie_domain_matches(cookie_domain: &str, filter: &str) -> bool {
    let domain_cookie = cookie_domain.starts_with('.');
    let host = cookie_domain.trim_start_matches('.').to_ascii_lowercase();
    if host.is_empty() {
        return false;
    }
    let under = |child: &str, parent: &str| {
        child.len() > parent.len()
            && child.ends_with(parent)
            && child.as_bytes()[child.len() - parent.len() - 1] == b'.'
    };
    host == filter || under(&host, filter) || (domain_cookie && under(filter, &host))
}

pub fn cookie_matches_any(cookie_domain: &str, filters: &[String]) -> bool {
    filters
        .iter()
        .any(|filter| cookie_domain_matches(cookie_domain, filter))
}

/// Identity of one cookie in a jar (never its value).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
pub struct CookieKey {
    pub name: String,
    /// As stored: leading dot for domain cookies, bare host for host-only cookies.
    pub domain: String,
    pub path: String,
}

/// One import into a space (`status.cookieSessions[]`). `keys` is internal bookkeeping
/// (what `clear session` deletes) and is never serialized.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CookieSession {
    pub id: String,
    /// Spec 027: `stateFile` for `state load`; absent for browser imports.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub browser: Option<BrowserKind>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_data_dir: Option<String>,
    pub profile: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub domains: Option<Vec<String>>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub all_domains: bool,
    pub include_session: bool,
    pub imported_at: u64,
    /// Cookies set by this import.
    pub imported: u32,
    /// Cookies this session still owns (a later import or a clear may take some).
    pub cookies: u32,
    pub resolved_from: ResolvedFrom,
    /// Spec 040: imported `localStorage` this session still owns (absent when none).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local_storage: Option<StorageSessionCounts>,
    /// Spec 040: imported `sessionStorage` this session still owns (absent when none).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_storage: Option<StorageSessionCounts>,
    #[serde(skip)]
    pub keys: Vec<CookieKey>,
    /// Spec 040: web storage keys written by this import (what `clear session` removes).
    #[serde(skip)]
    pub storage_keys: Vec<StorageItemKey>,
}
impl CookieSession {
    /// Whether the session still owns a cookie or a web storage key.
    pub fn owns_anything(&self) -> bool {
        !self.keys.is_empty() || !self.storage_keys.is_empty()
    }
    /// Refresh the serialized counts from the owned keys.
    pub fn recount(&mut self) {
        self.cookies = self.keys.len() as u32;
        self.local_storage = StorageSessionCounts::of(&self.storage_keys, StorageArea::Local);
        self.session_storage = StorageSessionCounts::of(&self.storage_keys, StorageArea::Session);
    }
    /// Re-importing the same browser/dir + profile replaces the session.
    pub fn same_source(&self, other: &ResolvedFrom) -> bool {
        self.browser == other.browser
            && self.user_data_dir == other.user_data_dir
            && self.profile == other.profile
    }
}

/// Per-space registry of import sessions (bounded, values never stored).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CookieSessions {
    sessions: Vec<CookieSession>,
}
impl CookieSessions {
    pub fn sessions(&self) -> &[CookieSession] {
        &self.sessions
    }
    pub fn len(&self) -> usize {
        self.sessions.len()
    }
    pub fn is_empty(&self) -> bool {
        self.sessions.is_empty()
    }
    pub fn get(&self, id: &str) -> Option<&CookieSession> {
        self.sessions.iter().find(|session| session.id == id)
    }
    /// The session a new import of `source` would replace.
    pub fn find_source(&self, source: &ResolvedFrom) -> Option<&CookieSession> {
        self.sessions
            .iter()
            .find(|session| session.same_source(source))
    }
    /// Whether an import of `source` fits (replacing never needs a new slot).
    pub fn check_capacity(&self, source: &ResolvedFrom) -> Result<(), CommandError> {
        if self.find_source(source).is_none() && self.sessions.len() >= MAX_COOKIE_SESSIONS {
            return Err(CommandError::new(
                "COOKIE_SESSION_LIMIT",
                format!(
                    "a space holds at most {MAX_COOKIE_SESSIONS} cookie import sessions; clear one first"
                ),
            ));
        }
        Ok(())
    }
    /// Add `session`, replacing the one of the same source (returned). The cookies it set
    /// move to it: other sessions stop owning those keys, and a session left without
    /// cookies is dropped.
    pub fn upsert(
        &mut self,
        mut session: CookieSession,
    ) -> Result<Option<CookieSession>, CommandError> {
        self.check_capacity(&session.resolved_from)?;
        let replaced = self
            .sessions
            .iter()
            .position(|existing| existing.same_source(&session.resolved_from))
            .map(|index| self.sessions.remove(index));
        let owned: std::collections::BTreeSet<&CookieKey> = session.keys.iter().collect();
        let owned_storage: std::collections::BTreeSet<&StorageItemKey> =
            session.storage_keys.iter().collect();
        for other in &mut self.sessions {
            other.keys.retain(|key| !owned.contains(key));
            other
                .storage_keys
                .retain(|key| !owned_storage.contains(key));
            other.recount();
        }
        self.sessions.retain(CookieSession::owns_anything);
        session.recount();
        self.sessions.push(session);
        Ok(replaced)
    }
    pub fn remove(&mut self, id: &str) -> Option<CookieSession> {
        let index = self.sessions.iter().position(|session| session.id == id)?;
        Some(self.sessions.remove(index))
    }
    /// Forget the keys matching `deleted` (a clear by domain); sessions left without
    /// cookies or web storage are dropped. Returns the ids of dropped sessions.
    pub fn prune(&mut self, deleted: impl Fn(&CookieKey) -> bool) -> Vec<String> {
        for session in &mut self.sessions {
            session.keys.retain(|key| !deleted(key));
            session.recount();
        }
        let dropped = self
            .sessions
            .iter()
            .filter(|session| !session.owns_anything())
            .map(|session| session.id.clone())
            .collect();
        self.sessions.retain(CookieSession::owns_anything);
        dropped
    }
    /// A clear of every cookie: sessions keep only their web storage keys (spec 040:
    /// those go with `clear session`).
    pub fn clear(&mut self) -> Vec<String> {
        self.prune(|_| true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn query(params: serde_json::Value) -> Result<CookiesQuery, serde_json::Error> {
        serde_json::from_value(params)
    }
    fn valid(params: serde_json::Value) -> Result<(), CommandError> {
        query(params).expect("parses").validate()
    }
    fn invalid(params: serde_json::Value) -> CommandError {
        valid(params.clone()).expect_err(&format!("{params} must be rejected"))
    }

    #[test]
    fn s017_r03_import_requires_domains_or_all_domains_and_not_both() {
        assert!(valid(json!({"action":"import","space":"s","domains":["gumroad.com"]})).is_ok());
        assert!(valid(json!({"action":"import","space":"s","allDomains":true})).is_ok());
        assert_eq!(
            invalid(json!({"action":"import","space":"s"})).code,
            "INVALID_ARGUMENT"
        );
        invalid(json!({"action":"import","space":"s","domains":[]}));
        invalid(json!({"action":"import","space":"s","allDomains":false}));
        invalid(json!({"action":"import","space":"s","domains":["a.com"],"allDomains":true}));
        let too_many: Vec<String> = (0..=MAX_COOKIE_DOMAINS)
            .map(|i| format!("d{i}.com"))
            .collect();
        invalid(json!({"action":"import","space":"s","domains":too_many}));
    }

    #[test]
    fn s040_r01_include_defaults_to_cookies_and_is_import_only() {
        let plain = query(json!({"action":"import","space":"s","domains":["a.com"]})).unwrap();
        assert!(plain.validate().is_ok());
        assert_eq!(plain.import_stores().unwrap(), vec![ImportStore::Cookies]);
        let both = query(
            json!({"action":"import","space":"s","domains":["localhost"],
            "include":["cookies","localStorage","sessionStorage"]}),
        )
        .unwrap();
        assert!(both.validate().is_ok());
        assert_eq!(both.import_stores().unwrap(), ImportStore::ALL.to_vec());
        assert!(both.imports_web_storage());
        let idb = invalid(json!({"action":"import","space":"s","domains":["a.com"],
            "include":["indexedDb"]}));
        assert!(idb.message.contains("IndexedDB"), "{}", idb.message);
        invalid(json!({"action":"import","space":"s","domains":["a.com"],"include":[]}));
        invalid(json!({"action":"clear","space":"s","allDomains":true,"include":["cookies"]}));
        invalid(json!({"action":"list","space":"s","include":["localStorage"]}));
    }

    #[test]
    fn s040_r02_origins_need_web_storage_and_must_fall_under_domains() {
        let ok = query(
            json!({"action":"import","space":"s","domains":["localhost"],
            "include":["localStorage"],"origins":["http://LOCALHOST:4200/"]}),
        )
        .unwrap();
        assert!(ok.validate().is_ok());
        assert_eq!(
            ok.import_origins().unwrap(),
            Some(vec!["http://localhost:4200".to_string()])
        );
        assert!(
            valid(json!({"action":"import","space":"s","allDomains":true,
            "include":["sessionStorage"],"origins":["https://app.example.com"]}))
            .is_ok()
        );
        // Without localStorage/sessionStorage, origins means nothing.
        invalid(
            json!({"action":"import","space":"s","domains":["localhost"],
            "origins":["http://localhost:4200"]}),
        );
        invalid(
            json!({"action":"import","space":"s","domains":["localhost"],
            "include":["cookies"],"origins":["http://localhost:4200"]}),
        );
        // Outside the domains.
        let outside = invalid(
            json!({"action":"import","space":"s","domains":["localhost"],
            "include":["localStorage"],"origins":["http://example.com"]}),
        );
        assert!(outside.message.contains("domains"), "{}", outside.message);
        invalid(
            json!({"action":"import","space":"s","domains":["localhost"],
            "include":["localStorage"],"origins":[]}),
        );
        invalid(
            json!({"action":"import","space":"s","domains":["localhost"],
            "include":["localStorage"],"origins":["localhost:4200"]}),
        );
        let too_many: Vec<String> = (0..=MAX_IMPORT_ORIGINS)
            .map(|i| format!("http://localhost:{}", 3000 + i))
            .collect();
        invalid(
            json!({"action":"import","space":"s","domains":["localhost"],
            "include":["localStorage"],"origins":too_many}),
        );
    }

    #[test]
    fn s040_r05_max_storage_bytes_is_bounded_and_needs_web_storage() {
        let ok = query(
            json!({"action":"import","space":"s","domains":["localhost"],
            "include":["localStorage"],"maxStorageBytes":2097152}),
        )
        .unwrap();
        assert!(ok.validate().is_ok());
        assert_eq!(ok.storage_budget_bytes(), 2_097_152);
        let default = query(
            json!({"action":"import","space":"s","domains":["localhost"],
            "include":["localStorage"]}),
        )
        .unwrap();
        assert_eq!(default.storage_budget_bytes(), DEFAULT_MAX_STORAGE_BYTES);
        invalid(
            json!({"action":"import","space":"s","domains":["localhost"],
            "include":["localStorage"],"maxStorageBytes":1024}),
        );
        invalid(
            json!({"action":"import","space":"s","domains":["localhost"],
            "include":["localStorage"],"maxStorageBytes":MAX_MAX_STORAGE_BYTES + 1}),
        );
        invalid(
            json!({"action":"import","space":"s","domains":["localhost"],
            "maxStorageBytes":2097152}),
        );
    }

    #[test]
    fn s040_r06_storage_only_sessions_survive_cookie_clears_and_serialize_counts() {
        let mut sessions = CookieSessions::default();
        let mut web = session("w", from(BrowserKind::Chrome, "Default"), vec![]);
        web.storage_keys = vec![StorageItemKey {
            area: StorageArea::Local,
            origin: "http://localhost:4200".into(),
            key: "token".into(),
        }];
        sessions.upsert(web).unwrap();
        assert_eq!(sessions.len(), 1, "a session with only web storage is kept");
        let text = serde_json::to_value(&sessions.sessions()[0]).unwrap();
        assert_eq!(
            text["localStorage"],
            json!({"origins":["http://localhost:4200"],"items":1})
        );
        assert!(text.get("sessionStorage").is_none());
        assert!(
            !text.to_string().contains("token"),
            "keys are never serialized"
        );
        assert!(sessions.prune(|_| true).is_empty());
        assert!(
            sessions.clear().is_empty(),
            "clear by domain keeps storage keys"
        );
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions.sessions()[0].cookies, 0);
    }

    #[test]
    fn s040_r06_cookie_only_sessions_serialize_exactly_as_before() {
        let text = serde_json::to_value(session(
            "c",
            from(BrowserKind::Chrome, "Default"),
            vec![key("a", ".a.com")],
        ))
        .unwrap();
        let keys: Vec<&str> = text
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert!(!keys.contains(&"localStorage") && !keys.contains(&"sessionStorage"));
    }

    #[test]
    fn s017_r19_allow_sensitive_is_import_only_and_checked() {
        let ok = query(
            json!({"action":"import","space":"s","domains":["google.com"],
            "allowSensitive":["google"]}),
        )
        .unwrap();
        assert!(ok.validate().is_ok());
        assert!(
            ok.sensitive_allowance()
                .unwrap()
                .allows(SensitivityCategory::Google)
        );
        assert!(
            valid(json!({"action":"import","space":"s","allDomains":true,"allowSensitive":true}))
                .is_ok()
        );
        let plain = query(json!({"action":"import","space":"s","domains":["google.com"]})).unwrap();
        assert!(
            plain.sensitive_allowance().unwrap().is_empty(),
            "domains alone never opt in"
        );
        let error = invalid(json!({"action":"import","space":"s","allDomains":true,
            "allowSensitive":["google","bank"]}));
        assert_eq!(error.code, "INVALID_ARGUMENT");
        assert!(error.message.contains("bank"));
        invalid(json!({"action":"clear","space":"s","allDomains":true,"allowSensitive":true}));
        invalid(json!({"action":"list","space":"s","allowSensitive":["google"]}));
        assert!(
            query(
                json!({"action":"import","space":"s","allDomains":true,"allowSensitive":"google"})
            )
            .is_err()
        );
    }

    // Unix paths and sockets; on Windows they are not absolute (spec 034).
    #[cfg(unix)]
    #[test]
    fn s017_r02_from_is_optional_shared_and_rejects_unknown_fields() {
        assert!(
            valid(json!({"action":"import","space":"s","domains":["a.com"],
            "from":{"browser":"chrome","profile":"Profile 1"}}))
            .is_ok()
        );
        assert!(
            valid(json!({"action":"import","space":"s","domains":["a.com"],
            "from":{"profile":"Default"}}))
            .is_ok()
        );
        assert!(
            valid(json!({"action":"import","space":"s","domains":["a.com"],
            "from":{"userDataDir":"/home/u/.config/x","profile":"Default"}}))
            .is_ok()
        );
        assert!(
            query(json!({"action":"import","space":"s","domains":["a.com"],
            "from":{"browser":"chrome","cookies":true}}))
            .is_err()
        );
        assert!(
            query(json!({"action":"import","space":"s","domains":["a.com"],
            "from":{"browser":"firefox"}}))
            .is_err()
        );
        assert!(
            query(json!({"action":"import","space":"s","domains":["a.com"],"bogus":1})).is_err()
        );
        invalid(json!({"action":"import","space":"s","domains":["a.com"],
            "from":{"browser":"chrome","userDataDir":"/x"}}));
        invalid(json!({"action":"import","space":"s","domains":["a.com"],"from":{}}));
        invalid(json!({"action":"import","space":"s","domains":["a.com"],
            "from":{"userDataDir":"relative/dir"}}));
    }

    #[test]
    fn s017_r02_profile_names_are_single_components() {
        for good in ["Default", "Profile 1", "Guest Profile", "System Profile"] {
            assert!(validate_profile_name(good).is_ok(), "{good}");
        }
        for bad in [
            "",
            "..",
            ".",
            "a/b",
            "a\\b",
            "x\u{0}",
            "line\nbreak",
            &"p".repeat(200),
        ] {
            assert!(validate_profile_name(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn s017_scoping_space_lease_and_action_fields() {
        // Space-scoped actions need a space; global ones refuse it.
        invalid(json!({"action":"list"}));
        invalid(json!({"action":"clear","allDomains":true}));
        assert!(valid(json!({"action":"sources"})).is_ok());
        assert!(valid(json!({"action":"default"})).is_ok());
        invalid(json!({"action":"sources","space":"s"}));
        invalid(json!({"action":"default","lease":"t"}));
        // Fields of other actions are refused instead of silently ignored.
        invalid(json!({"action":"list","space":"s","from":{"browser":"chrome"}}));
        invalid(json!({"action":"list","space":"s","allDomains":true}));
        invalid(json!({"action":"sources","domains":["a.com"]}));
        invalid(json!({"action":"import","space":"s","allDomains":true,"session":"x"}));
        invalid(json!({"action":"import","space":"s","allDomains":true,"limit":5}));
        assert!(valid(json!({"action":"list","space":"s","domains":["a.com"],"limit":10})).is_ok());
        invalid(json!({"action":"list","space":"s","limit":0}));
        invalid(json!({"action":"list","space":"s","limit":MAX_COOKIE_LIST_LIMIT + 1}));
        // Lease gating: only import and clear change the jar.
        assert!(
            query(json!({"action":"import","space":"s","allDomains":true}))
                .unwrap()
                .requires_lease()
        );
        assert!(
            query(json!({"action":"clear","space":"s","allDomains":true}))
                .unwrap()
                .requires_lease()
        );
        for action in ["list", "sources", "default", "setDefault"] {
            let mut params = json!({"action":action});
            if action == "list" {
                params["space"] = json!("s");
            }
            if action == "setDefault" {
                params["reset"] = json!(true);
            }
            assert!(!query(params).unwrap().requires_lease(), "{action}");
        }
    }

    #[test]
    fn s017_clear_takes_exactly_one_of_session_domains_all() {
        assert!(valid(json!({"action":"clear","space":"s","session":"abc"})).is_ok());
        assert!(valid(json!({"action":"clear","space":"s","domains":["a.com"]})).is_ok());
        assert!(valid(json!({"action":"clear","space":"s","allDomains":true})).is_ok());
        invalid(json!({"action":"clear","space":"s"}));
        invalid(json!({"action":"clear","space":"s","session":"abc","allDomains":true}));
        invalid(json!({"action":"clear","space":"s","session":"abc","domains":["a.com"]}));
        invalid(json!({"action":"clear","space":"s","session":""}));
        invalid(json!({"action":"clear","space":"s","allDomains":true,"includeSession":true}));
    }

    #[test]
    fn s017_set_default_takes_from_or_reset() {
        assert!(valid(json!({"action":"setDefault","from":{"browser":"brave"}})).is_ok());
        assert!(valid(json!({"action":"setDefault","reset":true})).is_ok());
        invalid(json!({"action":"setDefault"}));
        invalid(json!({"action":"setDefault","reset":false}));
        invalid(json!({"action":"setDefault","reset":true,"from":{"browser":"brave"}}));
        invalid(json!({"action":"setDefault","from":{"browser":"brave"},"space":"s"}));
        invalid(json!({"action":"import","space":"s","allDomains":true,"reset":true}));
    }

    #[test]
    fn s017_r04_domain_filters_are_normalized_and_validated() {
        assert_eq!(
            normalize_domain_filter("Gumroad.COM").unwrap(),
            "gumroad.com"
        );
        assert_eq!(
            normalize_domain_filter(".gumroad.com").unwrap(),
            "gumroad.com"
        );
        assert_eq!(
            normalize_domain_filter(" app.localhost ").unwrap(),
            "app.localhost"
        );
        assert_eq!(normalize_domain_filter("localhost").unwrap(), "localhost");
        assert_eq!(normalize_domain_filter("127.0.0.1").unwrap(), "127.0.0.1");
        for bad in [
            "",
            ".",
            "com",
            "*.gumroad.com",
            "gumroad.com/x",
            "a..b",
            "https://a.com",
            "a.com:443",
            "[::1]",
            "-",
            &format!("{}.com", "a".repeat(64)),
        ] {
            assert!(normalize_domain_filter(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn s017_r04_domain_matching_hosts_subdomains_and_parent_domain_cookies() {
        let m = cookie_domain_matches;
        assert!(m(".gumroad.com", "gumroad.com"));
        assert!(m("gumroad.com", "gumroad.com"));
        assert!(m("creator.gumroad.com", "gumroad.com"));
        assert!(m(".app.gumroad.com", "gumroad.com"));
        assert!(m("GUMROAD.com", "gumroad.com"));
        // A parent domain cookie is sent to the filtered subdomain; a parent host-only is not.
        assert!(m(".gumroad.com", "creator.gumroad.com"));
        assert!(!m("gumroad.com", "creator.gumroad.com"));
        // Look-alikes never match.
        assert!(!m("evilgumroad.com", "gumroad.com"));
        assert!(!m(".gumroad.com.evil.net", "gumroad.com"));
        assert!(!m("other.com", "gumroad.com"));
        assert!(m("127.0.0.1", "127.0.0.1"));
        assert!(!m("127.0.0.10", "127.0.0.1"));
        assert!(cookie_matches_any(
            ".b.com",
            &["a.com".into(), "b.com".into()]
        ));
    }

    fn from(browser: BrowserKind, profile: &str) -> ResolvedFrom {
        ResolvedFrom {
            browser: Some(browser),
            user_data_dir: None,
            profile: profile.into(),
            via: SourceVia::Explicit,
        }
    }
    fn key(name: &str, domain: &str) -> CookieKey {
        CookieKey {
            name: name.into(),
            domain: domain.into(),
            path: "/".into(),
        }
    }
    fn session(id: &str, source: ResolvedFrom, keys: Vec<CookieKey>) -> CookieSession {
        CookieSession {
            id: id.into(),
            source: None,
            browser: source.browser,
            user_data_dir: source.user_data_dir.clone(),
            profile: source.profile.clone(),
            domains: Some(vec!["a.com".into()]),
            all_domains: false,
            include_session: true,
            imported_at: 1,
            imported: keys.len() as u32,
            cookies: keys.len() as u32,
            resolved_from: source,
            keys,
            local_storage: None,
            session_storage: None,
            storage_keys: Vec::new(),
        }
    }

    #[test]
    fn s017_r09_sessions_add_replace_and_remove() {
        let mut sessions = CookieSessions::default();
        let chrome = from(BrowserKind::Chrome, "Profile 1");
        let brave = from(BrowserKind::Brave, "Default");
        assert!(
            sessions
                .upsert(session("c1", chrome.clone(), vec![key("a", ".a.com")]))
                .unwrap()
                .is_none()
        );
        assert!(
            sessions
                .upsert(session("b1", brave.clone(), vec![key("g", "github.com")]))
                .unwrap()
                .is_none()
        );
        assert_eq!(sessions.len(), 2);
        // Same browser + profile replaces (and returns) the old session.
        let replaced = sessions
            .upsert(session(
                "c2",
                chrome.clone(),
                vec![key("a", ".a.com"), key("b", ".a.com")],
            ))
            .unwrap()
            .expect("replaced");
        assert_eq!(replaced.id, "c1");
        assert_eq!(sessions.len(), 2);
        assert_eq!(sessions.find_source(&chrome).unwrap().id, "c2");
        assert!(sessions.get("c1").is_none());
        // Another profile of the same browser is another session.
        let other = from(BrowserKind::Chrome, "Default");
        assert!(
            sessions
                .upsert(session("c3", other, vec![key("z", "z.com")]))
                .unwrap()
                .is_none()
        );
        assert_eq!(sessions.len(), 3);
        let removed = sessions.remove("b1").expect("removed");
        assert_eq!(removed.keys, vec![key("g", "github.com")]);
        assert!(sessions.remove("b1").is_none());
        assert_eq!(sessions.len(), 2);
        assert_eq!(sessions.clear().len(), 2);
        assert!(sessions.is_empty());
    }

    #[test]
    fn s017_r09_a_later_import_takes_ownership_of_shared_keys() {
        let mut sessions = CookieSessions::default();
        let chrome = from(BrowserKind::Chrome, "Default");
        let brave = from(BrowserKind::Brave, "Default");
        sessions
            .upsert(session(
                "c",
                chrome,
                vec![key("sid", ".a.com"), key("x", ".a.com")],
            ))
            .unwrap();
        sessions
            .upsert(session("b", brave, vec![key("sid", ".a.com")]))
            .unwrap();
        assert_eq!(sessions.get("c").unwrap().keys, vec![key("x", ".a.com")]);
        assert_eq!(sessions.get("c").unwrap().cookies, 1);
        assert_eq!(sessions.get("c").unwrap().imported, 2);
        // Losing every key drops the older session.
        let edge = from(BrowserKind::Edge, "Default");
        sessions
            .upsert(session("e", edge, vec![key("x", ".a.com")]))
            .unwrap();
        assert!(sessions.get("c").is_none());
        assert_eq!(sessions.len(), 2);
    }

    #[test]
    fn s017_r09_prune_by_domain_drops_empty_sessions() {
        let mut sessions = CookieSessions::default();
        sessions
            .upsert(session(
                "c",
                from(BrowserKind::Chrome, "Default"),
                vec![key("a", ".a.com"), key("b", "b.com")],
            ))
            .unwrap();
        sessions
            .upsert(session(
                "v",
                from(BrowserKind::Vivaldi, "Default"),
                vec![key("a2", "x.a.com")],
            ))
            .unwrap();
        let filters = vec!["a.com".to_string()];
        let dropped = sessions.prune(|k| cookie_matches_any(&k.domain, &filters));
        assert_eq!(dropped, vec!["v".to_string()]);
        assert_eq!(sessions.get("c").unwrap().keys, vec![key("b", "b.com")]);
        assert_eq!(sessions.get("c").unwrap().cookies, 1);
    }

    #[test]
    fn s017_r09_sessions_are_bounded() {
        let mut sessions = CookieSessions::default();
        for i in 0..MAX_COOKIE_SESSIONS {
            let source = from(BrowserKind::Chrome, &format!("Profile {i}"));
            sessions.check_capacity(&source).unwrap();
            sessions
                .upsert(session(
                    &format!("s{i}"),
                    source,
                    vec![key("a", &format!("d{i}.com"))],
                ))
                .unwrap();
        }
        let extra = from(BrowserKind::Chrome, "Profile 99");
        assert_eq!(
            sessions.check_capacity(&extra).unwrap_err().code,
            "COOKIE_SESSION_LIMIT"
        );
        assert!(
            sessions
                .upsert(session("x", extra, vec![key("a", "x.com")]))
                .is_err()
        );
        // Replacing an existing source still fits.
        let existing = from(BrowserKind::Chrome, "Profile 0");
        assert!(sessions.check_capacity(&existing).is_ok());
        assert!(
            sessions
                .upsert(session("y", existing, vec![key("a", "d0.com")]))
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn s017_r09_session_serialization_has_no_keys_or_values() {
        let mut source = from(BrowserKind::Chrome, "Profile 1");
        source.via = SourceVia::Config;
        let entry = session(
            "id-1",
            source,
            vec![key("_gumroad_app_session", ".gumroad.com")],
        );
        let wire = serde_json::to_value(&entry).unwrap();
        assert_eq!(wire["id"], "id-1");
        assert_eq!(wire["browser"], "chrome");
        assert_eq!(wire["profile"], "Profile 1");
        assert_eq!(wire["domains"], json!(["a.com"]));
        assert_eq!(
            wire["resolvedFrom"],
            json!({"browser":"chrome","profile":"Profile 1","via":"config"})
        );
        assert_eq!(wire["imported"], 1);
        assert!(wire.get("keys").is_none());
        assert!(wire.get("userDataDir").is_none());
        assert!(wire.get("allDomains").is_none());
        assert!(!wire.to_string().contains("_gumroad_app_session"));
    }

    #[test]
    fn s017_signout_risk_matches_google_hosts_subdomains_and_country_domains() {
        assert_eq!(
            signout_risk_domain("google.com").as_deref(),
            Some("google.com")
        );
        assert_eq!(
            signout_risk_domain(".google.com").as_deref(),
            Some("google.com")
        );
        assert_eq!(
            signout_risk_domain("Accounts.Google.com").as_deref(),
            Some("google.com")
        );
        assert_eq!(
            signout_risk_domain(".youtube.com").as_deref(),
            Some("youtube.com")
        );
        assert_eq!(
            signout_risk_domain("mail.gmail.com").as_deref(),
            Some("gmail.com")
        );
        assert_eq!(
            signout_risk_domain("lh3.googleusercontent.com").as_deref(),
            Some("googleusercontent.com")
        );
        assert_eq!(
            signout_risk_domain(".google.es").as_deref(),
            Some("google.es")
        );
        assert_eq!(
            signout_risk_domain("www.google.co.uk").as_deref(),
            Some("google.co.uk")
        );
        assert_eq!(
            signout_risk_domain("youtube.com.mx").as_deref(),
            Some("youtube.com.mx")
        );
    }

    #[test]
    fn s017_signout_risk_ignores_lookalikes_and_other_sites() {
        for host in [
            "gumroad.com",
            "notgoogle.com",
            "google.com.evil.example",
            "google.example.org",
            "mygoogle.es",
            "app.localhost",
            "googlecom",
            "",
            ".",
        ] {
            assert_eq!(signout_risk_domain(host), None, "{host}");
        }
    }

    #[test]
    fn s017_import_warnings_group_risky_hosts_and_stay_empty_otherwise() {
        let none = PolicySkips::default();
        assert!(import_warnings(["gumroad.com", ".app.localhost"], &none).is_empty());
        assert!(import_warnings(std::iter::empty(), &none).is_empty());
        let warnings = import_warnings(
            [
                ".google.com",
                "accounts.google.com",
                ".youtube.com",
                "gumroad.com",
            ],
            &PolicySkips::default(),
        );
        assert_eq!(warnings.len(), 1);
        let warning = &warnings[0];
        assert_eq!(warning.code, SOURCE_SIGNOUT_RISK);
        assert_eq!(warning.domains, ["google.com", "youtube.com"]);
        assert!(
            warning.message.contains("source browser"),
            "{}",
            warning.message
        );
        let wire = serde_json::to_value(warning).unwrap();
        assert_eq!(wire["code"], "SOURCE_SIGNOUT_RISK");
        assert_eq!(wire["domains"], json!(["google.com", "youtube.com"]));
        assert_eq!(
            signout_risk_domains(["b.youtube.com", "google.com", ".google.com"]),
            ["google.com", "youtube.com"]
        );
    }
}
