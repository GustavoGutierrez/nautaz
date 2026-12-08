//! Spec 018: pure model of the "Sesión" section of the panel menu, the session chip and
//! the default-profile preference (no egui, no engine; TDD).
//!
//! It turns the `cookies sources` report into picker options, parses the domains field
//! with the protocol's own rules, decides when "Conectar" is enabled (a source, domains or
//! "Todos los dominios", and an explicit confirmation when the import risks signing the
//! source browser out) and builds the exact `cookies` command the window runs. The window
//! never reimplements the import: it sends this command through the engine.

use crate::i18n::{Key, Locale, tr, tr_n};
use nautaz_protocol::{
    AllowSensitive, BrowserKind, CommandError, CookieSession, CookiesAction, CookiesQuery,
    ImportSource, MAX_COOKIE_DOMAINS, SensitivityCategory, SourceVia, normalize_domain_filter,
    sensitive_categories, signout_risk_domains,
};
use serde_json::Value;
use std::collections::BTreeSet;

/// Short browser name for chips and rows.
pub fn browser_short(browser: BrowserKind) -> &'static str {
    match browser {
        BrowserKind::Chrome => "Chrome",
        BrowserKind::Brave => "Brave",
        BrowserKind::Chromium => "Chromium",
        BrowserKind::Edge => "Edge",
        BrowserKind::Vivaldi => "Vivaldi",
    }
}

/// One choice of the browser/profile picker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceOption {
    /// `from` of the import; `None` = the effective default source (whatever it is:
    /// flag, env, saved or auto, including an explicit user data dir).
    pub from: Option<ImportSource>,
    pub browser: Option<BrowserKind>,
    /// Profile directory (`Default`, `Profile 1`…).
    pub dir: Option<String>,
    /// Display name from `Local State` (`Personal`), when it has one.
    pub name: Option<String>,
    /// This profile is the effective default.
    pub is_default: bool,
    /// The browser's last used profile.
    pub last_used: bool,
}

/// Picker built from the `cookies sources` report.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Picker {
    pub options: Vec<SourceOption>,
    /// Index of the option preselected in a new form (the default, else the first).
    pub preselected: Option<usize>,
    /// `defaultError.code` when there is no usable default.
    pub default_error: Option<String>,
    /// Spec 042-C: why `import` does not run on this system (`unverified-platform`,
    /// `unsupported-platform`); `None` = it runs.
    pub import_unavailable: Option<String>,
    /// Spec 042-C: import runs as an opt-in preview (not verified on this system).
    pub import_preview: bool,
}

impl Picker {
    /// Display name of a profile (`Personal`) when the report knows it.
    pub fn profile_name(&self, browser: Option<BrowserKind>, dir: &str) -> Option<&str> {
        self.options
            .iter()
            .find(|o| o.browser == browser && o.dir.as_deref() == Some(dir))
            .and_then(|o| o.name.as_deref())
    }
}

/// Picker options: the effective default first (`from` omitted), then every profile of
/// every installed browser in report order.
pub fn picker(sources: &Value) -> Picker {
    let browser_of = |v: &Value| v.as_str().and_then(BrowserKind::parse);
    let default = sources.get("default").filter(|d| !d.is_null());
    let default_browser = default.and_then(|d| d.get("browser")).and_then(browser_of);
    let default_dir = default
        .and_then(|d| d.get("profile"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let mut options = Vec::new();
    let browsers = sources["browsers"].as_array().cloned().unwrap_or_default();
    let name_of = |browser: Option<BrowserKind>, dir: &str| -> Option<String> {
        browsers
            .iter()
            .filter(|b| browser_of(&b["browser"]) == browser)
            .flat_map(|b| b["profiles"].as_array().cloned().unwrap_or_default())
            .find(|p| p["dir"].as_str() == Some(dir))
            .and_then(|p| p["name"].as_str().map(str::to_owned))
    };
    if let Some(dir) = &default_dir {
        options.push(SourceOption {
            from: None,
            browser: default_browser,
            dir: Some(dir.clone()),
            name: default_browser.and_then(|b| name_of(Some(b), dir)),
            is_default: true,
            last_used: false,
        });
    }
    for entry in &browsers {
        let Some(browser) = browser_of(&entry["browser"]) else {
            continue;
        };
        if entry["installed"].as_bool() != Some(true) {
            continue;
        }
        let last = entry["lastUsed"].as_str();
        for profile in entry["profiles"].as_array().into_iter().flatten() {
            let Some(dir) = profile["dir"].as_str() else {
                continue;
            };
            options.push(SourceOption {
                from: Some(ImportSource {
                    browser: Some(browser),
                    profile: Some(dir.to_owned()),
                    user_data_dir: None,
                }),
                browser: Some(browser),
                dir: Some(dir.to_owned()),
                name: profile["name"].as_str().map(str::to_owned),
                is_default: profile["default"].as_bool() == Some(true),
                last_used: last == Some(dir),
            });
        }
    }
    let import = &sources["import"];
    Picker {
        preselected: (!options.is_empty()).then_some(0),
        options,
        default_error: sources["defaultError"]["code"].as_str().map(str::to_owned),
        import_unavailable: (import["available"].as_bool() == Some(false)).then(|| {
            import["reason"]
                .as_str()
                .unwrap_or("unsupported-platform")
                .to_owned()
        }),
        import_preview: import["available"].as_bool() == Some(true)
            && import["verified"].as_bool() == Some(false),
    }
}

/// "Google Chrome · Personal (Profile 1)" style text of a profile.
pub fn profile_text(browser: Option<BrowserKind>, dir: &str, name: Option<&str>) -> String {
    let profile = match name.filter(|n| !n.is_empty() && *n != dir) {
        Some(name) => format!("{name} ({dir})"),
        None => dir.to_owned(),
    };
    match browser {
        Some(browser) => format!("{} · {profile}", browser_long(browser)),
        None => profile,
    }
}

/// Product name as the browser itself calls it.
pub fn browser_long(browser: BrowserKind) -> &'static str {
    match browser {
        BrowserKind::Chrome => "Google Chrome",
        BrowserKind::Edge => "Microsoft Edge",
        other => browser_short(other),
    }
}

/// Label of a picker option with its default / last-used marks.
pub fn option_label(locale: Locale, option: &SourceOption, picker: &Picker) -> String {
    let _ = picker;
    let text = profile_text(
        option.browser,
        option.dir.as_deref().unwrap_or(""),
        option.name.as_deref(),
    );
    if option.from.is_none() {
        return tr_n(locale, Key::SessionDefaultOption, text);
    }
    let mut label = text;
    if option.is_default {
        label = format!("{label} · {}", tr(locale, Key::SessionDefaultMark));
    }
    if option.last_used {
        label = format!("{label} · {}", tr(locale, Key::SessionLastUsedMark));
    }
    label
}

/// Result of parsing the domains field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DomainsInput {
    Empty,
    Valid(Vec<String>),
    /// The first entry the protocol rejects, as typed.
    Invalid(String),
    TooMany,
}

