//! Cookie store reader: Chromium's `Cookies` SQLite (copied privately), filtered by
//! domain, decrypted with `os_crypt`, mapped to a neutral [`ImportedCookie`].
//!
//! No value ever reaches `Debug`, errors or the report: only names, domains and counts.

use crate::crypto::{self, DecryptError, GcmKey, Key, Scheme};
use crate::keyring::{Keyring, unavailable};
use crate::platform::{MAC_ITERATIONS, Platform};
use crate::source::PrivateCopy;
use nautaz_protocol::{
    BrowserKind, CommandError, MAX_IMPORT_COOKIES, PolicySkips, SensitiveAllowance,
    cookie_matches_any, cookie_verdict,
};
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::Path;

/// Microseconds between 1601-01-01 (Chromium/CEF base time) and the Unix epoch.
pub const WINDOWS_EPOCH_OFFSET_US: i64 = 11_644_473_600_000_000;

pub fn now_chromium_us() -> i64 {
    let unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_micros() as i64);
    unix + WINDOWS_EPOCH_OFFSET_US
}

/// Chromium base time (µs since 1601) → Unix milliseconds.
pub fn chromium_to_unix_ms(value: i64) -> i64 {
    (value - WINDOWS_EPOCH_OFFSET_US) / 1_000
}

/// CEF `cef_cookie_same_site_t` order (DB value + 1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SameSite {
    Unspecified,
    NoRestriction,
    Lax,
    Strict,
}
impl SameSite {
    /// DB `samesite`: -1 unspecified, 0 none, 1 lax, 2 strict.
    pub fn from_db(value: i64) -> Self {
        match value {
            0 => Self::NoRestriction,
            1 => Self::Lax,
            2 => Self::Strict,
            _ => Self::Unspecified,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Priority {
    Low,
    Medium,
    High,
}
impl Priority {
    /// DB `priority`: 0 low, 1 medium, 2 high.
    pub fn from_db(value: i64) -> Self {
        match value {
            0 => Self::Low,
            2 => Self::High,
            _ => Self::Medium,
        }
    }
}

/// One cookie ready to be set into a space. `value` is secret: `Debug` redacts it.
#[derive(Clone, PartialEq, Eq)]
pub struct ImportedCookie {
    pub name: String,
    pub value: String,
    /// As stored: leading dot = domain cookie, bare host = host-only.
    pub domain: String,
    pub path: String,
    pub secure: bool,
    pub http_only: bool,
    pub same_site: SameSite,
    pub priority: Priority,
    /// µs since 1601; `None` = session cookie.
    pub expires: Option<i64>,
    pub creation: i64,
    pub last_access: i64,
    /// DB `source_scheme`: 0 unset, 1 non-secure, 2 secure.
    pub source_scheme: i64,
}
impl std::fmt::Debug for ImportedCookie {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ImportedCookie")
            .field("name", &self.name)
            .field("value", &"[redacted]")
            .field("domain", &self.domain)
            .field("path", &self.path)
            .field("secure", &self.secure)
            .field("http_only", &self.http_only)
            .field("same_site", &self.same_site)
            .field("expires", &self.expires)
            .finish()
    }
}
impl ImportedCookie {
    pub fn host_only(&self) -> bool {
        !self.domain.starts_with('.')
    }
    pub fn host(&self) -> &str {
        self.domain.trim_start_matches('.')
    }
    /// `__Host-` cookies: no domain, path `/`, secure.
    pub fn host_prefixed(&self) -> bool {
        self.name.starts_with("__Host-")
    }
    /// URL handed to the cookie manager: `https` for secure cookies (or a secure source
    /// scheme), `http` otherwise, so the cookie keeps the scheme it was set from.
    pub fn set_url(&self) -> String {
        let scheme = if self.secure || self.source_scheme == 2 || self.host_prefixed() {
            "https"
        } else {
            "http"
        };
        let path = if self.host_prefixed() || !self.path.starts_with('/') {
            "/"
        } else {
            &self.path
        };
        format!("{scheme}://{}{path}", self.host())
    }
}

/// One DB row. `Debug` never shows the value columns.
pub struct RawRow {
    pub host_key: String,
    pub name: String,
    pub value: String,
    pub encrypted_value: Vec<u8>,
    pub path: String,
    pub expires_utc: i64,
    pub creation_utc: i64,
    pub last_access_utc: i64,
    pub is_secure: bool,
    pub is_httponly: bool,
    pub is_persistent: bool,
    pub samesite: i64,
    pub priority: i64,
    pub source_scheme: i64,
    pub top_frame_site_key: String,
}
impl std::fmt::Debug for RawRow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RawRow")
            .field("host_key", &self.host_key)
            .field("name", &self.name)
            .field("value", &"[redacted]")
            .field("encrypted_value", &"[redacted]")
            .finish_non_exhaustive()
    }
}

