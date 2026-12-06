//! Spec 017 (R17–R20): which cookies `cookies import` refuses to copy by default.
//!
//! Two pure rules, applied before any value is decrypted:
//! - **Device-bound cookies** (`cf_clearance`, `__cf_bm`) are never imported: Cloudflare binds
//!   them to the visitor/device that solved the challenge, so a copy is useless and looks
//!   like a replay. Skip reason `deviceBound`, whatever the filters or opt-ins.
//! - **Sensitive sites** (one data table, [`SENSITIVE_SITES`]): Google, Microsoft, Apple,
//!   social networks, email, identity providers, commerce and banking. Their cookies are
//!   skipped (reason `sensitive`) unless the request opts in per category with
//!   `allowSensitive`. Naming the domain in `domains` is not an opt-in.
//!
//! The table is curated and short on purpose; it is not exhaustive (see spec 017, R18).

use super::*;

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Categories of sensitive sites (`allowSensitive`, `sensitiveSkipped`, warnings).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum SensitivityCategory {
    Google,
    Microsoft,
    Apple,
    Social,
    Email,
    Identity,
    Commerce,
    Banking,
}

impl SensitivityCategory {
    pub const ALL: [SensitivityCategory; 8] = [
        SensitivityCategory::Google,
        SensitivityCategory::Microsoft,
        SensitivityCategory::Apple,
        SensitivityCategory::Social,
        SensitivityCategory::Email,
        SensitivityCategory::Identity,
        SensitivityCategory::Commerce,
        SensitivityCategory::Banking,
    ];
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Google => "google",
            Self::Microsoft => "microsoft",
            Self::Apple => "apple",
            Self::Social => "social",
            Self::Email => "email",
            Self::Identity => "identity",
            Self::Commerce => "commerce",
            Self::Banking => "banking",
        }
    }
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|category| category.as_str() == name)
    }
}

