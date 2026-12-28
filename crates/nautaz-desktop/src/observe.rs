//! Spec 012: what each observation panel and list row says, built only from real data.
//!
//! Pure functions (tested): title fallback, local filter, unique agent count, viewport
//! kind and the technical footer. Titles, URLs and owners are untrusted page/agent data:
//! they are only ever rendered as text.

use crate::i18n::{Key, Locale, tr, tr_n};
use nautaz_protocol::{Phase, SecurityIssue, UrlSecurity};

/// First 8 characters of a space ID (the full ID stays in details and "Copy ID").
pub fn short_id(id: &str) -> &str {
    id.get(..8).unwrap_or(id)
}

/// Host of an absolute URL (`https://user@host:8080/p` -> `host:8080`), if any.
pub fn host(url: &str) -> Option<&str> {
    let (_, rest) = url.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = authority.rsplit('@').next().unwrap_or("");
    (!host.is_empty()).then_some(host)
}

/// Panel title: page title, else the URL host, else "Espacio <short id>".
pub fn display_title(title: &str, url: &str, id: &str, locale: Locale) -> String {
    let title = title.trim();
    if !title.is_empty() {
        return title.to_owned();
    }
    match host(url) {
        Some(host) => host.to_owned(),
        None => tr_n(locale, Key::SpaceTitle, short_id(id)),
    }
}

/// Local list filter: every whitespace-separated term must appear (case-insensitive) in
/// at least one field. An empty query matches everything.
pub fn matches_filter(query: &str, fields: &[&str]) -> bool {
    let fields: Vec<String> = fields.iter().map(|f| f.to_lowercase()).collect();
    query
        .split_whitespace()
        .map(str::to_lowercase)
        .all(|term| fields.iter().any(|f| f.contains(&term)))
}

/// Agents counted by unique identity (lease owners), never by number of spaces.
pub fn unique_agents<'a>(owners: impl IntoIterator<Item = Option<&'a str>>) -> usize {
    let set: std::collections::BTreeSet<&str> = owners
        .into_iter()
        .flatten()
        .map(str::trim)
        .filter(|o| !o.is_empty())
        .collect();
    set.len()
}

/// How a viewport is labelled (spec §9): only real emulation is "mobile emulation".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewportKind {
    Desktop,
    MobileViewport,
    MobileEmulation,
}

pub fn viewport_kind(viewport: (u32, u32), user_agent: bool, touch: bool) -> ViewportKind {
    if user_agent && touch {
        ViewportKind::MobileEmulation
    } else if viewport.1 > viewport.0 {
        ViewportKind::MobileViewport
    } else {
        ViewportKind::Desktop
    }
}

/// Label of the page state (spec §7.3). A browser without a requested URL has no page,
/// whatever CEF says about `about:blank`.
pub fn page_state_key(phase: &Phase, url_empty: bool) -> Key {
    match phase {
        Phase::Created | Phase::Loaded if url_empty => Key::PageNoPage,
        Phase::Created => Key::PhaseCreated,
        Phase::Loading => Key::PhaseLoading,
        Phase::Loaded => Key::PhaseLoaded,
        Phase::Failed => Key::PhaseFailed,
        Phase::Crashed => Key::PhaseCrashed,
        Phase::Closing => Key::PhaseClosing,
        Phase::Closed => Key::PhaseClosed,
    }
}

/// Technical footer: `248 MB · 1280 × 800 · Vista 45 %`. `memory` is `None` when the panel
/// is too narrow (it stays in the tooltip and the menu); the scale is omitted while there
/// is no frame to scale.
pub fn footer_text(
    locale: Locale,
    engine: Option<&str>,
    memory: Option<&str>,
    viewport: (u32, u32),
    percent: Option<u32>,
) -> String {
    let mut parts = Vec::with_capacity(4);
    parts.extend(engine.map(str::to_owned));
    if let Some(memory) = memory {
        parts.push(memory.to_owned());
    }
    parts.push(format!("{} × {}", viewport.0, viewport.1));
    if let Some(percent) = percent {
        parts.push(tr_n(locale, Key::ViewScale, percent));
    }
    parts.join(" · ")
}

/// Spec 056: an engine by the name people know it.
pub fn engine_name(engine: nautaz_protocol::EngineName) -> &'static str {
    use nautaz_protocol::EngineName;
    match engine {
        EngineName::Chromium => "Chromium",
        EngineName::Firefox => "Firefox",
        EngineName::Webkit => "WebKit",
        EngineName::Servo => "Servo",
        EngineName::Test => "Test",
    }
}