fn unreadable(error: impl std::fmt::Display) -> CommandError {
    CommandError::new(
        "COOKIE_DB_UNREADABLE",
        format!("the browser cookie store cannot be read: {error}"),
    )
}

/// Read every row of a (private copy of a) cookie DB and its `meta.version`.
pub fn read_rows(db: &Path) -> Result<(i64, Vec<RawRow>), CommandError> {
    use rusqlite::{Connection, OpenFlags};
    let connection = Connection::open_with_flags(
        db,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(unreadable)?;
    let version: i64 = connection
        .query_row("SELECT value FROM meta WHERE key = 'version'", [], |row| {
            row.get::<_, String>(0)
        })
        .map_err(unreadable)?
        .parse()
        .map_err(unreadable)?;
    let mut columns = std::collections::HashSet::new();
    {
        let mut info = connection
            .prepare("PRAGMA table_info(cookies)")
            .map_err(unreadable)?;
        let names = info
            .query_map([], |row| row.get::<_, String>(1))
            .map_err(unreadable)?;
        for name in names {
            columns.insert(name.map_err(unreadable)?);
        }
    }
    let optional = |name: &str, fallback: &str| {
        if columns.contains(name) {
            name.to_string()
        } else {
            fallback.to_string()
        }
    };
    let sql = format!(
        "SELECT host_key, name, value, encrypted_value, path, expires_utc, creation_utc, \
         {last_access}, is_secure, is_httponly, {persistent}, {samesite}, {priority}, \
         {scheme}, {top_frame} FROM cookies",
        last_access = optional("last_access_utc", "0"),
        persistent = optional("is_persistent", "(expires_utc != 0)"),
        samesite = optional("samesite", "-1"),
        priority = optional("priority", "1"),
        scheme = optional("source_scheme", "0"),
        top_frame = optional("top_frame_site_key", "''"),
    );
    let mut statement = connection.prepare(&sql).map_err(unreadable)?;
    let rows = statement
        .query_map([], |row| {
            Ok(RawRow {
                host_key: row.get(0)?,
                name: row.get(1)?,
                value: row.get(2)?,
                encrypted_value: row.get::<_, Option<Vec<u8>>>(3)?.unwrap_or_default(),
                path: row.get(4)?,
                expires_utc: row.get(5)?,
                creation_utc: row.get(6)?,
                last_access_utc: row.get(7)?,
                is_secure: row.get::<_, i64>(8)? != 0,
                is_httponly: row.get::<_, i64>(9)? != 0,
                is_persistent: row.get::<_, i64>(10)? != 0,
                samesite: row.get(11)?,
                priority: row.get(12)?,
                source_scheme: row.get(13)?,
                top_frame_site_key: row.get::<_, Option<String>>(14)?.unwrap_or_default(),
            })
        })
        .map_err(unreadable)?;
    let rows: Result<Vec<RawRow>, _> = rows.collect();
    Ok((version, rows.map_err(unreadable)?))
}

/// What to import.
#[derive(Debug, Clone)]
pub struct ImportOptions {
    /// Normalized domain filters; `None` = every domain (`allDomains:true`).
    pub domains: Option<Vec<String>>,
    pub include_session: bool,
    /// Current time in µs since 1601.
    pub now: i64,
    /// Browser owning the profile (keyring entry); `None` tries every known one.
    pub browser: Option<BrowserKind>,
    /// Sensitive-site categories the request opted in to (spec 017 R19; none by default).
    pub allowance: SensitiveAllowance,
    /// Spec 042-C: how the profile's values are encrypted (the OS that wrote them).
    pub platform: Platform,
    /// Spec 042-C: the profile's user data dir (Windows reads its key from `Local State`).
    pub user_data_dir: std::path::PathBuf,
}

/// Counts of one import (no values).
#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ImportReport {
    /// Rows in the store.
    pub found: u32,
    /// Cookies decrypted and ready to set.
    pub candidates: u32,
    /// Skipped rows by reason: `filtered`, `deviceBound`, `sensitive`, `partitioned`,
    /// `session`, `expired`, `decryptFailed`, `hashMismatch`, `invalid`, `limit`.
    pub skipped: BTreeMap<String, u32>,
    /// Per-category / device-bound detail of the policy skips (domains, never values).
    #[serde(skip)]
    pub policy: PolicySkips,
    /// `meta.version` of the store.
    pub db_version: i64,
    /// `v10` / `v11` / `plain` rows among the candidates.
    pub schemes: BTreeMap<String, u32>,
}
impl ImportReport {
    pub fn skip(&mut self, reason: &str) {
        *self.skipped.entry(reason.to_string()).or_default() += 1;
    }
}