/// Comma/space/semicolon-separated hosts, normalized and de-duplicated with the same
/// rules as the protocol (`normalize_domain_filter`), in typing order.
pub fn parse_domains(text: &str) -> DomainsInput {
    let mut domains: Vec<String> = Vec::new();
    for raw in text
        .split(|c: char| c == ',' || c == ';' || c.is_whitespace())
        .filter(|part| !part.is_empty())
    {
        match normalize_domain_filter(raw) {
            Ok(domain) => {
                if !domains.contains(&domain) {
                    domains.push(domain);
                }
            }
            Err(_) => return DomainsInput::Invalid(raw.to_owned()),
        }
    }
    match domains.len() {
        0 => DomainsInput::Empty,
        n if n > MAX_COOKIE_DOMAINS => DomainsInput::TooMany,
        _ => DomainsInput::Valid(domains),
    }
}

/// What the section warns about before connecting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Risk {
    /// "Todos los dominios" is ticked.
    pub all_domains: bool,
    /// Typed domains whose session the source browser will likely lose (Google), only
    /// when the Google category is ticked (otherwise they are skipped, not imported).
    pub signout: Vec<String>,
    /// Sensitive categories the person ticked (and that apply to the form).
    pub allowed: Vec<SensitivityCategory>,
}

/// The form of one space's section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectForm {
    /// Index into [`Picker::options`].
    pub source: Option<usize>,
    pub domains: String,
    pub all_domains: bool,
    pub include_session: bool,
    /// Sensitive categories ticked (unticked by default: their cookies are skipped).
    pub allowed: BTreeSet<SensitivityCategory>,
    /// The person ticked "Entiendo el riesgo" for the current [`Risk`].
    pub confirmed: bool,
}

impl Default for ConnectForm {
    fn default() -> Self {
        Self {
            source: None,
            domains: String::new(),
            all_domains: false,
            include_session: true,
            allowed: BTreeSet::new(),
            confirmed: false,
        }
    }
}

/// Sensitive categories the form touches, each offered as an unticked checkbox: every
/// category for "Todos los dominios", those of the typed domains otherwise.
pub fn sensitive_choices(form: &ConnectForm) -> Vec<SensitivityCategory> {
    if form.all_domains {
        return SensitivityCategory::ALL.to_vec();
    }
    match parse_domains(&form.domains) {
        DomainsInput::Valid(domains) => sensitive_categories(domains.iter().map(String::as_str)),
        _ => Vec::new(),
    }
}

/// Ticked categories that apply to the form (a tick left over from other domains is
/// ignored), in category order.
pub fn allowed_categories(form: &ConnectForm) -> Vec<SensitivityCategory> {
    sensitive_choices(form)
        .into_iter()
        .filter(|category| form.allowed.contains(category))
        .collect()
}

/// The warning the form needs confirmed, if any: always for "Todos los dominios", and
/// whenever a sensitive category is ticked (Google adds its sign-out warning).
pub fn risk(form: &ConnectForm) -> Option<Risk> {
    let allowed = allowed_categories(form);
    if form.all_domains {
        return Some(Risk {
            all_domains: true,
            signout: Vec::new(),
            allowed,
        });
    }
    let DomainsInput::Valid(domains) = parse_domains(&form.domains) else {
        return None;
    };
    let signout = if allowed.contains(&SensitivityCategory::Google) {
        signout_risk_domains(domains.iter().map(String::as_str))
    } else {
        Vec::new()
    };
    (!allowed.is_empty()).then_some(Risk {
        all_domains: false,
        signout,
        allowed,
    })
}

/// Name of a sensitive category in the section.
pub fn category_label(locale: Locale, category: SensitivityCategory) -> &'static str {
    let key = match category {
        SensitivityCategory::Google => Key::SessionCategoryGoogle,
        SensitivityCategory::Microsoft => Key::SessionCategoryMicrosoft,
        SensitivityCategory::Apple => Key::SessionCategoryApple,
        SensitivityCategory::Social => Key::SessionCategorySocial,
        SensitivityCategory::Email => Key::SessionCategoryEmail,
        SensitivityCategory::Identity => Key::SessionCategoryIdentity,
        SensitivityCategory::Commerce => Key::SessionCategoryCommerce,
        SensitivityCategory::Banking => Key::SessionCategoryBanking,
    };
    tr(locale, key)
}