/// What the panel of a space says instead of showing its page live; `None` when it does.
pub fn still_text(locale: Locale, engine: &str, live: bool, has_frame: bool) -> Option<String> {
    let key = match (live, has_frame) {
        (true, _) => return None,
        (false, true) => Key::EngineStill,
        (false, false) => Key::EngineNoPicture,
    };
    Some(tr_n(locale, key, engine))
}

/// Icon drawn before the URL (brand tokens only; see `panel::paint_security`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecurityIcon {
    /// Closed padlock.
    Lock,
    /// Warning triangle.
    Warning,
    /// Open padlock, with the "No seguro" label.
    Unlocked,
    /// This machine.
    Local,
    /// Information mark: no network connection.
    Neutral,
}

/// Icon, tooltip/accessible text and optional visible label for the URL row. `None` when
/// the security state is unknown: then only the URL is shown (spec §7.1).
pub fn security_badge(security: UrlSecurity) -> Option<(SecurityIcon, Key, Option<Key>)> {
    Some(match security {
        UrlSecurity::Secure => (SecurityIcon::Lock, Key::SecuritySecure, None),
        UrlSecurity::Warning(SecurityIssue::Certificate) => {
            (SecurityIcon::Warning, Key::SecurityCertificate, None)
        }
        UrlSecurity::Warning(SecurityIssue::MixedContent) => {
            (SecurityIcon::Warning, Key::SecurityMixed, None)
        }
        UrlSecurity::Warning(SecurityIssue::NotSecure) => {
            (SecurityIcon::Warning, Key::SecurityNotSecureHttps, None)
        }
        UrlSecurity::Insecure => (
            SecurityIcon::Unlocked,
            Key::SecurityInsecureTooltip,
            Some(Key::SecurityInsecure),
        ),
        UrlSecurity::Local => (SecurityIcon::Local, Key::SecurityLocal, None),
        UrlSecurity::Neutral => (SecurityIcon::Neutral, Key::SecurityNeutral, None),
        UrlSecurity::Unknown => return None,
    })
}

/// Spec 012 §14 reduced motion: `NAUTAZ_REDUCED_MOTION=1|0` wins; otherwise GNOME's
/// `enable-animations` (`gsettings` output `false`) turns UI animations off.
pub fn reduced_motion(env: Option<&str>, gnome_animations: Option<&str>) -> bool {
    match env.map(str::trim) {
        Some("1") | Some("true") => return true,
        Some("0") | Some("false") => return false,
        _ => {}
    }
    gnome_animations.map(str::trim) == Some("false")
}