/// How a [`SENSITIVE_SITES`] entry matches a host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SitePattern {
    /// This registrable domain and its subdomains (`microsoftonline.com` covers
    /// `login.microsoftonline.com`).
    Domain(&'static str),
    /// A brand label followed by a country/generic suffix of one or two 2–3 letter labels
    /// (`amazon` covers `amazon.com`, `amazon.es`, `amazon.co.uk`, `www.amazon.de`).
    Brand(&'static str),
}

impl SitePattern {
    /// The text `capabilities.cookies.sensitive.sites` shows (`google.<cc>` for brands).
    pub fn display(self) -> String {
        match self {
            Self::Domain(domain) => domain.to_string(),
            Self::Brand(brand) => format!("{brand}.<tld>"),
        }
    }
}

use SensitivityCategory as C;
use SitePattern::{Brand, Domain};

/// The curated table of sensitive sites. Add a row to extend it; keep it short and
/// limited to sign-in, mail, money and identity (not exhaustive by design).
///
/// Google: the sign-in and mail hosts plus `googleusercontent.com`/`googleapis.com`
/// (they carry the signed-in session for Drive/Photos content and APIs); `gstatic.com`
/// is excluded (static assets, no session cookies).
pub const SENSITIVE_SITES: &[(SitePattern, SensitivityCategory)] = &[
    (Brand("google"), C::Google),
    (Brand("youtube"), C::Google),
    (Domain("gmail.com"), C::Google),
    (Domain("googleusercontent.com"), C::Google),
    (Domain("googleapis.com"), C::Google),
    (Domain("blogger.com"), C::Google),
    (Domain("withgoogle.com"), C::Google),
    (Domain("microsoftonline.com"), C::Microsoft),
    (Domain("live.com"), C::Microsoft),
    (Domain("microsoft.com"), C::Microsoft),
    (Domain("microsoft365.com"), C::Microsoft),
    (Domain("office.com"), C::Microsoft),
    (Domain("office365.com"), C::Microsoft),
    (Domain("sharepoint.com"), C::Microsoft),
    (Brand("outlook"), C::Microsoft),
    (Domain("hotmail.com"), C::Microsoft),
    (Domain("apple.com"), C::Apple),
    (Domain("icloud.com"), C::Apple),
    (Domain("me.com"), C::Apple),
    (Domain("facebook.com"), C::Social),
    (Domain("messenger.com"), C::Social),
    (Domain("instagram.com"), C::Social),
    (Domain("threads.net"), C::Social),
    (Domain("whatsapp.com"), C::Social),
    (Domain("x.com"), C::Social),
    (Domain("twitter.com"), C::Social),
    (Domain("linkedin.com"), C::Social),
    (Domain("tiktok.com"), C::Social),
    (Domain("proton.me"), C::Email),
    (Domain("protonmail.com"), C::Email),
    (Brand("yahoo"), C::Email),
    (Domain("aol.com"), C::Email),
    (Domain("fastmail.com"), C::Email),
    (Domain("tuta.com"), C::Email),
    (Domain("tutanota.com"), C::Email),
    (Brand("gmx"), C::Email),
    (Brand("zoho"), C::Email),
    (Domain("okta.com"), C::Identity),
    (Domain("oktapreview.com"), C::Identity),
    (Domain("okta-emea.com"), C::Identity),
    (Domain("auth0.com"), C::Identity),
    (Domain("onelogin.com"), C::Identity),
    (Domain("duosecurity.com"), C::Identity),
    (Domain("pingidentity.com"), C::Identity),
    (Domain("jumpcloud.com"), C::Identity),
    (Domain("1password.com"), C::Identity),
    (Domain("bitwarden.com"), C::Identity),
    (Domain("lastpass.com"), C::Identity),
    (Brand("amazon"), C::Commerce),
    (Brand("paypal"), C::Commerce),
    (Domain("stripe.com"), C::Commerce),
    (Brand("ebay"), C::Commerce),
    (Brand("mercadolibre"), C::Commerce),
    (Brand("mercadopago"), C::Commerce),
    (Domain("aliexpress.com"), C::Commerce),
    (Brand("bbva"), C::Banking),
    (Brand("santander"), C::Banking),
    (Domain("caixabank.es"), C::Banking),
    (Brand("ing"), C::Banking),
    (Brand("hsbc"), C::Banking),
    (Domain("chase.com"), C::Banking),
    (Domain("bankofamerica.com"), C::Banking),
    (Domain("wellsfargo.com"), C::Banking),
    (Domain("citi.com"), C::Banking),
    (Domain("revolut.com"), C::Banking),
    (Domain("wise.com"), C::Banking),
    (Domain("n26.com"), C::Banking),
    (Domain("coinbase.com"), C::Banking),
    (Domain("binance.com"), C::Banking),
];

/// Cookie names never imported: bound to the device/visitor that earned them.
/// `cf_clearance` (Cloudflare challenge clearance) and `__cf_bm` (Cloudflare Bot
/// Management, scored per device, 30 min).
pub const DEVICE_BOUND_COOKIES: [&str; 2] = ["cf_clearance", "__cf_bm"];

/// Skip reasons this module adds to `skipped`.
pub const SKIP_DEVICE_BOUND: &str = "deviceBound";
pub const SKIP_SENSITIVE: &str = "sensitive";

/// Warning codes of the policy (non-blocking, in `warnings[]` of `import`).
pub const SENSITIVE_SKIPPED: &str = "SENSITIVE_SKIPPED";
pub const SENSITIVE_IMPORTED: &str = "SENSITIVE_IMPORTED";
pub const DEVICE_BOUND_SKIPPED: &str = "DEVICE_BOUND_SKIPPED";

/// Domains each warning lists at most (per category).
pub const MAX_POLICY_DOMAINS: usize = 32;

/// A host of a sensitive site: its category and the registrable domain matched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SensitiveSite {
    pub category: SensitivityCategory,
    /// `google.com`, `google.co.uk`, `microsoftonline.com`…
    pub domain: String,
}

fn under(host: &str, domain: &str) -> bool {
    host == domain
        || (host.len() > domain.len()
            && host.ends_with(domain)
            && host.as_bytes()[host.len() - domain.len() - 1] == b'.')
}