/// A key from the system store, ready for its platform's cipher.
enum OsKey {
    Cbc(Key),
    Gcm(GcmKey),
}
impl OsKey {
    fn open(&self, row: &RawRow, version: i64) -> Result<zeroize::Zeroizing<String>, DecryptError> {
        match self {
            Self::Cbc(key) => {
                crypto::decrypt_value(&row.encrypted_value, key, &row.host_key, version)
            }
            Self::Gcm(key) => {
                crypto::decrypt_gcm_value(&row.encrypted_value, key, &row.host_key, version)
            }
        }
    }
}

/// Picks the system-store key lazily: only when a selected row needs it (Linux `v11`,
/// macOS `v10`, Windows `v10`/`v11`). Linux `v10` uses the fixed key.
struct KeyChain<'a> {
    keyring: &'a dyn Keyring,
    browser: Option<BrowserKind>,
    platform: Platform,
    user_data_dir: &'a Path,
    v10: Key,
    os: Option<Option<OsKey>>,
}
impl KeyChain<'_> {
    fn make(&self, secret: &[u8]) -> Option<OsKey> {
        match self.platform {
            Platform::Linux => Some(OsKey::Cbc(crypto::derive_key(secret))),
            Platform::MacOs => Some(OsKey::Cbc(crypto::derive_key_iterations(
                secret,
                MAC_ITERATIONS,
            ))),
            Platform::Windows => GcmKey::from_slice(secret).map(OsKey::Gcm),
        }
    }

    /// Find the key that opens `sample` (a selected value that needs the store): the
    /// profile's browser first, then every known browser when unknown (custom dir).
    fn os_key_for(
        &mut self,
        sample: &RawRow,
        version: i64,
    ) -> Result<Option<&OsKey>, CommandError> {
        if self.os.is_none() {
            let candidates: Vec<BrowserKind> = match self.browser {
                Some(browser) => vec![browser],
                None => BrowserKind::ALL.to_vec(),
            };
            let mut chosen = None;
            let mut last_error = None;
            let mut answered = false;
            for browser in candidates {
                match self.keyring.password(browser, self.user_data_dir) {
                    Ok(Some(secret)) => {
                        answered = true;
                        if let Some(key) = self.make(&secret)
                            && key.open(sample, version).is_ok()
                        {
                            chosen = Some(key);
                            break;
                        }
                    }
                    Ok(None) => answered = true,
                    Err(error) => last_error = Some(error),
                }
            }
            if chosen.is_none() && !answered {
                return Err(last_error.unwrap_or_else(|| unavailable("no answer")));
            }
            if chosen.is_none() && last_error.is_none() && self.browser.is_some() {
                // The store answered without a key that opens this profile.
                return Err(unavailable(
                    "no key in the system store opens the encrypted cookies of this profile",
                ));
            }
            self.os = Some(chosen);
        }
        Ok(self.os.as_ref().and_then(Option::as_ref))
    }

    /// Decrypt one stored value with the scheme of its platform, or say why not.
    fn decrypt(
        &mut self,
        row: &RawRow,
        version: i64,
    ) -> Result<Result<(zeroize::Zeroizing<String>, &'static str), DecryptError>, CommandError>
    {
        let scheme = crypto::scheme_of(&row.encrypted_value);
        let label = match scheme {
            Some(Scheme::V10) => "v10",
            Some(Scheme::V11) => "v11",
            Some(Scheme::V20) => "v20",
            None => return Ok(Err(DecryptError::UnknownScheme)),
        };
        let needs_store = match (self.platform, scheme) {
            (Platform::Linux, Some(Scheme::V10)) => {
                return Ok(crypto::decrypt_value(
                    &row.encrypted_value,
                    &self.v10,
                    &row.host_key,
                    version,
                )
                .map(|value| (value, label)));
            }
            (Platform::Windows, Some(Scheme::V20)) => return Ok(Err(DecryptError::AppBound)),
            (Platform::Linux, Some(Scheme::V11))
            | (Platform::MacOs, Some(Scheme::V10))
            | (Platform::Windows, Some(Scheme::V10 | Scheme::V11)) => true,
            _ => false,
        };
        if !needs_store {
            return Ok(Err(DecryptError::UnknownScheme));
        }
        let Some(key) = self.os_key_for(row, version)? else {
            return Ok(Err(DecryptError::Failed));
        };
        Ok(key.open(row, version).map(|value| (value, label)))
    }
}

