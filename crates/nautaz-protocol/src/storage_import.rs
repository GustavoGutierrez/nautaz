//! Spec 040: `cookies import` with `include:["localStorage","sessionStorage"]` — import the
//! web storage of an installed Chromium profile into a space next to (or instead of) its
//! cookies.
//!
//! Pure logic only: the `include` set, origin normalization and domain matching, the
//! selection of decoded origins (domains, `origins`, sensitive sites, per-area quota and
//! the import budget) and the per-session bookkeeping of the imported keys. Reading the
//! profile's LevelDB lives in `nautaz-import`; writing into the space in `nautaz-cef`.
//! Values only travel inside [`WebStorageItem`], whose `Debug` never prints them.

use super::*;

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Chromium's quota of one storage area (`kPerStorageAreaQuota`), counted like Blink's
/// `StorageAreaMap`: every UTF-16 code unit of keys and values is 2 bytes.
pub const STORAGE_AREA_QUOTA_BYTES: u64 = 10 * 1024 * 1024;
/// Default, minimum and maximum of `maxStorageBytes` (both areas of one import together).
pub const DEFAULT_MAX_STORAGE_BYTES: u64 = 50 * 1024 * 1024;
pub const MIN_MAX_STORAGE_BYTES: u64 = 1024 * 1024;
pub const MAX_MAX_STORAGE_BYTES: u64 = 256 * 1024 * 1024;
/// Items one import may write (both areas together).
pub const MAX_IMPORT_STORAGE_ITEMS: usize = 10_000;
/// Most `origins` one request may carry.
pub const MAX_IMPORT_ORIGINS: usize = 64;

/// `skipped` reasons of a web storage block (always counted in items).
pub const SKIP_FILTERED: &str = "filtered";
pub const SKIP_PARTITIONED: &str = "partitioned";
pub const SKIP_OVER_QUOTA: &str = "overQuota";
pub const SKIP_LIMIT: &str = "limit";
pub const SKIP_CONFLICTING: &str = "conflicting";
pub const SKIP_INVALID: &str = "invalid";
pub const SKIP_UNSUPPORTED_ORIGIN: &str = "unsupportedOrigin";

/// What one `cookies import` reads from the profile.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
pub enum ImportStore {
    Cookies,
    LocalStorage,
    SessionStorage,
}
impl ImportStore {
    pub const ALL: [ImportStore; 3] = [
        ImportStore::Cookies,
        ImportStore::LocalStorage,
        ImportStore::SessionStorage,
    ];
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cookies => "cookies",
            Self::LocalStorage => "localStorage",
            Self::SessionStorage => "sessionStorage",
        }
    }
    /// The web storage area of the store (`None` for cookies).
    pub fn area(self) -> Option<StorageArea> {
        match self {
            Self::Cookies => None,
            Self::LocalStorage => Some(StorageArea::Local),
            Self::SessionStorage => Some(StorageArea::Session),
        }
    }
}

/// Parse `include`: a non-empty set of `cookies`/`localStorage`/`sessionStorage`, sorted
/// and de-duplicated. `indexedDb` (and anything else) is refused with a clear message.
pub fn parse_import_include(raw: &[String]) -> Result<Vec<ImportStore>, CommandError> {
    if raw.is_empty() {
        return Err(CommandError::invalid_argument(
            "include must not be empty: cookies, localStorage and/or sessionStorage",
        ));
    }
    let mut stores = Vec::new();
    for name in raw {
        let store = ImportStore::ALL
            .into_iter()
            .find(|store| store.as_str() == name)
            .ok_or_else(|| {
                let hint = if name.eq_ignore_ascii_case("indexeddb") {
                    " (IndexedDB is not importable)"
                } else {
                    ""
                };
                CommandError::invalid_argument(format!(
                    "include {name:?} is not supported{hint}: use cookies, localStorage and/or sessionStorage"
                ))
            })?;
        if !stores.contains(&store) {
            stores.push(store);
        }
    }
    stores.sort();
    Ok(stores)
}

/// An `origins` entry: `scheme://host[:port]` (http/https), lowercase host, default port
/// dropped.
pub fn normalize_import_origin(raw: &str) -> Result<String, CommandError> {
    normalize_storage_origin(raw)
}

/// The host of a normalized origin (`http://localhost:4200` → `localhost`).
pub fn origin_host(origin: &str) -> String {
    url::Url::parse(origin)
        .ok()
        .and_then(|url| url.host_str().map(str::to_ascii_lowercase))
        .unwrap_or_default()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_string()
}