fn brand_domain(labels: &[&str], brand: &str) -> Option<String> {
    let index = labels.iter().position(|label| *label == brand)?;
    let suffix = &labels[index + 1..];
    let tld = (1..=2).contains(&suffix.len())
        && suffix.iter().all(|label| {
            (2..=3).contains(&label.len()) && label.chars().all(|c| c.is_ascii_alphabetic())
        });
    tld.then(|| labels[index..].join("."))
}

/// The sensitive site a cookie host (or domain filter) belongs to. Leading dots and case
/// are ignored; look-alikes (`notgoogle.com`, `google.com.evil.example`) never match.
pub fn classify_host(host: &str) -> Option<SensitiveSite> {
    let host = host.trim().trim_start_matches('.').to_ascii_lowercase();
    if host.is_empty() {
        return None;
    }
    let labels: Vec<&str> = host.split('.').collect();
    SENSITIVE_SITES.iter().find_map(|(pattern, category)| {
        let domain = match pattern {
            Domain(domain) => under(&host, domain).then(|| (*domain).to_string()),
            Brand(brand) => brand_domain(&labels, brand),
        }?;
        Some(SensitiveSite {
            category: *category,
            domain,
        })
    })
}

/// Sorted, de-duplicated categories of `hosts`.
pub fn sensitive_categories<'a>(
    hosts: impl IntoIterator<Item = &'a str>,
) -> Vec<SensitivityCategory> {
    let set: BTreeSet<SensitivityCategory> = hosts
        .into_iter()
        .filter_map(|host| classify_host(host).map(|site| site.category))
        .collect();
    set.into_iter().collect()
}

pub fn is_device_bound(name: &str) -> bool {
    DEVICE_BOUND_COOKIES.contains(&name)
}

/// Categories a request allowed (`allowSensitive`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SensitiveAllowance {
    categories: BTreeSet<SensitivityCategory>,
}

impl SensitiveAllowance {
    pub fn none() -> Self {
        Self::default()
    }
    pub fn all() -> Self {
        Self {
            categories: SensitivityCategory::ALL.into_iter().collect(),
        }
    }
    pub fn of(categories: impl IntoIterator<Item = SensitivityCategory>) -> Self {
        Self {
            categories: categories.into_iter().collect(),
        }
    }
    pub fn allows(&self, category: SensitivityCategory) -> bool {
        self.categories.contains(&category)
    }
    pub fn categories(&self) -> Vec<SensitivityCategory> {
        self.categories.iter().copied().collect()
    }
    pub fn is_empty(&self) -> bool {
        self.categories.is_empty()
    }
}

/// `allowSensitive` as sent: `true` (every category), `false` (none) or a list of
/// category names. Names are checked by [`AllowSensitive::allowance`] so an unknown one
/// is an `INVALID_ARGUMENT` naming the valid categories.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(untagged)]
pub enum AllowSensitive {
    All(bool),
    Categories(Vec<String>),
}

impl AllowSensitive {
    pub fn categories(list: &[SensitivityCategory]) -> Self {
        Self::Categories(list.iter().map(|c| c.as_str().to_string()).collect())
    }
    pub fn allowance(&self) -> Result<SensitiveAllowance, CommandError> {
        match self {
            Self::All(true) => Ok(SensitiveAllowance::all()),
            Self::All(false) => Ok(SensitiveAllowance::none()),
            Self::Categories(names) => {
                if names.len() > SensitivityCategory::ALL.len() * 2 {
                    return Err(CommandError::invalid_argument(
                        "allowSensitive lists at most the 8 categories",
                    ));
                }
                let mut set = BTreeSet::new();
                for name in names {
                    let category = SensitivityCategory::parse(name).ok_or_else(|| {
                        CommandError::invalid_argument(format!(
                            "unknown allowSensitive category {name:?}; valid: {} (or allowSensitive:true)",
                            category_names(&SensitivityCategory::ALL)
                        ))
                    })?;
                    set.insert(category);
                }
                Ok(SensitiveAllowance { categories: set })
            }
        }
    }
}