/// One-line risk of importing a sensitive category.
pub fn category_warning(locale: Locale, category: SensitivityCategory) -> &'static str {
    let key = match category {
        SensitivityCategory::Google => Key::SessionCategoryWarnGoogle,
        SensitivityCategory::Microsoft => Key::SessionCategoryWarnMicrosoft,
        SensitivityCategory::Apple => Key::SessionCategoryWarnApple,
        SensitivityCategory::Social => Key::SessionCategoryWarnSocial,
        SensitivityCategory::Email => Key::SessionCategoryWarnEmail,
        SensitivityCategory::Identity => Key::SessionCategoryWarnIdentity,
        SensitivityCategory::Commerce => Key::SessionCategoryWarnCommerce,
        SensitivityCategory::Banking => Key::SessionCategoryWarnBanking,
    };
    tr(locale, key)
}

/// Notice after "Conectar": imported cookies, then what was left out and why
/// (`sensitiveSkipped` per category, `skipped.deviceBound`).
pub fn import_summary(locale: Locale, result: &Value) -> String {
    let count = result["imported"].as_u64().unwrap_or(0) as u32;
    let mut text = tr_n(locale, Key::SessionImported, cookies_text(locale, count));
    let skipped: Vec<String> = SensitivityCategory::ALL
        .into_iter()
        .filter_map(|category| {
            let n = result["sensitiveSkipped"][category.as_str()].as_u64()?;
            (n > 0).then(|| format!("{} {n}", category_label(locale, category)))
        })
        .collect();
    if !skipped.is_empty() {
        text.push(' ');
        text.push_str(&tr_n(
            locale,
            Key::SessionSkippedSensitive,
            skipped.join(", "),
        ));
    }
    let bound = result["skipped"]["deviceBound"].as_u64().unwrap_or(0);
    if bound > 0 {
        text.push(' ');
        text.push_str(&tr_n(locale, Key::SessionSkippedDeviceBound, bound));
    }
    text
}

/// Why "Conectar" is disabled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Blocker {
    /// Spec 042-C: importing does not run on this system (the reason code).
    ImportUnavailable(String),
    NoSource,
    NoDomains,
    InvalidDomain(String),
    TooManyDomains,
    NotConfirmed,
}

impl Blocker {
    pub fn text(&self, locale: Locale) -> String {
        match self {
            Blocker::ImportUnavailable(reason) => tr(
                locale,
                if reason == "unverified-platform" {
                    Key::SessionImportUnverified
                } else {
                    Key::SessionImportUnsupported
                },
            )
            .to_owned(),
            Blocker::NoSource => tr(locale, Key::SessionBlockedNoSource).to_owned(),
            Blocker::NoDomains => tr(locale, Key::SessionBlockedNoDomains).to_owned(),
            Blocker::InvalidDomain(raw) => tr_n(locale, Key::SessionBlockedInvalid, raw),
            Blocker::TooManyDomains => tr_n(locale, Key::SessionBlockedTooMany, MAX_COOKIE_DOMAINS),
            Blocker::NotConfirmed => tr(locale, Key::SessionBlockedConfirm).to_owned(),
        }
    }
}

/// The `cookies import` the button runs, or why it is disabled. No lease: the window
/// never holds one, so an agent's lease is honoured.
pub fn connect_query(
    space: &str,
    form: &ConnectForm,
    picker: &Picker,
) -> Result<CookiesQuery, Blocker> {
    if let Some(reason) = &picker.import_unavailable {
        return Err(Blocker::ImportUnavailable(reason.clone()));
    }
    let option = form
        .source
        .and_then(|index| picker.options.get(index))
        .ok_or(Blocker::NoSource)?;
    let domains = if form.all_domains {
        None
    } else {
        match parse_domains(&form.domains) {
            DomainsInput::Empty => return Err(Blocker::NoDomains),
            DomainsInput::Invalid(raw) => return Err(Blocker::InvalidDomain(raw)),
            DomainsInput::TooMany => return Err(Blocker::TooManyDomains),
            DomainsInput::Valid(domains) => Some(domains),
        }
    };
    if risk(form).is_some() && !form.confirmed {
        return Err(Blocker::NotConfirmed);
    }
    let allowed = allowed_categories(form);
    Ok(CookiesQuery {
        space: Some(space.to_owned()),
        from: option.from.clone(),
        domains,
        all_domains: form.all_domains.then_some(true),
        include_session: Some(form.include_session),
        allow_sensitive: (!allowed.is_empty()).then(|| AllowSensitive::categories(&allowed)),
        ..action_query(CookiesAction::Import)
    })
}

/// `cookies clear` of one import session ("Desconectar").
pub fn disconnect_query(space: &str, session: &str) -> CookiesQuery {
    CookiesQuery {
        space: Some(space.to_owned()),
        session: Some(session.to_owned()),
        ..action_query(CookiesAction::Clear)
    }
}

/// `cookies setDefault` for a picker option (`None` = "Automático", `reset:true`).
pub fn set_default_query(option: Option<&SourceOption>) -> CookiesQuery {
    let from = option.map(|option| {
        option.from.clone().unwrap_or(ImportSource {
            browser: option.browser,
            profile: option.dir.clone(),
            user_data_dir: None,
        })
    });
    CookiesQuery {
        reset: from.is_none().then_some(true),
        from,
        ..action_query(CookiesAction::SetDefault)
    }
}

/// A query with only an action (sources, default).
pub fn action_query(action: CookiesAction) -> CookiesQuery {
    CookiesQuery {
        action,
        space: None,
        from: None,
        domains: None,
        all_domains: None,
        include_session: None,
        allow_sensitive: None,
        include: None,
        origins: None,
        max_storage_bytes: None,
        session: None,
        reset: None,
        limit: None,
        lease: None,
    }
}