/// Whether the host of `origin` is a filter host or one of its subdomains (ports ignore).
pub fn origin_matches_domains(origin: &str, filters: &[String]) -> bool {
    let host = origin_host(origin);
    !host.is_empty()
        && filters
            .iter()
            .any(|filter| cookie_domain_matches(&host, filter))
}

/// One web storage entry read from a profile. The value never reaches `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub struct WebStorageItem {
    pub key: String,
    pub value: String,
}
impl WebStorageItem {
    /// Blink's quota measure: UTF-16 code units of key and value, 2 bytes each.
    pub fn quota_bytes(&self) -> u64 {
        2 * (self.key.encode_utf16().count() + self.value.encode_utf16().count()) as u64
    }
}
impl std::fmt::Debug for WebStorageItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebStorageItem")
            .field("key", &self.key)
            .field("value", &"[redacted]")
            .finish()
    }
}

/// The items of one origin (sorted by key by the reader).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebStorageOrigin {
    pub origin: String,
    pub items: Vec<WebStorageItem>,
}
impl WebStorageOrigin {
    pub fn quota_bytes(&self) -> u64 {
        self.items.iter().map(WebStorageItem::quota_bytes).sum()
    }
}

/// What a reader decoded from one area of a profile, before any selection.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DecodedWebStorage {
    /// First-party origins, sorted.
    pub origins: Vec<WebStorageOrigin>,
    /// Items the decoder already skipped (partitioned keys, conflicts, invalid encodings).
    pub skipped: BTreeMap<String, u32>,
    /// Whether the store exists in the profile.
    pub present: bool,
}

/// The response block of one area: counts and origins, never keys' values.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WebStorageReport {
    /// Origins with at least one imported item.
    pub origins: Vec<String>,
    pub items: u32,
    /// Blink quota bytes of the imported items.
    pub bytes: u64,
    /// Items not imported, by reason.
    pub skipped: BTreeMap<String, u32>,
    /// `false` when the profile has no store of this area.
    pub source_present: bool,
}

/// What an import writes for one area, with its report.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WebStorageSelection {
    pub origins: Vec<WebStorageOrigin>,
    pub report: WebStorageReport,
}

/// The rules of one import (shared by both areas).
#[derive(Debug, Clone, Copy)]
pub struct WebStorageRules<'a> {
    /// Normalized domain filters; `None` = `allDomains:true`.
    pub domains: Option<&'a [String]>,
    /// Normalized `origins`; `None` = every origin under the domains.
    pub origins: Option<&'a [String]>,
    pub allowance: &'a SensitiveAllowance,
}

/// The import budget shared by both areas (bytes and items left).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StorageBudget {
    pub bytes: u64,
    pub items: usize,
}
impl StorageBudget {
    pub fn new(max_bytes: u64) -> Self {
        Self {
            bytes: max_bytes,
            items: MAX_IMPORT_STORAGE_ITEMS,
        }
    }
}

/// Select what to import from one decoded area. Origins are taken whole or not at all
/// (never truncated): outside the domains/`origins` → `filtered`; on a sensitive site
/// not opted in → `sensitive` (recorded in `policy` for `SENSITIVE_SKIPPED`); over the
/// area quota → `overQuota`; past the import budget → `limit`.
pub fn select_web_storage(
    decoded: DecodedWebStorage,
    rules: &WebStorageRules<'_>,
    budget: &mut StorageBudget,
    policy: &mut PolicySkips,
) -> WebStorageSelection {
    let mut report = WebStorageReport {
        skipped: decoded.skipped,
        source_present: decoded.present,
        ..Default::default()
    };
    let skip = |report: &mut WebStorageReport, reason: &str, count: usize| {
        if count > 0 {
            *report.skipped.entry(reason.to_string()).or_default() += count as u32;
        }
    };
    let mut selected = Vec::new();
    for origin in decoded.origins {
        let count = origin.items.len();
        if count == 0 {
            continue;
        }
        let Ok(normalized) = normalize_storage_origin(&origin.origin) else {
            skip(&mut report, SKIP_UNSUPPORTED_ORIGIN, count);
            continue;
        };
        let in_domains = rules
            .domains
            .is_none_or(|filters| origin_matches_domains(&normalized, filters));
        let in_origins = rules
            .origins
            .is_none_or(|wanted| wanted.contains(&normalized));
        if !in_domains || !in_origins {
            skip(&mut report, SKIP_FILTERED, count);
            continue;
        }
        let host = origin_host(&normalized);
        let verdict = match classify_host(&host) {
            Some(site) if !rules.allowance.allows(site.category) => CookieVerdict::Sensitive(site),
            _ => CookieVerdict::Import,
        };
        if let Some(reason) = policy.record(&verdict, &host) {
            skip(&mut report, reason, count);
            continue;
        }
        let bytes = origin.quota_bytes();
        if bytes > STORAGE_AREA_QUOTA_BYTES {
            skip(&mut report, SKIP_OVER_QUOTA, count);
            continue;
        }
        if bytes > budget.bytes || count > budget.items {
            skip(&mut report, SKIP_LIMIT, count);
            continue;
        }
        budget.bytes -= bytes;
        budget.items -= count;
        report.origins.push(normalized.clone());
        report.items += count as u32;
        report.bytes += bytes;
        selected.push(WebStorageOrigin {
            origin: normalized,
            items: origin.items,
        });
    }
    WebStorageSelection {
        origins: selected,
        report,
    }
}