fn category_names(categories: &[SensitivityCategory]) -> String {
    categories
        .iter()
        .map(|c| c.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

/// What the import does with one cookie row (before decrypting it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CookieVerdict {
    Import,
    DeviceBound,
    Sensitive(SensitiveSite),
}

/// Device-bound first (never imported, whatever the opt-ins), then sensitive sites not
/// allowed by the request.
pub fn cookie_verdict(name: &str, host: &str, allowance: &SensitiveAllowance) -> CookieVerdict {
    if is_device_bound(name) {
        return CookieVerdict::DeviceBound;
    }
    match classify_host(host) {
        Some(site) if !allowance.allows(site.category) => CookieVerdict::Sensitive(site),
        _ => CookieVerdict::Import,
    }
}

/// Bounded domain list of one skip bucket.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct SkipBucket {
    pub count: u32,
    pub domains: BTreeSet<String>,
}

impl SkipBucket {
    fn add(&mut self, domain: &str) {
        self.count += 1;
        if self.domains.len() < MAX_POLICY_DOMAINS {
            self.domains.insert(domain.to_string());
        }
    }
}

/// What the policy skipped in one import (counts and domains, never values or names).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct PolicySkips {
    pub sensitive: BTreeMap<SensitivityCategory, SkipBucket>,
    pub device_bound: SkipBucket,
}

impl PolicySkips {
    /// Record a skipped row; returns the `skipped` reason to count.
    pub fn record(&mut self, verdict: &CookieVerdict, host: &str) -> Option<&'static str> {
        match verdict {
            CookieVerdict::Import => None,
            CookieVerdict::DeviceBound => {
                self.device_bound.add(
                    host.trim()
                        .trim_start_matches('.')
                        .to_ascii_lowercase()
                        .as_str(),
                );
                Some(SKIP_DEVICE_BOUND)
            }
            CookieVerdict::Sensitive(site) => {
                self.sensitive
                    .entry(site.category)
                    .or_default()
                    .add(&site.domain);
                Some(SKIP_SENSITIVE)
            }
        }
    }
    /// `sensitiveSkipped` of the response: `{"google": 3, ...}`.
    pub fn sensitive_counts(&self) -> BTreeMap<SensitivityCategory, u32> {
        self.sensitive
            .iter()
            .map(|(category, bucket)| (*category, bucket.count))
            .collect()
    }
}

/// Code of the warning `cookies import` returns when the imported cookies belong to a
/// service that signs the session out in the source browser when it sees it in a second
/// client (verified with Google on 2026-11-28). It never blocks the import.
pub const SOURCE_SIGNOUT_RISK: &str = "SOURCE_SIGNOUT_RISK";

/// The Google domain (registrable) a cookie host (or domain filter) belongs to, if any.
pub fn signout_risk_domain(host: &str) -> Option<String> {
    classify_host(host)
        .filter(|site| site.category == SensitivityCategory::Google)
        .map(|site| site.domain)
}

/// Sorted, de-duplicated risky domains of `hosts`.
pub fn signout_risk_domains<'a>(hosts: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let set: BTreeSet<String> = hosts.into_iter().filter_map(signout_risk_domain).collect();
    set.into_iter().collect()
}

/// One non-blocking warning of `cookies import` (`warnings[]`).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ImportWarning {
    pub code: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub categories: Vec<SensitivityCategory>,
    pub domains: Vec<String>,
    /// Cookies the warning is about (skipped ones; absent for imported ones).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub count: Option<u32>,
    pub message: String,
}

/// Why an opted-in category is risky (`SENSITIVE_IMPORTED`).
fn imported_risk(category: SensitivityCategory) -> &'static str {
    match category {
        C::Google => "Google signs the session out in the source browser",
        C::Microsoft => {
            "Microsoft Entra ID conditional access and token protection can reject a copied session, ask to sign in again or flag the sign-in"
        }
        C::Apple => {
            "Apple binds Apple Account and iCloud sessions to the trusted device; a copy may be rejected or raise a sign-in alert"
        }
        C::Social => {
            "social networks (for example LinkedIn with li_at) run security checks when a session appears from another client or IP and may sign it out or lock the account"
        }
        C::Email => {
            "email providers flag a session reused from another client, and this space can read and send mail"
        }
        C::Identity => {
            "identity providers and password managers unlock every other account and may bind the session to the device"
        }
        C::Commerce => {
            "shops and payment providers can flag a copied session in fraud checks, and this space can place orders or payments"
        }
        C::Banking => {
            "banks bind sessions to the device and may block the session or the account, and this space can operate on it"
        }
    }
}