/// Human text of a failed `cookies` action (never a cookie value: errors carry none).
pub fn error_text(locale: Locale, error: &CommandError) -> String {
    let key = match error.code.as_str() {
        "COOKIE_KEYRING_UNAVAILABLE" => Key::SessionErrorKeyring,
        "COOKIE_SOURCE_NOT_FOUND" => Key::SessionErrorSourceNotFound,
        "COOKIE_PROFILE_NOT_FOUND" => Key::SessionErrorProfileNotFound,
        "COOKIE_SESSION_LIMIT" => Key::SessionErrorLimit,
        "COOKIE_NO_SOURCE" => Key::SessionErrorNoSource,
        "COOKIE_DB_UNREADABLE" => Key::SessionErrorDb,
        "COOKIE_UNSUPPORTED_PLATFORM" => Key::SessionErrorUnsupported,
        "LEASE_REQUIRED" | "LEASE_MISMATCH" | "LEASE_BUSY" => Key::SessionErrorLease,
        "ENGINE_UNAVAILABLE" => Key::CanopyErrorUnavailable,
        _ => return tr_n(locale, Key::SessionErrorGeneric, &error.message),
    };
    tr(locale, key).to_owned()
}

/// Chip of the panel header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionChip {
    pub label: String,
    pub tooltip: String,
}

/// Source of a session in short form: "Chrome · Personal" (folder name when the import
/// came from an explicit user data dir).
pub fn session_source(locale: Locale, session: &CookieSession, picker: &Picker) -> String {
    // Spec 027: a `state load` names the file, not a browser profile.
    if session.resolved_from.via == SourceVia::StateFile {
        return format!(
            "{} · {}",
            tr(locale, Key::SessionViaStateFile),
            session.profile
        );
    }
    let profile = picker
        .profile_name(session.browser, &session.profile)
        .unwrap_or(&session.profile);
    let origin = match (session.browser, &session.user_data_dir) {
        (Some(browser), _) => browser_short(browser).to_owned(),
        (None, Some(dir)) => std::path::Path::new(dir)
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_owned)
            .unwrap_or_else(|| tr(locale, Key::SessionCustomDir).to_owned()),
        (None, None) => tr(locale, Key::SessionCustomDir).to_owned(),
    };
    format!("{origin} · {profile}")
}

/// "gumroad.com, google.com" or "todos los dominios".
pub fn session_domains(locale: Locale, session: &CookieSession) -> String {
    match &session.domains {
        Some(domains) if !session.all_domains => domains.join(", "),
        _ => tr(locale, Key::SessionAllDomainsShort).to_owned(),
    }
}

fn cookies_text(locale: Locale, count: u32) -> String {
    let key = if count == 1 {
        Key::SessionCookiesOne
    } else {
        Key::SessionCookiesMany
    };
    tr_n(locale, key, count)
}

fn summary(locale: Locale, session: &CookieSession, picker: &Picker) -> String {
    format!(
        "{} — {} — {}",
        session_source(locale, session, picker),
        session_domains(locale, session),
        cookies_text(locale, session.cookies)
    )
}

/// Local "HH:MM" of a unix-ms instant, `offset` seconds east of UTC.
pub fn clock(at_ms: u64, offset: i64) -> String {
    let seconds = (at_ms / 1000) as i64 + offset;
    let day = seconds.rem_euclid(86_400);
    format!("{:02}:{:02}", day / 3_600, day % 3_600 / 60)
}

/// One row of the connected list: source · domains · cookies · time.
pub fn session_row(
    locale: Locale,
    session: &CookieSession,
    picker: &Picker,
    offset: i64,
) -> String {
    format!(
        "{} — {}",
        summary(locale, session, picker),
        clock(session.imported_at, offset)
    )
}

/// Chip: hidden without sessions; one → its source; several → "N sesiones". The tooltip
/// lists every session (source, domains, cookies).
pub fn chip(locale: Locale, sessions: &[CookieSession], picker: &Picker) -> Option<SessionChip> {
    let label = match sessions {
        [] => return None,
        [one] => session_source(locale, one, picker),
        many => tr_n(locale, Key::SessionChipMany, many.len()),
    };
    let mut tooltip = tr(locale, Key::SessionChipTooltip).to_owned();
    for session in sessions {
        tooltip.push('\n');
        tooltip.push_str(&summary(locale, session, picker));
    }
    Some(SessionChip { label, tooltip })
}