/// Spec 040: add `include` and the `localStorage`/`sessionStorage` blocks of the included
/// areas to a `cookies import` response. Only called when the request carried `include`,
/// so the spec 017 response stays exactly as it was for every other caller.
pub fn extend_import_response(
    response: &mut serde_json::Value,
    stores: &[ImportStore],
    local: Option<&WebStorageReport>,
    session: Option<&WebStorageReport>,
) {
    response["include"] = serde_json::json!(stores);
    for (store, report) in [
        (ImportStore::LocalStorage, local),
        (ImportStore::SessionStorage, session),
    ] {
        if stores.contains(&store) {
            response[store.as_str()] = serde_json::json!(report.cloned().unwrap_or_default());
        }
    }
}

/// One imported web storage key of a session (what `clear session` removes).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
pub struct StorageItemKey {
    pub area: StorageArea,
    pub origin: String,
    pub key: String,
}

/// `cookieSessions[].localStorage|sessionStorage`: what a session still owns.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct StorageSessionCounts {
    pub origins: Vec<String>,
    pub items: u32,
}
impl StorageSessionCounts {
    /// Counts of `area` among `keys` (`None` when the session owns none).
    pub fn of(keys: &[StorageItemKey], area: StorageArea) -> Option<Self> {
        let mut origins: Vec<String> = Vec::new();
        let mut items = 0u32;
        for key in keys.iter().filter(|key| key.area == area) {
            items += 1;
            if !origins.contains(&key.origin) {
                origins.push(key.origin.clone());
            }
        }
        origins.sort();
        (items > 0).then_some(Self { origins, items })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(key: &str, value: &str) -> WebStorageItem {
        WebStorageItem {
            key: key.into(),
            value: value.into(),
        }
    }
    fn origin(origin: &str, items: &[(&str, &str)]) -> WebStorageOrigin {
        WebStorageOrigin {
            origin: origin.into(),
            items: items.iter().map(|(k, v)| item(k, v)).collect(),
        }
    }
    fn decoded(origins: Vec<WebStorageOrigin>) -> DecodedWebStorage {
        DecodedWebStorage {
            origins,
            skipped: BTreeMap::new(),
            present: true,
        }
    }
    fn strings(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn s040_r01_include_parses_known_stores_and_refuses_indexed_db() {
        assert_eq!(
            parse_import_include(&strings(&["localStorage", "cookies", "localStorage"])).unwrap(),
            vec![ImportStore::Cookies, ImportStore::LocalStorage]
        );
        assert_eq!(
            parse_import_include(&strings(&["sessionStorage"])).unwrap(),
            vec![ImportStore::SessionStorage]
        );
        let empty = parse_import_include(&[]).unwrap_err();
        assert_eq!(empty.code, "INVALID_ARGUMENT");
        let idb = parse_import_include(&strings(&["cookies", "indexedDb"])).unwrap_err();
        assert_eq!(idb.code, "INVALID_ARGUMENT");
        assert!(
            idb.message.contains("IndexedDB is not importable"),
            "{}",
            idb.message
        );
        assert!(parse_import_include(&strings(&["LocalStorage"])).is_err());
    }

    #[test]
    fn s040_r02_origins_are_normalized_and_port_aware() {
        assert_eq!(
            normalize_import_origin("http://LocalHost:4200").unwrap(),
            "http://localhost:4200"
        );
        assert_eq!(
            normalize_import_origin("https://App.Example.com:443/").unwrap(),
            "https://app.example.com"
        );
        assert_eq!(
            normalize_import_origin("http://example.com:80").unwrap(),
            "http://example.com"
        );
        for bad in [
            "localhost:4200",
            "file:///tmp/x",
            "http://a.com/path",
            "http://a.com?q=1",
            "chrome-extension://abc",
            "",
        ] {
            assert!(normalize_import_origin(bad).is_err(), "{bad}");
        }
        assert_ne!(
            normalize_import_origin("http://localhost:4200").unwrap(),
            normalize_import_origin("http://localhost:3000").unwrap()
        );
    }

    #[test]
    fn s040_r02_origin_domain_matching_ignores_ports_and_includes_subdomains() {
        let filters = strings(&["localhost", "example.com"]);
        assert!(origin_matches_domains("http://localhost:4200", &filters));
        assert!(origin_matches_domains("http://localhost:3000", &filters));
        assert!(origin_matches_domains("https://app.example.com", &filters));
        assert!(!origin_matches_domains("https://notexample.com", &filters));
        assert!(!origin_matches_domains(
            "https://example.com.evil.test",
            &filters
        ));
        assert!(!origin_matches_domains("http://127.0.0.1:4200", &filters));
        assert!(origin_matches_domains(
            "http://127.0.0.1:4200",
            &strings(&["127.0.0.1"])
        ));
        assert_eq!(origin_host("http://localhost:4200"), "localhost");
    }

    #[test]
    fn s040_r03_selection_filters_by_domains_and_origins() {
        let filters = strings(&["localhost"]);
        let wanted = strings(&["http://localhost:4200"]);
        let allowance = SensitiveAllowance::none();
        let source = decoded(vec![
            origin("http://localhost:3000", &[("a", "1")]),
            origin("http://localhost:4200", &[("token", "t"), ("b", "2")]),
            origin("https://other.test", &[("c", "3")]),
        ]);
        let mut budget = StorageBudget::new(DEFAULT_MAX_STORAGE_BYTES);
        let mut policy = PolicySkips::default();
        let by_domain = select_web_storage(
            source.clone(),
            &WebStorageRules {
                domains: Some(&filters),
                origins: None,
                allowance: &allowance,
            },
            &mut budget,
            &mut policy,
        );
        assert_eq!(
            by_domain.report.origins,
            strings(&["http://localhost:3000", "http://localhost:4200"])
        );
        assert_eq!(by_domain.report.items, 3);
        assert_eq!(by_domain.report.skipped.get(SKIP_FILTERED), Some(&1));
        let mut budget = StorageBudget::new(DEFAULT_MAX_STORAGE_BYTES);
        let narrowed = select_web_storage(
            source,
            &WebStorageRules {
                domains: Some(&filters),
                origins: Some(&wanted),
                allowance: &allowance,
            },
            &mut budget,
            &mut policy,
        );
        assert_eq!(narrowed.report.origins, wanted);
        assert_eq!(narrowed.report.items, 2);
        assert_eq!(narrowed.report.skipped.get(SKIP_FILTERED), Some(&2));
        assert_eq!(narrowed.origins[0].items.len(), 2);
        // `bytes` is Blink's quota measure: ("token"+"t"+"b"+"2") UTF-16 units × 2.
        assert_eq!(narrowed.report.bytes, 2 * (5 + 1 + 1 + 1));
    }

    #[test]
    fn s040_r04_sensitive_origins_are_skipped_unless_allowed() {
        let allowance = SensitiveAllowance::none();
        let source = decoded(vec![
            origin("https://mail.google.com", &[("k", "v"), ("k2", "v")]),
            origin("https://app.example.com", &[("k", "v")]),
        ]);
        let mut policy = PolicySkips::default();
        let mut budget = StorageBudget::new(DEFAULT_MAX_STORAGE_BYTES);
        let skipped = select_web_storage(
            source.clone(),
            &WebStorageRules {
                domains: None,
                origins: None,
                allowance: &allowance,
            },
            &mut budget,
            &mut policy,
        );
        assert_eq!(
            skipped.report.origins,
            strings(&["https://app.example.com"])
        );
        assert_eq!(skipped.report.skipped.get(SKIP_SENSITIVE), Some(&2));
        assert_eq!(
            policy.sensitive_counts().get(&SensitivityCategory::Google),
            Some(&1)
        );
        let allowed = SensitiveAllowance::of([SensitivityCategory::Google]);
        let mut policy = PolicySkips::default();
        let mut budget = StorageBudget::new(DEFAULT_MAX_STORAGE_BYTES);
        let imported = select_web_storage(
            source,
            &WebStorageRules {
                domains: None,
                origins: None,
                allowance: &allowed,
            },
            &mut budget,
            &mut policy,
        );
        assert_eq!(imported.report.items, 3);
        assert!(policy.sensitive.is_empty());
    }

    #[test]
    fn s040_r05_quota_and_budget_skip_whole_origins_never_truncate() {
        let allowance = SensitiveAllowance::none();
        // 5 Mi UTF-16 units + key = just over 10 MiB.
        let big = "x".repeat(5 * 1024 * 1024);
        let source = decoded(vec![
            origin("http://a.test", &[("big", big.as_str())]),
            origin("http://b.test", &[("k", "0123456789")]),
            origin("http://c.test", &[("k", "0123456789")]),
        ]);
        let mut policy = PolicySkips::default();
        // Room for one small origin only (k + 10 chars = 22 bytes).
        let mut budget = StorageBudget::new(30);
        let selection = select_web_storage(
            source,
            &WebStorageRules {
                domains: None,
                origins: None,
                allowance: &allowance,
            },
            &mut budget,
            &mut policy,
        );
        assert_eq!(selection.report.origins, strings(&["http://b.test"]));
        assert_eq!(selection.report.skipped.get(SKIP_OVER_QUOTA), Some(&1));
        assert_eq!(selection.report.skipped.get(SKIP_LIMIT), Some(&1));
        assert_eq!(budget.bytes, 8);
        assert_eq!(selection.origins[0].items[0].value, "0123456789");
        // The budget is shared: a second area sees what the first one left.
        let mut items_budget = StorageBudget {
            bytes: u64::MAX,
            items: 1,
        };
        let two = decoded(vec![origin("http://d.test", &[("a", "1"), ("b", "2")])]);
        let limited = select_web_storage(
            two,
            &WebStorageRules {
                domains: None,
                origins: None,
                allowance: &allowance,
            },
            &mut items_budget,
            &mut policy,
        );
        assert_eq!(limited.report.items, 0);
        assert_eq!(limited.report.skipped.get(SKIP_LIMIT), Some(&2));
    }

    #[test]
    fn s040_r05_quota_counts_utf16_units_like_blink() {
        assert_eq!(item("k", "ñandú ☃").quota_bytes(), 2 * (1 + 7));
        // A character outside the BMP is two UTF-16 units.
        assert_eq!(item("e", "😀").quota_bytes(), 2 * (1 + 2));
    }

    #[test]
    fn s040_values_never_reach_debug() {
        let text = format!(
            "{:?}",
            origin("http://a.test", &[("token", "SECRET-VALUE")])
        );
        assert!(text.contains("token"));
        assert!(!text.contains("SECRET-VALUE"));
    }

    #[test]
    fn s040_r11_import_response_gains_only_the_included_blocks() {
        let base = serde_json::json!({"imported": 2, "skipped": {}, "values": "never-returned"});
        let mut response = base.clone();
        let local = WebStorageReport {
            origins: vec!["http://localhost:4200".into()],
            items: 3,
            bytes: 40,
            skipped: BTreeMap::from([(SKIP_FILTERED.to_string(), 1)]),
            source_present: true,
        };
        extend_import_response(
            &mut response,
            &[ImportStore::Cookies, ImportStore::LocalStorage],
            Some(&local),
            None,
        );
        for (key, value) in base.as_object().unwrap() {
            assert_eq!(&response[key], value, "{key} unchanged");
        }
        assert_eq!(
            response["include"],
            serde_json::json!(["cookies", "localStorage"])
        );
        assert_eq!(
            response["localStorage"],
            serde_json::json!({"origins":["http://localhost:4200"],"items":3,"bytes":40,
                "skipped":{"filtered":1},"sourcePresent":true})
        );
        assert!(response.get("sessionStorage").is_none());
    }

    #[test]
    fn s040_r06_session_counts_per_area() {
        let keys = vec![
            StorageItemKey {
                area: StorageArea::Local,
                origin: "http://b.test".into(),
                key: "x".into(),
            },
            StorageItemKey {
                area: StorageArea::Local,
                origin: "http://a.test".into(),
                key: "y".into(),
            },
            StorageItemKey {
                area: StorageArea::Session,
                origin: "http://a.test".into(),
                key: "z".into(),
            },
        ];
        let local = StorageSessionCounts::of(&keys, StorageArea::Local).unwrap();
        assert_eq!(local.origins, strings(&["http://a.test", "http://b.test"]));
        assert_eq!(local.items, 2);
        assert_eq!(
            StorageSessionCounts::of(&keys, StorageArea::Session)
                .unwrap()
                .items,
            1
        );
        assert!(StorageSessionCounts::of(&keys[..2], StorageArea::Session).is_none());
    }
}