/// Every warning of an import: policy skips (`SENSITIVE_SKIPPED`, `DEVICE_BOUND_SKIPPED`)
/// and the risks of what was really set (`SOURCE_SIGNOUT_RISK` for Google,
/// `SENSITIVE_IMPORTED` per other opted-in category).
pub fn import_warnings<'a>(
    imported_hosts: impl IntoIterator<Item = &'a str>,
    skips: &PolicySkips,
) -> Vec<ImportWarning> {
    let mut warnings = Vec::new();
    if !skips.sensitive.is_empty() {
        let categories: Vec<SensitivityCategory> = skips.sensitive.keys().copied().collect();
        let domains: BTreeSet<String> = skips
            .sensitive
            .values()
            .flat_map(|bucket| bucket.domains.iter().cloned())
            .collect();
        let count: u32 = skips.sensitive.values().map(|bucket| bucket.count).sum();
        let names: Vec<String> = categories
            .iter()
            .map(|c| format!("\"{}\"", c.as_str()))
            .collect();
        warnings.push(ImportWarning {
            code: SENSITIVE_SKIPPED.into(),
            message: format!(
                "{count} cookies of sensitive sites were not imported ({}: {}): their sessions are bound to the \
                 source browser or device and a copy can sign the user out there or lock the account. Listing \
                 the domain in domains is not enough; only if the user explicitly asks, repeat with \
                 allowSensitive:[{}] (or allowSensitive:true)",
                category_names(&categories),
                domains.iter().cloned().collect::<Vec<_>>().join(", "),
                names.join(",")
            ),
            categories,
            domains: domains.into_iter().collect(),
            count: Some(count),
        });
    }
    if skips.device_bound.count > 0 {
        warnings.push(ImportWarning {
            code: DEVICE_BOUND_SKIPPED.into(),
            categories: Vec::new(),
            domains: skips.device_bound.domains.iter().cloned().collect(),
            count: Some(skips.device_bound.count),
            message: format!(
                "{} device-bound cookies ({}) were never imported: Cloudflare binds them to the device that \
                 passed the check, so the site may show its challenge again in Nautaz",
                skips.device_bound.count,
                DEVICE_BOUND_COOKIES.join(", ")
            ),
        });
    }
    let mut imported: BTreeMap<SensitivityCategory, BTreeSet<String>> = BTreeMap::new();
    for host in imported_hosts {
        if let Some(site) = classify_host(host) {
            imported
                .entry(site.category)
                .or_default()
                .insert(site.domain);
        }
    }
    for (category, domains) in imported {
        let list = domains.iter().cloned().collect::<Vec<_>>().join(", ");
        if category == C::Google {
            warnings.push(ImportWarning {
                code: SOURCE_SIGNOUT_RISK.into(),
                categories: vec![category],
                message: format!(
                    "{list} will likely sign this session out in the source browser once it sees it in Nautaz too, \
                     and the imported copy may stop working; prefer a less critical profile"
                ),
                domains: domains.into_iter().collect(),
                count: None,
            });
        } else {
            warnings.push(ImportWarning {
                code: SENSITIVE_IMPORTED.into(),
                categories: vec![category],
                message: format!(
                    "imported sessions of {list} ({}): {}; prefer a less critical profile",
                    category.as_str(),
                    imported_risk(category)
                ),
                domains: domains.into_iter().collect(),
                count: None,
            });
        }
    }
    warnings
}