/// Precedence source of the effective default, in words (for the preferences note).
pub fn via_text(locale: Locale, via: SourceVia) -> &'static str {
    match via {
        SourceVia::Explicit => tr(locale, Key::SessionViaExplicit),
        SourceVia::Flag => "--cookie-source",
        SourceVia::Env => "NAUTAZ_COOKIE_SOURCE",
        SourceVia::Config => tr(locale, Key::SessionViaConfig),
        SourceVia::Auto => tr(locale, Key::SessionViaAuto),
        SourceVia::StateFile => tr(locale, Key::SessionViaStateFile),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nautaz_protocol::{CookieSessions, ResolvedFrom};
    use serde_json::json;

    #[test]
    fn s027_state_file_session_names_the_file() {
        let session = CookieSession {
            id: "s1".into(),
            source: Some("stateFile".into()),
            browser: None,
            user_data_dir: Some("/home/me/.auth".into()),
            profile: "tienda.json".into(),
            domains: Some(vec!["tienda.test".into()]),
            all_domains: false,
            include_session: true,
            imported_at: 0,
            imported: 1,
            cookies: 1,
            resolved_from: ResolvedFrom {
                browser: None,
                user_data_dir: Some("/home/me/.auth".into()),
                profile: "tienda.json".into(),
                via: SourceVia::StateFile,
            },
            local_storage: None,
            session_storage: None,
            keys: Vec::new(),
            storage_keys: Vec::new(),
        };
        let picker = picker(&sources());
        assert_eq!(
            session_source(Locale::Es, &session, &picker),
            "archivo de estado · tienda.json"
        );
        assert_eq!(
            session_source(Locale::En, &session, &picker),
            "state file · tienda.json"
        );
        assert_eq!(via_text(Locale::En, SourceVia::StateFile), "state file");
    }

    fn sources() -> Value {
        json!({
            "platform": "linux",
            "browsers": [
                {"browser": "chrome", "name": "Google Chrome", "installed": true, "lastUsed": "Profile 1",
                 "default": true, "profiles": [
                    {"dir": "Default", "name": "Trabajo", "default": false},
                    {"dir": "Profile 1", "name": "Personal", "default": true},
                 ]},
                {"browser": "brave", "name": "Brave", "installed": false, "lastUsed": null, "default": false, "profiles": []},
                {"browser": "chromium", "name": "Chromium", "installed": true, "lastUsed": null, "default": false,
                 "profiles": [{"dir": "Default", "name": null, "default": false}]},
            ],
            "systemDefaultBrowser": "chrome",
            "default": {"browser": "chrome", "profile": "Profile 1", "via": "auto"},
        })
    }

    fn session(
        id: &str,
        browser: Option<BrowserKind>,
        profile: &str,
        domains: Option<Vec<&str>>,
        imported: u32,
    ) -> CookieSession {
        CookieSession {
            id: id.into(),
            source: None,
            browser,
            user_data_dir: browser.is_none().then(|| "/tmp/synthetic/ud".to_string()),
            profile: profile.into(),
            domains: domains
                .as_ref()
                .map(|d| d.iter().map(|s| s.to_string()).collect()),
            all_domains: domains.is_none(),
            include_session: true,
            imported_at: 1_764_333_060_000, // 2025-11-28 12:31:00 UTC
            imported,
            cookies: imported,
            resolved_from: ResolvedFrom {
                browser,
                user_data_dir: None,
                profile: profile.into(),
                via: SourceVia::Explicit,
            },
            local_storage: None,
            session_storage: None,
            keys: Vec::new(),
            storage_keys: Vec::new(),
        }
    }

    #[test]
    fn s042c_c06_connect_is_offered_only_where_import_is_available() {
        // Linux (or an older report without `import`): import is offered.
        let available = picker(&sources());
        assert_eq!(available.import_unavailable, None);
        let form = ConnectForm {
            source: Some(0),
            domains: "tienda.test".into(),
            ..ConnectForm::default()
        };
        assert!(connect_query("s1", &form, &available).is_ok());
        // Windows/macOS until verified: no import; the reason and the alternative instead.
        let mut report = sources();
        report["platform"] = json!("windows");
        report["import"] = json!({"available": false, "verified": false,
            "reason": "unverified-platform", "alternative": "qa-profile"});
        let off = picker(&report);
        assert_eq!(
            off.import_unavailable.as_deref(),
            Some("unverified-platform")
        );
        let blocked = connect_query("s1", &form, &off).unwrap_err();
        assert_eq!(
            blocked,
            Blocker::ImportUnavailable("unverified-platform".into())
        );
        assert!(
            blocked.text(Locale::Es).contains("perfil de QA"),
            "{}",
            blocked.text(Locale::Es)
        );
        assert!(
            blocked.text(Locale::En).contains("QA profile"),
            "{}",
            blocked.text(Locale::En)
        );
        report["import"]["reason"] = json!("unsupported-platform");
        let none = connect_query("s1", &form, &picker(&report)).unwrap_err();
        assert!(
            none.text(Locale::Es).contains("no está disponible"),
            "{}",
            none.text(Locale::Es)
        );
        // A preview (opt-in) import is offered, and says it is not verified.
        report["import"] = json!({"available": true, "verified": false, "reason": "preview"});
        let preview = picker(&report);
        assert_eq!(preview.import_unavailable, None);
        assert!(preview.import_preview);
        assert!(connect_query("s1", &form, &preview).is_ok());
        // Disconnecting explains its scope: this space only, the source is not touched.
        assert!(tr(Locale::Es, Key::SessionDisconnectTooltip).contains("no toca"));
        assert!(tr(Locale::En, Key::SessionDisconnectTooltip).contains("not touched"));
    }

    #[test]
    fn s018_picker_lists_default_first_then_installed_profiles_with_marks() {
        let picker = picker(&sources());
        assert_eq!(picker.options.len(), 4);
        assert_eq!(picker.preselected, Some(0));
        let default = &picker.options[0];
        assert_eq!(default.from, None);
        assert_eq!(default.browser, Some(BrowserKind::Chrome));
        assert_eq!(default.dir.as_deref(), Some("Profile 1"));
        assert_eq!(default.name.as_deref(), Some("Personal"));
        let work = &picker.options[1];
        assert_eq!(
            work.from,
            Some(ImportSource {
                browser: Some(BrowserKind::Chrome),
                profile: Some("Default".into()),
                user_data_dir: None
            })
        );
        assert!(!work.is_default && !work.last_used);
        let personal = &picker.options[2];
        assert!(personal.is_default && personal.last_used);
        // Brave is not installed: no options. Chromium's unnamed profile keeps its dir.
        assert_eq!(picker.options[3].browser, Some(BrowserKind::Chromium));
        assert_eq!(picker.options[3].name, None);
        assert_eq!(
            picker.profile_name(Some(BrowserKind::Chrome), "Profile 1"),
            Some("Personal")
        );
        assert_eq!(
            picker.profile_name(Some(BrowserKind::Chromium), "Default"),
            None
        );
        assert_eq!(picker.default_error, None);
    }

    #[test]
    fn s018_picker_labels_show_display_name_dir_and_marks() {
        let picker = picker(&sources());
        assert_eq!(
            option_label(Locale::Es, &picker.options[0], &picker),
            "Predeterminado · Google Chrome · Personal (Profile 1)"
        );
        assert_eq!(
            option_label(Locale::Es, &picker.options[1], &picker),
            "Google Chrome · Trabajo (Default)"
        );
        assert_eq!(
            option_label(Locale::En, &picker.options[2], &picker),
            "Google Chrome · Personal (Profile 1) · default · last used"
        );
        assert_eq!(
            option_label(Locale::En, &picker.options[3], &picker),
            "Chromium · Default"
        );
        assert_eq!(profile_text(None, "Default", Some("Default")), "Default");
    }

    #[test]
    fn s018_picker_without_default_preselects_nothing_and_keeps_the_error() {
        let report = json!({
            "browsers": [{"browser": "chrome", "name": "Google Chrome", "installed": true, "lastUsed": null,
                          "default": false, "profiles": [{"dir": "Default", "name": "Gus", "default": false}]}],
            "default": null,
            "defaultError": {"code": "COOKIE_NO_SOURCE", "message": "none"},
        });
        let picker = picker(&report);
        assert_eq!(picker.options.len(), 1);
        assert_eq!(picker.preselected, Some(0));
        assert_eq!(picker.default_error.as_deref(), Some("COOKIE_NO_SOURCE"));
        let empty = super::picker(&json!({"browsers": [], "default": null}));
        assert!(empty.options.is_empty());
        assert_eq!(empty.preselected, None);
    }

    #[test]
    fn s018_default_from_an_explicit_dir_is_still_offered() {
        let report = json!({"browsers": [], "default": {"userDataDir": "/srv/ud", "profile": "Default", "via": "env"}});
        let picker = picker(&report);
        assert_eq!(picker.options.len(), 1);
        assert_eq!(picker.options[0].from, None);
        assert_eq!(picker.options[0].browser, None);
        assert_eq!(
            option_label(Locale::En, &picker.options[0], &picker),
            "Default · Default"
        );
    }

    #[test]
    fn s018_t1_domains_use_the_protocol_rules() {
        assert_eq!(parse_domains("  "), DomainsInput::Empty);
        assert_eq!(parse_domains(" , ;"), DomainsInput::Empty);
        assert_eq!(
            parse_domains("Gumroad.com, .github.com;gumroad.com  app.localhost"),
            DomainsInput::Valid(vec![
                "gumroad.com".into(),
                "github.com".into(),
                "app.localhost".into()
            ])
        );
        assert_eq!(
            parse_domains("gumroad.com, com"),
            DomainsInput::Invalid("com".into())
        );
        assert_eq!(
            parse_domains("https://x.com/a"),
            DomainsInput::Invalid("https://x.com/a".into())
        );
        let many: Vec<String> = (0..=MAX_COOKIE_DOMAINS)
            .map(|i| format!("d{i}.com"))
            .collect();
        assert_eq!(parse_domains(&many.join(",")), DomainsInput::TooMany);
        let max: Vec<String> = (0..MAX_COOKIE_DOMAINS)
            .map(|i| format!("d{i}.com"))
            .collect();
        assert!(
            matches!(parse_domains(&max.join(",")), DomainsInput::Valid(d) if d.len() == MAX_COOKIE_DOMAINS)
        );
    }

    #[test]
    fn s018_google_domains_and_all_domains_need_confirmation() {
        let mut form = ConnectForm {
            domains: "gumroad.com".into(),
            ..Default::default()
        };
        assert_eq!(risk(&form), None);
        // Typed Google domains alone are skipped, not imported: no confirmation.
        form.domains = "gumroad.com, mail.google.com, youtube.com".into();
        assert_eq!(risk(&form), None);
        // Ticking Google brings back the sign-out warning and the confirmation.
        form.allowed.insert(SensitivityCategory::Google);
        assert_eq!(
            risk(&form),
            Some(Risk {
                all_domains: false,
                signout: vec!["google.com".into(), "youtube.com".into()],
                allowed: vec![SensitivityCategory::Google],
            })
        );
        form.domains = "google.es".into();
        assert_eq!(risk(&form).unwrap().signout, ["google.es"]);
        form.all_domains = true;
        form.domains = "gumroad.com".into();
        form.allowed.clear();
        assert_eq!(
            risk(&form),
            Some(Risk {
                all_domains: true,
                signout: vec![],
                allowed: vec![],
            })
        );
        // Invalid input is not a risk yet (the blocker says why).
        let bad = ConnectForm {
            domains: "google".into(),
            ..Default::default()
        };
        assert_eq!(risk(&bad), None);
    }

    #[test]
    fn s018_r09_sensitive_categories_are_offered_unticked_per_form() {
        let mut form = ConnectForm {
            domains: "gumroad.com".into(),
            ..Default::default()
        };
        assert!(sensitive_choices(&form).is_empty());
        form.domains = "linkedin.com, accounts.google.com, gumroad.com, x.com".into();
        assert_eq!(
            sensitive_choices(&form),
            [SensitivityCategory::Google, SensitivityCategory::Social]
        );
        assert!(allowed_categories(&form).is_empty(), "unticked by default");
        form.domains = "bad_".into();
        assert!(sensitive_choices(&form).is_empty());
        // All domains: every category, all excluded until ticked.
        let all = ConnectForm {
            all_domains: true,
            ..Default::default()
        };
        assert_eq!(sensitive_choices(&all), SensitivityCategory::ALL);
        assert!(allowed_categories(&all).is_empty());
        // A tick that no longer applies (other domains) is ignored.
        let mut stale = ConnectForm {
            domains: "gumroad.com".into(),
            ..Default::default()
        };
        stale.allowed.insert(SensitivityCategory::Banking);
        assert!(allowed_categories(&stale).is_empty());
        assert_eq!(risk(&stale), None);
        // Any ticked category needs the confirmation, not only Google.
        let mut social = ConnectForm {
            domains: "linkedin.com".into(),
            ..Default::default()
        };
        social.allowed.insert(SensitivityCategory::Social);
        let r = risk(&social).unwrap();
        assert_eq!(r.allowed, [SensitivityCategory::Social]);
        assert!(r.signout.is_empty());
    }

    #[test]
    fn s018_r09_connect_sends_allow_sensitive_only_for_ticked_categories() {
        let picker = picker(&sources());
        let mut form = ConnectForm {
            source: Some(0),
            domains: "google.com, gumroad.com".into(),
            ..Default::default()
        };
        // Unticked: connects without allowSensitive (Google cookies are skipped).
        let query = connect_query("s1", &form, &picker).unwrap();
        assert_eq!(query.allow_sensitive, None);
        assert!(query.sensitive_allowance().unwrap().is_empty());
        form.allowed.insert(SensitivityCategory::Google);
        assert_eq!(
            connect_query("s1", &form, &picker),
            Err(Blocker::NotConfirmed)
        );
        form.confirmed = true;
        let query = connect_query("s1", &form, &picker).unwrap();
        assert_eq!(
            query.allow_sensitive,
            Some(AllowSensitive::Categories(vec!["google".into()]))
        );
        assert!(query.validate().is_ok());
        let mut all = ConnectForm {
            source: Some(0),
            all_domains: true,
            confirmed: true,
            ..Default::default()
        };
        assert_eq!(
            connect_query("s1", &all, &picker).unwrap().allow_sensitive,
            None
        );
        all.allowed
            .extend([SensitivityCategory::Banking, SensitivityCategory::Social]);
        assert_eq!(
            connect_query("s1", &all, &picker).unwrap().allow_sensitive,
            Some(AllowSensitive::Categories(vec![
                "social".into(),
                "banking".into()
            ]))
        );
    }

    #[test]
    fn s018_r09_category_texts_and_import_summary_are_translated() {
        for category in SensitivityCategory::ALL {
            for locale in [Locale::Es, Locale::En] {
                assert!(!category_label(locale, category).is_empty());
                assert!(!category_warning(locale, category).is_empty());
            }
        }
        assert_eq!(
            category_label(Locale::Es, SensitivityCategory::Social),
            "Redes sociales"
        );
        assert_eq!(
            category_label(Locale::En, SensitivityCategory::Banking),
            "Banks"
        );
        let plain = json!({"imported": 2, "skipped": {}, "sensitiveSkipped": {}});
        assert_eq!(import_summary(Locale::Es, &plain), "Conectado: 2 cookies.");
        let skipped = json!({"imported": 1, "skipped": {"sensitive": 3, "deviceBound": 2},
                              "sensitiveSkipped": {"google": 2, "social": 1}});
        assert_eq!(
            import_summary(Locale::Es, &skipped),
            "Conectado: 1 cookie. Omitidas por ser sitios sensibles: Google 2, Redes sociales 1. \
             Omitidas por estar ligadas al dispositivo (Cloudflare): 2."
        );
        assert_eq!(
            import_summary(Locale::En, &skipped),
            "Connected: 1 cookie. Left out as sensitive sites: Google 2, Social networks 1. \
             Left out as device-bound (Cloudflare): 2."
        );
    }

    #[test]
    fn s018_t3_connect_needs_source_domains_and_confirmed_risk() {
        let picker = picker(&sources());
        let mut form = ConnectForm::default();
        assert_eq!(connect_query("s1", &form, &picker), Err(Blocker::NoSource));
        form.source = Some(2);
        assert_eq!(connect_query("s1", &form, &picker), Err(Blocker::NoDomains));
        form.domains = "gumroad.com, bad_".into();
        assert_eq!(
            connect_query("s1", &form, &picker),
            Err(Blocker::InvalidDomain("bad_".into()))
        );
        form.domains = "gumroad.com, google.com".into();
        form.allowed.insert(SensitivityCategory::Google);
        assert_eq!(
            connect_query("s1", &form, &picker),
            Err(Blocker::NotConfirmed)
        );
        form.confirmed = true;
        let query = connect_query("s1", &form, &picker).expect("ready");
        assert_eq!(query.action, CookiesAction::Import);
        assert_eq!(query.space.as_deref(), Some("s1"));
        assert_eq!(
            query.domains,
            Some(vec!["gumroad.com".into(), "google.com".into()])
        );
        assert_eq!(query.all_domains, None);
        assert_eq!(query.include_session, Some(true));
        assert_eq!(query.lease, None);
        assert_eq!(
            query.from.as_ref().unwrap().profile.as_deref(),
            Some("Profile 1")
        );
        assert!(query.validate().is_ok());
        // The default option omits `from`.
        form.source = Some(0);
        assert_eq!(connect_query("s1", &form, &picker).unwrap().from, None);
        // All domains: confirmation required, domains ignored.
        let mut all = ConnectForm {
            source: Some(0),
            all_domains: true,
            include_session: false,
            ..Default::default()
        };
        assert_eq!(
            connect_query("s1", &all, &picker),
            Err(Blocker::NotConfirmed)
        );
        all.confirmed = true;
        let query = connect_query("s1", &all, &picker).unwrap();
        assert_eq!(query.all_domains, Some(true));
        assert_eq!(query.domains, None);
        assert_eq!(query.include_session, Some(false));
        assert!(query.validate().is_ok());
        // A source index out of range (sources changed) is no source.
        let stale = ConnectForm {
            source: Some(9),
            domains: "a.com".into(),
            ..Default::default()
        };
        assert_eq!(connect_query("s1", &stale, &picker), Err(Blocker::NoSource));
        let too_many: Vec<String> = (0..=MAX_COOKIE_DOMAINS)
            .map(|i| format!("d{i}.com"))
            .collect();
        let many = ConnectForm {
            source: Some(0),
            domains: too_many.join(","),
            ..Default::default()
        };
        assert_eq!(
            connect_query("s1", &many, &picker),
            Err(Blocker::TooManyDomains)
        );
    }

    #[test]
    fn s018_blocker_texts_are_translated() {
        assert_eq!(
            Blocker::NoDomains.text(Locale::Es),
            "Escribe al menos un dominio o marca «Todos los dominios»."
        );
        assert_eq!(
            Blocker::InvalidDomain("x".into()).text(Locale::En),
            "Invalid domain: x"
        );
        assert_eq!(
            Blocker::TooManyDomains.text(Locale::En),
            format!("At most {MAX_COOKIE_DOMAINS} domains.")
        );
        assert_eq!(
            Blocker::NotConfirmed.text(Locale::Es),
            "Confirma el aviso para conectar."
        );
    }

    #[test]
    fn s018_disconnect_and_default_queries_are_valid_wire_requests() {
        let clear = disconnect_query("s1", "id-1");
        assert_eq!(clear.action, CookiesAction::Clear);
        assert_eq!(clear.session.as_deref(), Some("id-1"));
        assert_eq!(clear.space.as_deref(), Some("s1"));
        assert!(clear.validate().is_ok());
        let reset = set_default_query(None);
        assert_eq!(reset.reset, Some(true));
        assert!(reset.validate().is_ok());
        let picker = picker(&sources());
        let set = set_default_query(Some(&picker.options[1]));
        assert_eq!(
            set.from.as_ref().unwrap().profile.as_deref(),
            Some("Default")
        );
        assert!(set.validate().is_ok());
        // The "default" option has no `from`: choosing it saves its concrete profile.
        let set = set_default_query(Some(&picker.options[0]));
        assert_eq!(
            set.from,
            Some(ImportSource {
                browser: Some(BrowserKind::Chrome),
                profile: Some("Profile 1".into()),
                user_data_dir: None
            })
        );
        assert!(action_query(CookiesAction::Sources).validate().is_ok());
    }

    #[test]
    fn s018_errors_are_human_and_never_suggest_bypassing_the_lease() {
        let e = |code: &str| CommandError::new(code, "detail");
        assert_eq!(
            error_text(Locale::Es, &e("COOKIE_KEYRING_UNAVAILABLE")),
            "No se pudo leer la clave del llavero del sistema. Desbloquéalo y vuelve a intentarlo."
        );
        assert_eq!(
            error_text(Locale::En, &e("COOKIE_SOURCE_NOT_FOUND")),
            "That browser or its data folder was not found."
        );
        assert_eq!(
            error_text(Locale::En, &e("COOKIE_PROFILE_NOT_FOUND")),
            "That profile was not found."
        );
        assert_eq!(
            error_text(Locale::En, &e("COOKIE_SESSION_LIMIT")),
            "This space already has the maximum number of sessions; disconnect one first."
        );
        assert_eq!(
            error_text(Locale::En, &e("LEASE_BUSY")),
            "An agent holds this space's lease; the session cannot be changed from the window."
        );
        assert_eq!(
            error_text(Locale::Es, &e("ENGINE_UNAVAILABLE")),
            "Navegador no disponible."
        );
        assert_eq!(
            error_text(Locale::En, &e("SOMETHING")),
            "Could not complete: detail"
        );
    }

    #[test]
    fn s018_t2_chip_hidden_one_or_many_with_profile_names() {
        let picker = picker(&sources());
        assert_eq!(chip(Locale::Es, &[], &picker), None);
        let one = session(
            "a",
            Some(BrowserKind::Chrome),
            "Profile 1",
            Some(vec!["gumroad.com", "google.com"]),
            12,
        );
        let chip_one = chip(Locale::Es, std::slice::from_ref(&one), &picker).unwrap();
        assert_eq!(chip_one.label, "Chrome · Personal");
        assert_eq!(
            chip_one.tooltip,
            "Sesiones importadas en este espacio:\nChrome · Personal — gumroad.com, google.com — 12 cookies"
        );
        // Unknown display name: the directory.
        let other = session("b", Some(BrowserKind::Chromium), "Default", None, 1);
        let dir = session("c", None, "Default", Some(vec!["app.localhost"]), 3);
        let many = chip(Locale::En, &[one, other, dir], &picker).unwrap();
        assert_eq!(many.label, "3 sessions");
        assert_eq!(
            many.tooltip,
            "Sessions imported into this space:\nChrome · Personal — gumroad.com, google.com — 12 cookies\n\
             Chromium · Default — all domains — 1 cookie\nud · Default — app.localhost — 3 cookies"
        );
    }

    #[test]
    fn s018_session_rows_and_clock() {
        let picker = picker(&sources());
        let one = session(
            "a",
            Some(BrowserKind::Chrome),
            "Default",
            Some(vec!["gumroad.com"]),
            2,
        );
        assert_eq!(clock(1_764_333_060_000, 0), "12:31");
        assert_eq!(clock(1_764_333_060_000, 3_600), "13:31");
        assert_eq!(clock(1_764_333_060_000, -13 * 3_600), "23:31");
        assert_eq!(
            session_row(Locale::Es, &one, &picker, 0),
            "Chrome · Trabajo — gumroad.com — 2 cookies — 12:31"
        );
        // Works over the protocol registry too.
        let mut registry = CookieSessions::default();
        registry.upsert(one.clone()).unwrap();
        assert_eq!(
            session_domains(Locale::Es, &registry.sessions()[0]),
            "gumroad.com"
        );
    }

    #[test]
    fn s018_via_texts() {
        assert_eq!(via_text(Locale::Es, SourceVia::Auto), "automático");
        assert_eq!(via_text(Locale::En, SourceVia::Flag), "--cookie-source");
        assert_eq!(via_text(Locale::En, SourceVia::Env), "NAUTAZ_COOKIE_SOURCE");
        assert_eq!(
            via_text(Locale::Es, SourceVia::Config),
            "guardado en Ajustes"
        );
    }
}