/// Filter, decrypt and map rows. Fails only when selected `v11` rows need a keyring that
/// is unavailable.
pub fn process_rows(
    rows: &[RawRow],
    version: i64,
    options: &ImportOptions,
    keyring: &dyn Keyring,
) -> Result<(Vec<ImportedCookie>, ImportReport), CommandError> {
    let mut report = ImportReport {
        found: rows.len() as u32,
        db_version: version,
        ..ImportReport::default()
    };
    let mut keys = KeyChain {
        keyring,
        browser: options.browser,
        platform: options.platform,
        user_data_dir: &options.user_data_dir,
        v10: crypto::derive_key(crypto::V10_PASSWORD),
        os: None,
    };
    let mut cookies = Vec::new();
    for row in rows {
        if let Some(domains) = &options.domains
            && !cookie_matches_any(&row.host_key, domains)
        {
            report.skip("filtered");
            continue;
        }
        // Policy before anything else: a refused row is never decrypted.
        let verdict = cookie_verdict(&row.name, &row.host_key, &options.allowance);
        if let Some(reason) = report.policy.record(&verdict, &row.host_key) {
            report.skip(reason);
            continue;
        }
        if !row.top_frame_site_key.is_empty() {
            report.skip("partitioned");
            continue;
        }
        let session = !row.is_persistent || row.expires_utc == 0;
        if session && !options.include_session {
            report.skip("session");
            continue;
        }
        if !session && row.expires_utc <= options.now {
            report.skip("expired");
            continue;
        }
        if row.name.is_empty() && row.host_key.is_empty() {
            report.skip("invalid");
            continue;
        }
        let (value, scheme) = if row.encrypted_value.is_empty() {
            (zeroize::Zeroizing::new(row.value.clone()), "plain")
        } else {
            match keys.decrypt(row, version)? {
                Ok(decrypted) => decrypted,
                Err(error) => {
                    report.skip(error.reason());
                    continue;
                }
            }
        };
        if cookies.len() >= MAX_IMPORT_COOKIES {
            report.skip("limit");
            continue;
        }
        *report.schemes.entry(scheme.to_string()).or_default() += 1;
        cookies.push(ImportedCookie {
            name: row.name.clone(),
            value: value.to_string(),
            domain: row.host_key.clone(),
            path: if row.path.is_empty() {
                "/".into()
            } else {
                row.path.clone()
            },
            secure: row.is_secure,
            http_only: row.is_httponly,
            same_site: SameSite::from_db(row.samesite),
            priority: Priority::from_db(row.priority),
            expires: (!session).then_some(row.expires_utc),
            creation: row.creation_utc,
            last_access: row.last_access_utc,
            source_scheme: row.source_scheme,
        });
    }
    report.candidates = cookies.len() as u32;
    Ok((cookies, report))
}

/// Copy the profile's cookie store privately, read and process it.
pub fn read_profile_cookies(
    profile_dir: &Path,
    options: &ImportOptions,
    keyring: &dyn Keyring,
) -> Result<(Vec<ImportedCookie>, ImportReport), CommandError> {
    let db = crate::source::cookie_db(profile_dir).ok_or_else(|| {
        CommandError::new(
            "COOKIE_DB_UNREADABLE",
            "this profile has no cookie store (Cookies or Network/Cookies)",
        )
    })?;
    let copy = PrivateCopy::of(&db)?;
    let (version, rows) = read_rows(copy.path())?;
    drop(copy);
    process_rows(&rows, version, options, keyring)
}

#[cfg(test)]
pub(crate) mod testdb {
    use super::*;