/// Accessible/tooltip name of a panel or row: title, state and short ID.
pub fn accessible_name(title: &str, state: Key, id: &str, locale: Locale) -> String {
    format!("{title} · {} · {}", tr(locale, state), short_id(id))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "7f2e8268-aaaa-bbbb-cccc-000000000000";

    #[test]
    fn a_panel_that_is_not_live_names_its_engine() {
        for locale in [Locale::Es, Locale::En] {
            for has_frame in [true, false] {
                let text = still_text(locale, "Firefox", false, has_frame).unwrap();
                assert!(text.contains("Firefox") && !text.contains('{'), "{text}");
            }
            assert_eq!(still_text(locale, "Chromium", true, true), None);
        }
    }

    #[test]
    fn spec012_reduced_motion_follows_env_then_gnome() {
        assert!(reduced_motion(Some("1"), Some("true")));
        assert!(!reduced_motion(Some("0"), Some("false")));
        assert!(reduced_motion(None, Some("false\n")));
        assert!(!reduced_motion(None, Some("true")));
        assert!(!reduced_motion(None, None));
        assert!(reduced_motion(Some(""), Some("false")));
    }

    #[test]
    fn spec012_title_falls_back_to_host_then_short_id() {
        assert_eq!(
            display_title("MDN Web Docs", "https://x.org", ID, Locale::Es),
            "MDN Web Docs"
        );
        assert_eq!(
            display_title(
                "  ",
                "https://user:pw@rust-lang.org:8443/learn?q=1",
                ID,
                Locale::Es
            ),
            "rust-lang.org:8443"
        );
        assert_eq!(display_title("", "", ID, Locale::Es), "Espacio 7f2e8268");
        assert_eq!(
            display_title("", "about:blank", ID, Locale::En),
            "Space 7f2e8268"
        );
        assert_eq!(host("file:///tmp/a.html"), None);
        assert_eq!(short_id("abc"), "abc");
    }

    #[test]
    fn spec012_filter_matches_all_terms_case_insensitive() {
        let fields = ["Rust Programming", "https://rust-lang.org", ID, "agent-02"];
        assert!(matches_filter("", &fields));
        assert!(matches_filter("rust", &fields));
        assert!(matches_filter("RUST lang", &fields));
        assert!(matches_filter("7F2E", &fields));
        assert!(matches_filter("agent-02", &fields));
        assert!(!matches_filter("rust mdn", &fields));
    }

    #[test]
    fn spec012_agents_are_unique_lease_owners_not_spaces() {
        assert_eq!(unique_agents([None, None]), 0);
        assert_eq!(unique_agents([Some("a"), Some("a"), None, Some("b")]), 2);
        assert_eq!(unique_agents([Some(" "), Some("a ")]), 1);
    }

    #[test]
    fn spec012_mobile_label_needs_real_emulation() {
        assert_eq!(
            viewport_kind((1280, 800), false, false),
            ViewportKind::Desktop
        );
        assert_eq!(
            viewport_kind((390, 844), false, false),
            ViewportKind::MobileViewport
        );
        assert_eq!(
            viewport_kind((390, 844), false, true),
            ViewportKind::MobileViewport
        );
        assert_eq!(
            viewport_kind((390, 844), true, true),
            ViewportKind::MobileEmulation
        );
    }

    #[test]
    fn spec012_page_state_distinguishes_no_page() {
        assert_eq!(page_state_key(&Phase::Loaded, true), Key::PageNoPage);
        assert_eq!(page_state_key(&Phase::Created, true), Key::PageNoPage);
        assert_eq!(page_state_key(&Phase::Loaded, false), Key::PhaseLoaded);
        assert_eq!(page_state_key(&Phase::Failed, true), Key::PhaseFailed);
        assert_eq!(page_state_key(&Phase::Crashed, false), Key::PhaseCrashed);
    }

    #[test]
    fn spec012_security_badge_never_shows_a_lock_without_facts() {
        assert_eq!(security_badge(UrlSecurity::Unknown), None);
        assert_eq!(
            security_badge(UrlSecurity::Secure).map(|b| b.0),
            Some(SecurityIcon::Lock)
        );
        for issue in [
            SecurityIssue::Certificate,
            SecurityIssue::MixedContent,
            SecurityIssue::NotSecure,
        ] {
            let (icon, tip, label) = security_badge(UrlSecurity::Warning(issue)).unwrap();
            assert_eq!(icon, SecurityIcon::Warning);
            assert_eq!(label, None);
            assert!(!tr(Locale::Es, tip).is_empty());
        }
        let (icon, _, label) = security_badge(UrlSecurity::Insecure).unwrap();
        assert_eq!(icon, SecurityIcon::Unlocked);
        assert_eq!(label.map(|k| tr(Locale::Es, k)), Some("No seguro"));
        assert_eq!(label.map(|k| tr(Locale::En, k)), Some("Not secure"));
        assert_eq!(
            security_badge(UrlSecurity::Local).map(|b| b.0),
            Some(SecurityIcon::Local)
        );
        assert_eq!(
            security_badge(UrlSecurity::Neutral).map(|b| b.0),
            Some(SecurityIcon::Neutral)
        );
        // End to end with the protocol mapping: a bare https:// prefix is not "secure".
        let none = nautaz_protocol::url_security("https://x.org/", None);
        assert_eq!(security_badge(none), None);
    }

    #[test]
    fn spec012_footer_keeps_viewport_and_scale_and_drops_memory_when_narrow() {
        assert_eq!(
            footer_text(Locale::Es, None, Some("248 MB"), (1280, 800), Some(45)),
            "248 MB · 1280 × 800 · Vista 45 %"
        );
        assert_eq!(
            footer_text(Locale::En, None, None, (390, 844), Some(62)),
            "390 × 844 · View 62 %"
        );
        assert_eq!(
            footer_text(
                Locale::Es,
                None,
                Some("RAM no disponible"),
                (1280, 800),
                None
            ),
            "RAM no disponible · 1280 × 800"
        );
    }
}