/// `capabilities.cookies.sensitive`: categories, sites per category and the
/// always-excluded cookie names.
pub fn policy_capabilities() -> serde_json::Value {
    let mut sites: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for (pattern, category) in SENSITIVE_SITES {
        sites
            .entry(category.as_str())
            .or_default()
            .push(pattern.display());
    }
    serde_json::json!({
        "categories": SensitivityCategory::ALL,
        "default": "excluded",
        "optIn": "allowSensitive",
        "exhaustive": false,
        "sites": sites,
        "deviceBound": DEVICE_BOUND_COOKIES,
        "skipReasons": [SKIP_SENSITIVE, SKIP_DEVICE_BOUND],
        "warnings": [SENSITIVE_SKIPPED, DEVICE_BOUND_SKIPPED, SOURCE_SIGNOUT_RISK, SENSITIVE_IMPORTED],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn category(host: &str) -> Option<SensitivityCategory> {
        classify_host(host).map(|site| site.category)
    }

    #[test]
    fn s017_r18_classifies_each_category() {
        for (host, expected) in [
            ("accounts.google.com", C::Google),
            (".google.es", C::Google),
            ("www.youtube.com", C::Google),
            ("mail.gmail.com", C::Google),
            ("lh3.googleusercontent.com", C::Google),
            ("login.microsoftonline.com", C::Microsoft),
            (".live.com", C::Microsoft),
            ("outlook.office.com", C::Microsoft),
            ("outlook.com", C::Microsoft),
            ("appleid.apple.com", C::Apple),
            ("www.icloud.com", C::Apple),
            (".facebook.com", C::Social),
            ("x.com", C::Social),
            ("www.linkedin.com", C::Social),
            ("tiktok.com", C::Social),
            ("account.proton.me", C::Email),
            ("login.yahoo.com", C::Email),
            ("mail.yahoo.co.jp", C::Email),
            ("acme.okta.com", C::Identity),
            ("acme.auth0.com", C::Identity),
            ("api-1.duosecurity.com", C::Identity),
            ("www.amazon.com", C::Commerce),
            (".amazon.co.uk", C::Commerce),
            ("paypal.com", C::Commerce),
            ("dashboard.stripe.com", C::Commerce),
            ("www.bbva.es", C::Banking),
            ("www.chase.com", C::Banking),
        ] {
            assert_eq!(category(host), Some(expected), "{host}");
        }
    }

    #[test]
    fn s017_r18_reports_the_registrable_domain() {
        let site = classify_host("Login.MicrosoftOnline.com").unwrap();
        assert_eq!(site.domain, "microsoftonline.com");
        assert_eq!(
            classify_host("www.google.co.uk").unwrap().domain,
            "google.co.uk"
        );
        assert_eq!(classify_host(".amazon.de").unwrap().domain, "amazon.de");
    }

    #[test]
    fn s017_r18_ignores_lookalikes_and_ordinary_sites() {
        for host in [
            "gumroad.com",
            "github.com",
            "notgoogle.com",
            "google.com.evil.example",
            "google.example.org",
            "mygoogle.es",
            "gstatic.com",
            "fonts.gstatic.com",
            "amazonaws.com",
            "s3.amazonaws.com",
            "box.com",
            "app.localhost",
            "127.0.0.1",
            "",
            ".",
        ] {
            assert_eq!(classify_host(host), None, "{host}");
        }
    }

    #[test]
    fn s017_r18_the_table_is_consistent() {
        // Every category has at least one site, and no Domain row repeats.
        for category in SensitivityCategory::ALL {
            assert!(
                SENSITIVE_SITES.iter().any(|(_, c)| *c == category),
                "{category:?}"
            );
            assert_eq!(
                SensitivityCategory::parse(category.as_str()),
                Some(category)
            );
        }
        let mut seen = BTreeSet::new();
        for (pattern, _) in SENSITIVE_SITES {
            assert!(seen.insert(pattern.display()), "duplicate {pattern:?}");
            if let Domain(domain) = pattern {
                assert_eq!(*domain, domain.to_ascii_lowercase());
                assert!(domain.contains('.'), "{domain}");
            }
        }
        assert_eq!(
            sensitive_categories(["a.google.com", "x.com", "gumroad.com", "google.es"]),
            [C::Google, C::Social]
        );
    }

    #[test]
    fn s017_r17_device_bound_cookies_are_never_imported() {
        let all = SensitiveAllowance::all();
        for name in ["cf_clearance", "__cf_bm"] {
            assert!(is_device_bound(name));
            assert_eq!(
                cookie_verdict(name, ".gumroad.com", &all),
                CookieVerdict::DeviceBound
            );
            assert_eq!(
                cookie_verdict(name, ".google.com", &SensitiveAllowance::none()),
                CookieVerdict::DeviceBound,
                "device-bound wins over sensitive"
            );
        }
        assert!(!is_device_bound("CF_CLEARANCE"));
        assert!(!is_device_bound("cf_clearance_x"));
        assert!(!is_device_bound("_cfuvid"));
    }

    #[test]
    fn s017_r19_sensitive_sites_need_an_explicit_category_opt_in() {
        let none = SensitiveAllowance::none();
        assert_eq!(
            cookie_verdict("SID", ".google.com", &none),
            CookieVerdict::Sensitive(SensitiveSite {
                category: C::Google,
                domain: "google.com".into()
            })
        );
        assert_eq!(
            cookie_verdict("_gumroad_app_session", ".gumroad.com", &none),
            CookieVerdict::Import
        );
        let google = SensitiveAllowance::of([C::Google]);
        assert_eq!(
            cookie_verdict("SID", ".google.com", &google),
            CookieVerdict::Import
        );
        assert!(matches!(
            cookie_verdict("li_at", ".linkedin.com", &google),
            CookieVerdict::Sensitive(SensitiveSite {
                category: C::Social,
                ..
            })
        ));
        assert_eq!(
            cookie_verdict("li_at", ".linkedin.com", &SensitiveAllowance::all()),
            CookieVerdict::Import
        );
    }

    #[test]
    fn s017_r19_allow_sensitive_parses_true_false_and_known_categories() {
        let parse = |v: serde_json::Value| -> AllowSensitive { serde_json::from_value(v).unwrap() };
        assert_eq!(
            parse(json!(true)).allowance().unwrap(),
            SensitiveAllowance::all()
        );
        assert!(parse(json!(false)).allowance().unwrap().is_empty());
        assert!(parse(json!([])).allowance().unwrap().is_empty());
        assert_eq!(
            parse(json!(["social", "google", "google"]))
                .allowance()
                .unwrap()
                .categories(),
            [C::Google, C::Social]
        );
        let error = parse(json!(["google", "banks"])).allowance().unwrap_err();
        assert_eq!(error.code, "INVALID_ARGUMENT");
        assert!(error.message.contains("banks") && error.message.contains("banking"));
        assert!(serde_json::from_value::<AllowSensitive>(json!("google")).is_err());
        assert!(serde_json::from_value::<AllowSensitive>(json!(1)).is_err());
        assert_eq!(
            serde_json::to_value(AllowSensitive::categories(&[C::Google])).unwrap(),
            json!(["google"])
        );
    }

    fn skips(
        rows: &[(&str, &str)],
        allowance: &SensitiveAllowance,
    ) -> (PolicySkips, Vec<&'static str>) {
        let mut skips = PolicySkips::default();
        let reasons = rows
            .iter()
            .filter_map(|(name, host)| skips.record(&cookie_verdict(name, host, allowance), host))
            .collect();
        (skips, reasons)
    }

    #[test]
    fn s017_r19_skips_are_counted_per_category_with_bounded_domains() {
        let (skips, reasons) = skips(
            &[
                ("SID", ".google.com"),
                ("LSID", "accounts.google.com"),
                ("li_at", ".linkedin.com"),
                ("cf_clearance", ".shop.example"),
                ("ok", "gumroad.com"),
            ],
            &SensitiveAllowance::none(),
        );
        assert_eq!(
            reasons,
            ["sensitive", "sensitive", "sensitive", "deviceBound"]
        );
        assert_eq!(
            skips.sensitive_counts(),
            BTreeMap::from([(C::Google, 2), (C::Social, 1)])
        );
        assert_eq!(
            skips.sensitive[&C::Google].domains,
            BTreeSet::from(["google.com".to_string()])
        );
        assert_eq!(skips.device_bound.count, 1);
        assert_eq!(
            skips.device_bound.domains,
            BTreeSet::from(["shop.example".to_string()])
        );
        let mut many = PolicySkips::default();
        for i in 0..(MAX_POLICY_DOMAINS + 5) {
            let host = format!("s{i}.example");
            many.record(&CookieVerdict::DeviceBound, &host);
        }
        assert_eq!(many.device_bound.count as usize, MAX_POLICY_DOMAINS + 5);
        assert_eq!(many.device_bound.domains.len(), MAX_POLICY_DOMAINS);
    }

    #[test]
    fn s017_r20_warnings_explain_skips_and_how_to_opt_in() {
        let (skips, _) = skips(
            &[
                ("SID", ".google.com"),
                ("li_at", ".linkedin.com"),
                ("__cf_bm", ".shop.example"),
            ],
            &SensitiveAllowance::none(),
        );
        let warnings = import_warnings(["gumroad.com"], &skips);
        let codes: Vec<&str> = warnings.iter().map(|w| w.code.as_str()).collect();
        assert_eq!(codes, [SENSITIVE_SKIPPED, DEVICE_BOUND_SKIPPED]);
        let skipped = &warnings[0];
        assert_eq!(skipped.categories, [C::Google, C::Social]);
        assert_eq!(skipped.domains, ["google.com", "linkedin.com"]);
        assert_eq!(skipped.count, Some(2));
        assert!(
            skipped
                .message
                .contains("allowSensitive:[\"google\",\"social\"]")
                && skipped.message.contains("not enough"),
            "{}",
            skipped.message
        );
        let wire = serde_json::to_value(skipped).unwrap();
        assert_eq!(wire["categories"], json!(["google", "social"]));
        assert_eq!(wire["count"], 2);
        let bound = &warnings[1];
        assert_eq!(bound.domains, ["shop.example"]);
        assert!(bound.message.contains("cf_clearance"));
        assert!(
            serde_json::to_value(bound)
                .unwrap()
                .get("categories")
                .is_none()
        );
        assert!(import_warnings(["gumroad.com"], &PolicySkips::default()).is_empty());
    }

    #[test]
    fn s017_r20_opted_in_categories_warn_about_what_was_imported() {
        let warnings = import_warnings(
            [
                ".google.com",
                "accounts.google.com",
                ".youtube.com",
                ".linkedin.com",
                "www.bbva.es",
                "gumroad.com",
            ],
            &PolicySkips::default(),
        );
        let codes: Vec<(&str, Vec<SensitivityCategory>)> = warnings
            .iter()
            .map(|w| (w.code.as_str(), w.categories.clone()))
            .collect();
        assert_eq!(
            codes,
            [
                (SOURCE_SIGNOUT_RISK, vec![C::Google]),
                (SENSITIVE_IMPORTED, vec![C::Social]),
                (SENSITIVE_IMPORTED, vec![C::Banking]),
            ]
        );
        assert_eq!(warnings[0].domains, ["google.com", "youtube.com"]);
        assert!(warnings[0].message.contains("source browser"));
        assert_eq!(warnings[0].count, None);
        assert!(warnings[1].message.contains("li_at"));
        assert_eq!(warnings[2].domains, ["bbva.es"]);
    }

    #[test]
    fn s017_signout_risk_keeps_matching_google_only() {
        assert_eq!(
            signout_risk_domain(".google.com").as_deref(),
            Some("google.com")
        );
        assert_eq!(
            signout_risk_domain("youtube.com.mx").as_deref(),
            Some("youtube.com.mx")
        );
        assert_eq!(signout_risk_domain("login.microsoftonline.com"), None);
        assert_eq!(
            signout_risk_domains(["b.youtube.com", "google.com", ".google.com", "x.com"]),
            ["google.com", "youtube.com"]
        );
    }

    #[test]
    fn s017_r21_capabilities_list_categories_sites_and_device_bound_names() {
        let caps = policy_capabilities();
        assert_eq!(
            caps["categories"],
            json!([
                "google",
                "microsoft",
                "apple",
                "social",
                "email",
                "identity",
                "commerce",
                "banking"
            ])
        );
        assert_eq!(caps["deviceBound"], json!(["cf_clearance", "__cf_bm"]));
        assert_eq!(caps["default"], "excluded");
        assert_eq!(caps["exhaustive"], false);
        let google = caps["sites"]["google"].as_array().unwrap();
        assert!(google.contains(&json!("google.<tld>")) && google.contains(&json!("gmail.com")));
        assert!(!google.contains(&json!("gstatic.com")));
    }
}