    pub struct Row<'a> {
        pub host: &'a str,
        pub name: &'a str,
        pub value: &'a str,
        pub encrypted: Option<Vec<u8>>,
        pub path: &'a str,
        pub expires: i64,
        pub persistent: bool,
        pub secure: bool,
        pub httponly: bool,
        pub samesite: i64,
        pub priority: i64,
        pub top_frame: &'a str,
    }
    impl<'a> Row<'a> {
        pub fn new(host: &'a str, name: &'a str) -> Self {
            Row {
                host,
                name,
                value: "",
                encrypted: None,
                path: "/",
                expires: now_chromium_us() + 3_600_000_000,
                persistent: true,
                secure: false,
                httponly: false,
                samesite: -1,
                priority: 1,
                top_frame: "",
            }
        }
    }

    /// A v24-schema cookie DB (the columns Chromium 154 writes).
    pub fn write_db(path: &Path, version: i64, rows: &[Row]) {
        let connection = rusqlite::Connection::open(path).unwrap();
        connection
            .execute_batch(
                "CREATE TABLE meta(key LONGVARCHAR NOT NULL UNIQUE PRIMARY KEY, value LONGVARCHAR);
                 CREATE TABLE cookies(creation_utc INTEGER NOT NULL, host_key TEXT NOT NULL,
                   top_frame_site_key TEXT NOT NULL, name TEXT NOT NULL, value TEXT NOT NULL,
                   encrypted_value BLOB NOT NULL, path TEXT NOT NULL, expires_utc INTEGER NOT NULL,
                   is_secure INTEGER NOT NULL, is_httponly INTEGER NOT NULL,
                   last_access_utc INTEGER NOT NULL, has_expires INTEGER NOT NULL,
                   is_persistent INTEGER NOT NULL, priority INTEGER NOT NULL,
                   samesite INTEGER NOT NULL, source_scheme INTEGER NOT NULL,
                   source_port INTEGER NOT NULL, last_update_utc INTEGER NOT NULL,
                   source_type INTEGER NOT NULL, has_cross_site_ancestor INTEGER NOT NULL);",
            )
            .unwrap();
        connection
            .execute(
                "INSERT INTO meta VALUES('version', ?1)",
                [version.to_string()],
            )
            .unwrap();
        for row in rows {
            let expires = if row.persistent { row.expires } else { 0 };
            connection
                .execute(
                    "INSERT INTO cookies VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?1,?11,?12,?13,?14,?15,443,?1,0,0)",
                    rusqlite::params![
                        now_chromium_us(),
                        row.host,
                        row.top_frame,
                        row.name,
                        row.value,
                        row.encrypted.clone().unwrap_or_default(),
                        row.path,
                        expires,
                        row.secure as i64,
                        row.httponly as i64,
                        row.persistent as i64,
                        row.persistent as i64,
                        row.priority,
                        row.samesite,
                        if row.secure { 2 } else { 1 },
                    ],
                )
                .unwrap();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testdb::*;
    use super::*;
    use crate::crypto::{V10_PASSWORD, derive_key, encrypt_value};
    use crate::keyring::fixed::FixedKeyring;
    use crate::source::testutil::TempDir;
    use std::collections::HashMap;

    const KEYRING_SECRET: &[u8] = b"synthetic-v11-secret";

    fn keyring(unavailable: bool) -> FixedKeyring {
        FixedKeyring {
            passwords: HashMap::from([(BrowserKind::Chrome, KEYRING_SECRET.to_vec())]),
            unavailable,
            calls: Default::default(),
        }
    }
    fn v10(value: &str, host: &str) -> Option<Vec<u8>> {
        Some(encrypt_value(
            value,
            &derive_key(V10_PASSWORD),
            Scheme::V10,
            host,
            24,
        ))
    }
    fn v11(value: &str, host: &str) -> Option<Vec<u8>> {
        Some(encrypt_value(
            value,
            &derive_key(KEYRING_SECRET),
            Scheme::V11,
            host,
            24,
        ))
    }
    fn options(domains: Option<&[&str]>) -> ImportOptions {
        ImportOptions {
            domains: domains.map(|d| d.iter().map(|s| s.to_string()).collect()),
            include_session: true,
            now: now_chromium_us(),
            browser: Some(BrowserKind::Chrome),
            allowance: SensitiveAllowance::none(),
            platform: Platform::Linux,
            user_data_dir: std::path::PathBuf::from("/nonexistent"),
        }
    }
    fn fixture() -> (TempDir, std::path::PathBuf) {
        let tmp = TempDir::new("cookies");
        let profile = tmp.path().join("Default");
        std::fs::create_dir_all(&profile).unwrap();
        let mut rows = vec![
            Row {
                encrypted: v10("s3cr3t-session", ".gumroad.com"),
                httponly: true,
                secure: true,
                samesite: 1,
                ..Row::new(".gumroad.com", "_gumroad_app_session")
            },
            Row {
                encrypted: v10("host-only", "creator.gumroad.com"),
                samesite: 2,
                priority: 2,
                ..Row::new("creator.gumroad.com", "host_only")
            },
            Row {
                encrypted: v10("other", "github.com"),
                ..Row::new("github.com", "gh")
            },
            Row {
                encrypted: v10("old", ".gumroad.com"),
                expires: now_chromium_us() - 1_000_000,
                ..Row::new(".gumroad.com", "expired")
            },
            Row {
                encrypted: v10("chips", ".gumroad.com"),
                top_frame: "https://shop.example",
                ..Row::new(".gumroad.com", "partitioned")
            },
            Row {
                encrypted: v10("browser-session", ".gumroad.com"),
                persistent: false,
                ..Row::new(".gumroad.com", "sess")
            },
            Row {
                value: "plain-value",
                ..Row::new("gumroad.com", "plain")
            },
            Row {
                encrypted: v10("moved", ".evil.com"),
                ..Row::new(".gumroad.com", "copied_row")
            },
        ];
        rows.push(Row {
            encrypted: v11("keyring-protected", ".gumroad.com"),
            samesite: 0,
            ..Row::new(".gumroad.com", "v11_cookie")
        });
        write_db(&profile.join("Cookies"), 24, &rows);
        (tmp, profile)
    }

    #[test]
    fn s017_r05_reads_filters_decrypts_and_counts() {
        let (_tmp, profile) = fixture();
        let ring = keyring(false);
        let (cookies, report) =
            read_profile_cookies(&profile, &options(Some(&["gumroad.com"])), &ring).unwrap();
        let names: Vec<&str> = cookies.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "_gumroad_app_session",
                "host_only",
                "sess",
                "plain",
                "v11_cookie"
            ]
        );
        assert_eq!(report.found, 9);
        assert_eq!(report.candidates, 5);
        let skipped: Vec<(&str, u32)> = report
            .skipped
            .iter()
            .map(|(k, v)| (k.as_str(), *v))
            .collect();
        assert_eq!(
            skipped,
            vec![
                ("expired", 1),
                ("filtered", 1),
                ("hashMismatch", 1),
                ("partitioned", 1)
            ]
        );
        assert_eq!(report.schemes.get("v10"), Some(&3));
        assert_eq!(report.schemes.get("v11"), Some(&1));
        assert_eq!(report.schemes.get("plain"), Some(&1));
        assert_eq!(ring.calls.get(), 1, "the keyring is asked once");
        let main = &cookies[0];
        assert_eq!(main.value, "s3cr3t-session");
        assert!(main.secure && main.http_only && !main.host_only());
        assert_eq!(main.same_site, SameSite::Lax);
        assert_eq!(cookies[1].same_site, SameSite::Strict);
        assert_eq!(cookies[1].priority, Priority::High);
        assert!(cookies[1].host_only());
        assert_eq!(cookies[2].expires, None, "session cookie");
        assert!(cookies[0].expires.is_some());
        assert_eq!(cookies[4].value, "keyring-protected");
        assert_eq!(cookies[4].same_site, SameSite::NoRestriction);
    }

    #[test]
    fn s017_r17_r19_policy_skips_before_decrypting_and_honours_opt_in() {
        let tmp = TempDir::new("cookies-policy");
        let profile = tmp.path().join("Default");
        std::fs::create_dir_all(&profile).unwrap();
        let rows = vec![
            Row {
                encrypted: v11("google-sid", ".google.com"),
                ..Row::new(".google.com", "SID")
            },
            Row {
                encrypted: v10("li", ".linkedin.com"),
                ..Row::new(".linkedin.com", "li_at")
            },
            Row {
                encrypted: v10("cf", ".gumroad.com"),
                ..Row::new(".gumroad.com", "cf_clearance")
            },
            Row {
                encrypted: v10("bm", ".gumroad.com"),
                ..Row::new(".gumroad.com", "__cf_bm")
            },
            Row {
                encrypted: v10("ok", ".gumroad.com"),
                ..Row::new(".gumroad.com", "_gumroad_app_session")
            },
        ];
        write_db(&profile.join("Cookies"), 24, &rows);
        // Default: only the ordinary cookie; the v11 Google row never asks the keyring.
        let ring = keyring(false);
        let (cookies, report) = read_profile_cookies(&profile, &options(None), &ring).unwrap();
        let names: Vec<&str> = cookies.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["_gumroad_app_session"]);
        assert_eq!(report.skipped.get("sensitive"), Some(&2));
        assert_eq!(report.skipped.get("deviceBound"), Some(&2));
        assert_eq!(ring.calls.get(), 0, "refused rows are never decrypted");
        assert_eq!(report.policy.sensitive.len(), 2);
        assert_eq!(report.policy.device_bound.count, 2);
        // Domains alone never opt in.
        let (cookies, report) =
            read_profile_cookies(&profile, &options(Some(&["google.com"])), &ring).unwrap();
        assert!(cookies.is_empty());
        assert_eq!(report.skipped.get("sensitive"), Some(&1));
        // Opt in to google: the v11 row is decrypted; device-bound stays refused.
        let mut opts = options(None);
        opts.allowance = SensitiveAllowance::of([nautaz_protocol::SensitivityCategory::Google]);
        let (cookies, report) = read_profile_cookies(&profile, &opts, &ring).unwrap();
        let names: Vec<&str> = cookies.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["SID", "_gumroad_app_session"]);
        assert_eq!(
            report.skipped.get("sensitive"),
            Some(&1),
            "linkedin still skipped"
        );
        assert_eq!(report.skipped.get("deviceBound"), Some(&2));
        opts.allowance = SensitiveAllowance::all();
        let (cookies, report) = read_profile_cookies(&profile, &opts, &ring).unwrap();
        assert_eq!(cookies.len(), 3);
        assert_eq!(report.skipped.get("deviceBound"), Some(&2));
        assert!(!format!("{report:?}").contains("google-sid"));
    }

    fn ring_with(secret: &[u8]) -> FixedKeyring {
        FixedKeyring {
            passwords: HashMap::from([(BrowserKind::Edge, secret.to_vec())]),
            unavailable: false,
            calls: std::cell::Cell::new(0),
        }
    }

    #[test]
    fn s042c_c06_windows_profile_opens_v10_with_the_local_state_key_and_skips_v20() {
        let tmp = TempDir::new("win");
        let profile = tmp.path().join("Default");
        std::fs::create_dir_all(profile.join("Network")).unwrap();
        let key = [5u8; 32];
        let gcm = |value: &str, host: &str| {
            Some(crate::crypto::encrypt_gcm_value(
                value, &key, [1; 12], host, 24,
            ))
        };
        let mut app_bound = gcm("bound", ".shop.test").unwrap();
        app_bound[..3].copy_from_slice(b"v20");
        write_db(
            &profile.join("Network/Cookies"),
            24,
            &[
                Row {
                    encrypted: gcm("w-session", ".shop.test"),
                    ..Row::new(".shop.test", "sid")
                },
                Row {
                    encrypted: Some(app_bound),
                    ..Row::new(".shop.test", "bound")
                },
            ],
        );
        let mut opts = options(None);
        opts.platform = Platform::Windows;
        opts.browser = Some(BrowserKind::Edge);
        opts.user_data_dir = tmp.path().to_path_buf();
        let ring = ring_with(&key);
        let (cookies, report) = read_profile_cookies(&profile, &opts, &ring).unwrap();
        assert_eq!(cookies.len(), 1);
        assert_eq!(
            (cookies[0].name.as_str(), cookies[0].value.as_str()),
            ("sid", "w-session")
        );
        assert_eq!(report.skipped.get("appBound"), Some(&1));
        assert_eq!(report.schemes.get("v10"), Some(&1));
        // A key of the wrong size (not a Windows key) opens nothing: the store is wrong.
        let error = read_profile_cookies(&profile, &opts, &ring_with(b"short")).unwrap_err();
        assert_eq!(error.code, "COOKIE_KEYRING_UNAVAILABLE");
        // The Linux reading of the same rows never applies the Windows cipher.
        opts.platform = Platform::Linux;
        let (cookies, report) = read_profile_cookies(&profile, &opts, &ring).unwrap();
        assert!(cookies.is_empty());
        assert_eq!(report.skipped.get("decryptFailed"), Some(&2));
    }

    #[test]
    fn s042c_c06_macos_profile_opens_v10_with_the_keychain_password() {
        let tmp = TempDir::new("mac");
        let profile = tmp.path().join("Default");
        std::fs::create_dir_all(&profile).unwrap();
        let secret = b"keychain-secret";
        let key = crate::crypto::derive_key_iterations(secret, crate::platform::MAC_ITERATIONS);
        write_db(
            &profile.join("Cookies"),
            24,
            &[Row {
                encrypted: Some(encrypt_value(
                    "m-session",
                    &key,
                    Scheme::V10,
                    ".shop.test",
                    24,
                )),
                ..Row::new(".shop.test", "sid")
            }],
        );
        let mut opts = options(None);
        opts.platform = Platform::MacOs;
        opts.browser = Some(BrowserKind::Edge);
        let (cookies, _) = read_profile_cookies(&profile, &opts, &ring_with(secret)).unwrap();
        assert_eq!(cookies[0].value, "m-session");
        // No Keychain item for the browser: a clear error, nothing imported.
        let empty = FixedKeyring {
            passwords: HashMap::new(),
            unavailable: false,
            calls: std::cell::Cell::new(0),
        };
        let error = read_profile_cookies(&profile, &opts, &empty).unwrap_err();
        assert_eq!(error.code, "COOKIE_KEYRING_UNAVAILABLE");
    }

    #[test]
    fn s017_r05_session_cookies_can_be_excluded_and_all_domains_selected() {
        let (_tmp, profile) = fixture();
        let mut opts = options(None);
        opts.include_session = false;
        let (cookies, report) = read_profile_cookies(&profile, &opts, &keyring(false)).unwrap();
        assert!(cookies.iter().all(|c| c.name != "sess"));
        assert!(cookies.iter().any(|c| c.name == "gh"));
        assert_eq!(report.skipped.get("session"), Some(&1));
        assert_eq!(report.skipped.get("filtered"), None);
    }

    #[test]
    fn s017_r06_keyring_only_when_needed_and_errors_are_typed() {
        let (_tmp, profile) = fixture();
        // github.com has only v10 rows: the keyring is never asked.
        let ring = keyring(true);
        let (cookies, _) =
            read_profile_cookies(&profile, &options(Some(&["github.com"])), &ring).unwrap();
        assert_eq!(cookies.len(), 1);
        assert_eq!(ring.calls.get(), 0);
        // A selected v11 row with no keyring is a typed error.
        let error =
            read_profile_cookies(&profile, &options(Some(&["gumroad.com"])), &ring).unwrap_err();
        assert_eq!(error.code, "COOKIE_KEYRING_UNAVAILABLE");
        // Unknown browser (custom dir): every keyring entry is tried until one opens it.
        let mut opts = options(Some(&["gumroad.com"]));
        opts.browser = None;
        let ring = FixedKeyring {
            passwords: HashMap::from([
                (BrowserKind::Brave, b"wrong".to_vec()),
                (BrowserKind::Chromium, KEYRING_SECRET.to_vec()),
            ]),
            unavailable: false,
            calls: Default::default(),
        };
        let (cookies, _) = read_profile_cookies(&profile, &opts, &ring).unwrap();
        assert!(cookies.iter().any(|c| c.name == "v11_cookie"));
        // A known browser without an entry: typed error, not a silent skip.
        let empty = FixedKeyring {
            passwords: HashMap::new(),
            unavailable: false,
            calls: Default::default(),
        };
        assert_eq!(
            read_profile_cookies(&profile, &options(Some(&["gumroad.com"])), &empty)
                .unwrap_err()
                .code,
            "COOKIE_KEYRING_UNAVAILABLE"
        );
    }

    #[test]
    fn s017_r07_values_never_appear_in_debug_or_reports() {
        let (_tmp, profile) = fixture();
        let (cookies, report) =
            read_profile_cookies(&profile, &options(None), &keyring(false)).unwrap();
        let debug = format!(
            "{cookies:?} {report:?} {}",
            serde_json::to_string(&report).unwrap()
        );
        for secret in [
            "s3cr3t-session",
            "host-only",
            "keyring-protected",
            "plain-value",
            "browser-session",
        ] {
            assert!(!debug.contains(secret), "{secret} leaked");
        }
        assert!(debug.contains("_gumroad_app_session"));
        let rows = read_rows(&profile.join("Cookies")).unwrap().1;
        assert!(!format!("{rows:?}").contains("plain-value"));
    }

    #[test]
    fn s017_r05_unreadable_or_missing_store() {
        let tmp = TempDir::new("nostore");
        assert_eq!(
            read_profile_cookies(tmp.path(), &options(None), &keyring(false))
                .unwrap_err()
                .code,
            "COOKIE_DB_UNREADABLE"
        );
        std::fs::write(tmp.path().join("Cookies"), b"not sqlite at all, just bytes").unwrap();
        assert_eq!(
            read_profile_cookies(tmp.path(), &options(None), &keyring(false))
                .unwrap_err()
                .code,
            "COOKIE_DB_UNREADABLE"
        );
    }

    #[test]
    fn s017_time_and_url_mapping() {
        assert_eq!(
            chromium_to_unix_ms(WINDOWS_EPOCH_OFFSET_US + 1_500_000),
            1_500
        );
        assert_eq!(SameSite::from_db(-1), SameSite::Unspecified);
        assert_eq!(Priority::from_db(0), Priority::Low);
        let mut cookie = ImportedCookie {
            name: "a".into(),
            value: "v".into(),
            domain: ".app.localhost".into(),
            path: "/x".into(),
            secure: false,
            http_only: false,
            same_site: SameSite::Lax,
            priority: Priority::Medium,
            expires: None,
            creation: 0,
            last_access: 0,
            source_scheme: 1,
        };
        assert_eq!(cookie.set_url(), "http://app.localhost/x");
        cookie.secure = true;
        assert_eq!(cookie.set_url(), "https://app.localhost/x");
        cookie.name = "__Host-id".into();
        cookie.secure = false;
        assert_eq!(cookie.set_url(), "https://app.localhost/");
    }
}
