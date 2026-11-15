//! Tiny, dependency-free i18n for the Nautaz frame (never for page content).
//!
//! Every string is an arm of an exhaustive `match` per locale: adding a `Key`
//! without translating it in both `es` and `en` fails to compile.
//! The names `Nautaz` and `Browser` are not keys on purpose. The English
//! tagline is a product decision: the brand manual v2.1 only defines the
//! English descriptor.

/// UI language of the Nautaz frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Locale {
    Es,
    En,
}

impl Locale {
    pub const ALL: [Locale; 2] = [Locale::Es, Locale::En];

    /// Short code shown in the language selector and stored in settings.
    pub fn code(self) -> &'static str {
        match self {
            Locale::Es => "es",
            Locale::En => "en",
        }
    }

    /// Maps a POSIX/BCP 47 locale (`es_ES.UTF-8`, `en-US`, `es@euro`) to a
    /// supported UI language. Unknown or unsupported languages are `None`.
    pub fn from_tag(tag: &str) -> Option<Locale> {
        let language = tag
            .split(['_', '-', '.', '@'])
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        match language.as_str() {
            "es" => Some(Locale::Es),
            "en" => Some(Locale::En),
            _ => None,
        }
    }
}

/// System UI language from the environment, read through `get`.
///
/// Order: the first non-empty of `LC_ALL`, `LC_MESSAGES`, `LANG`; if none is
/// set, the first entry of `LANGUAGE`. `es*` is Spanish, `en*` English and
/// anything else (including `C`/`POSIX`) Spanish. Windows and macOS rarely set
/// these variables, so they fall back to Spanish unless one is present.
pub fn system_locale(get: impl Fn(&str) -> Option<String>) -> Locale {
    let non_empty = |name: &str| get(name).filter(|value| !value.trim().is_empty());
    let tag = non_empty("LC_ALL")
        .or_else(|| non_empty("LC_MESSAGES"))
        .or_else(|| non_empty("LANG"))
        .or_else(|| {
            non_empty("LANGUAGE").and_then(|list| {
                list.split(':')
                    .map(str::trim)
                    .find(|entry| !entry.is_empty())
                    .map(str::to_owned)
            })
        });
    tag.as_deref()
        .and_then(Locale::from_tag)
        .unwrap_or(Locale::Es)
}

/// Every translatable frame string. `{n}` is replaced by [`tr_n`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Tagline,
    Descriptor,
    Workspaces,
    ActiveSpacesOne,
    ActiveSpacesMany,
    SpaceTitle,
    EmptyTitle,
    EmptyBody,
    NoFrame,
    NoUrl,
    Scale,
    AgentCursor,
    PhaseCreated,
    PhaseLoading,
    PhaseLoaded,
    PhaseFailed,
    PhaseCrashed,
    PhaseClosing,
    PhaseClosed,
    ThemeSystem,
    ThemeLight,
    ThemeDark,
    ThemeTooltip,
    ThemeForced,
    ThemeForcedTooltip,
    LanguageTooltip,
    LanguageSpanish,
    LanguageEnglish,
    LanguageSystemShort,
    LanguageSystemSpanish,
    LanguageSystemEnglish,
    MaximizeTooltip,
    RestoreGrid,
    RestoreTooltip,
    OtherSpaces,
    NoOtherSpaces,
    SwitchTooltip,
    Maximized,
    BackgroundRunning,
    Recording,
    MemoryNotAvailable,
    MemoryShared,
    MemoryStale,
    MemoryScope,
    MemorySharedWith,
    MemoryMetricPss,
    MemoryMetricRss,
    MemoryMetricMixed,
    MemoryMeasuredAgo,
    MemoryStaleNote,
    MemoryLastMeasured,
    MemoryReasonNotMeasured,
    MemoryReasonUnsupported,
    MemoryReasonNoProcess,
    AppMemory,
    AppMemoryNotAvailable,
    AppMemoryTooltip,
    AppMemoryUnattributed,
    MemoryTypeBrowser,
    MemoryTypeRenderer,
    MemoryTypeGpu,
    MemoryTypeUtility,
    MemoryTypeZygote,
    MemoryTypeOther,
    MonitorMenuTitle,
    MonitorCursor,
    MonitorCursorShort,
    MonitorPrimary,
    MonitorPrimaryChoice,
    MonitorTooltip,
    MonitorOverride,
    MonitorMissing,
}

impl Key {
    pub const ALL: [Key; 72] = [
        Key::Tagline,
        Key::Descriptor,
        Key::Workspaces,
        Key::ActiveSpacesOne,
        Key::ActiveSpacesMany,
        Key::SpaceTitle,
        Key::EmptyTitle,
        Key::EmptyBody,
        Key::NoFrame,
        Key::NoUrl,
        Key::Scale,
        Key::AgentCursor,
        Key::PhaseCreated,
        Key::PhaseLoading,
        Key::PhaseLoaded,
        Key::PhaseFailed,
        Key::PhaseCrashed,
        Key::PhaseClosing,
        Key::PhaseClosed,
        Key::ThemeSystem,
        Key::ThemeLight,
        Key::ThemeDark,
        Key::ThemeTooltip,
        Key::ThemeForced,
        Key::ThemeForcedTooltip,
        Key::LanguageTooltip,
        Key::LanguageSpanish,
        Key::LanguageEnglish,
        Key::LanguageSystemShort,
        Key::LanguageSystemSpanish,
        Key::LanguageSystemEnglish,
        Key::MaximizeTooltip,
        Key::RestoreGrid,
        Key::RestoreTooltip,
        Key::OtherSpaces,
        Key::NoOtherSpaces,
        Key::SwitchTooltip,
        Key::Maximized,
        Key::BackgroundRunning,
        Key::Recording,
        Key::MemoryNotAvailable,
        Key::MemoryShared,
        Key::MemoryStale,
        Key::MemoryScope,
        Key::MemorySharedWith,
        Key::MemoryMetricPss,
        Key::MemoryMetricRss,
        Key::MemoryMetricMixed,
        Key::MemoryMeasuredAgo,
        Key::MemoryStaleNote,
        Key::MemoryLastMeasured,
        Key::MemoryReasonNotMeasured,
        Key::MemoryReasonUnsupported,
        Key::MemoryReasonNoProcess,
        Key::AppMemory,
        Key::AppMemoryNotAvailable,
        Key::AppMemoryTooltip,
        Key::AppMemoryUnattributed,
        Key::MemoryTypeBrowser,
        Key::MemoryTypeRenderer,
        Key::MemoryTypeGpu,
        Key::MemoryTypeUtility,
        Key::MemoryTypeZygote,
        Key::MemoryTypeOther,
        Key::MonitorMenuTitle,
        Key::MonitorCursor,
        Key::MonitorCursorShort,
        Key::MonitorPrimary,
        Key::MonitorPrimaryChoice,
        Key::MonitorTooltip,
        Key::MonitorOverride,
        Key::MonitorMissing,
    ];
}

pub fn tr(locale: Locale, key: Key) -> &'static str {
    match locale {
        Locale::Es => es(key),
        Locale::En => en(key),
    }
}

/// Translation with `{n}` substituted (`{next}` is replaced by the caller).
pub fn tr_n(locale: Locale, key: Key, n: impl std::fmt::Display) -> String {
    tr(locale, key).replace("{n}", &n.to_string())
}

/// Plural-aware "N active spaces".
pub fn active_spaces(locale: Locale, count: usize) -> String {
    let key = if count == 1 {
        Key::ActiveSpacesOne
    } else {
        Key::ActiveSpacesMany
    };
    tr_n(locale, key, count)
}

fn es(key: Key) -> &'static str {
    match key {
        Key::Tagline => "Navega con propósito",
        Key::Descriptor => "El navegador que tus agentes pueden controlar",
        Key::Workspaces => "Espacios de trabajo",
        Key::ActiveSpacesOne => "{n} espacio activo",
        Key::ActiveSpacesMany => "{n} espacios activos",
        Key::SpaceTitle => "Espacio {n}",
        Key::EmptyTitle => "El siguiente movimiento es de tu agente.",
        Key::EmptyBody => "Crea un espacio mediante el protocolo JSONL para observar su página.",
        Key::NoFrame => "Sin frame todavía",
        Key::NoUrl => "Sin URL",
        Key::Scale => "escala {n} %",
        Key::AgentCursor => "Agente",
        Key::PhaseCreated => "Creado",
        Key::PhaseLoading => "Cargando",
        Key::PhaseLoaded => "Carga completa",
        Key::PhaseFailed => "Error",
        Key::PhaseCrashed => "Renderer caído",
        Key::PhaseClosing => "Cerrando",
        Key::PhaseClosed => "Cerrado",
        Key::ThemeSystem => "Sistema",
        Key::ThemeLight => "Claro",
        Key::ThemeDark => "Oscuro",
        Key::ThemeTooltip => "Tema: {n}. Clic para cambiar a {next}.",
        Key::ThemeForced => "Forzado",
        Key::ThemeForcedTooltip => {
            "Tema: {n}. Forzado por NAUTAZ_THEME; el control está bloqueado."
        }
        Key::LanguageTooltip => "Idioma de la interfaz",
        Key::LanguageSpanish => "Español",
        Key::LanguageEnglish => "Inglés",
        Key::LanguageSystemShort => "Auto",
        Key::LanguageSystemSpanish => "Sistema (español)",
        Key::LanguageSystemEnglish => "Sistema (inglés)",
        Key::MaximizeTooltip => {
            "Maximizar el espacio {n} (o doble clic en su cabecera). Los demás siguen funcionando."
        }
        Key::RestoreGrid => "Restaurar mosaico",
        Key::RestoreTooltip => "Volver al mosaico (Esc o doble clic en la cabecera)",
        Key::OtherSpaces => "Otros espacios",
        Key::NoOtherSpaces => "No hay otros espacios",
        Key::SwitchTooltip => "Maximizar el espacio {n} en su lugar",
        Key::Maximized => "Maximizado",
        Key::BackgroundRunning => "{n} en segundo plano, sin pausa",
        Key::Recording => "Grabando",
        Key::MemoryNotAvailable => "RAM no disponible",
        Key::MemoryShared => "RAM proceso {n}",
        Key::MemoryStale => "{n} · desactualizada",
        Key::MemoryScope => {
            "Alcance: procesos de este espacio (página principal e iframes de otro origen). No es el heap de JavaScript."
        }
        Key::MemorySharedWith => {
            "Proceso compartido con {n} espacio(s) más: la cifra es la RAM de todo el proceso y el total no la suma dos veces."
        }
        Key::MemoryMetricPss => {
            "Métrica: PSS (las páginas compartidas se reparten entre procesos)."
        }
        Key::MemoryMetricRss => "Métrica: RSS (las páginas compartidas cuentan en cada proceso).",
        Key::MemoryMetricMixed => "Métrica: PSS y RSS mezcladas.",
        Key::MemoryMeasuredAgo => "Medida hace {n} s.",
        Key::MemoryStaleNote => "Dato desactualizado: el muestreo no se ha renovado.",
        Key::MemoryLastMeasured => "Última medición hace {n} s:",
        Key::MemoryReasonNotMeasured => "Aún sin medir.",
        Key::MemoryReasonUnsupported => "Esta plataforma no mide la memoria.",
        Key::MemoryReasonNoProcess => {
            "Ningún proceso medido aloja este espacio (renderer terminado o aún sin crear)."
        }
        Key::AppMemory => "RAM total {n}",
        Key::AppMemoryNotAvailable => "RAM total no disponible",
        Key::AppMemoryTooltip => {
            "Todos los procesos de Nautaz medidos una vez cada uno: navegador, GPU, red/utilidades y renderers (procesos: {n})."
        }
        Key::AppMemoryUnattributed => "Renderers sin espacio (reserva de Chromium): {n}.",
        Key::MemoryTypeBrowser => "navegador",
        Key::MemoryTypeRenderer => "renderer",
        Key::MemoryTypeGpu => "GPU",
        Key::MemoryTypeUtility => "utilidad",
        Key::MemoryTypeZygote => "zygote",
        Key::MemoryTypeOther => "otro",
        Key::MonitorMenuTitle => "Abrir en monitor",
        Key::MonitorCursor => "Donde está el cursor",
        Key::MonitorCursorShort => "Cursor",
        Key::MonitorPrimary => "principal",
        Key::MonitorPrimaryChoice => "Monitor principal",
        Key::MonitorTooltip => {
            "Abrir en monitor: {n}. Se guarda para el próximo arranque; elegir un monitor también mueve la ventana ahora."
        }
        Key::MonitorOverride => {
            "Este arranque lo fija {n}; tu elección se aplica cuando no se use."
        }
        Key::MonitorMissing => "{n} (no conectado)",
    }
}

fn en(key: Key) -> &'static str {
    match key {
        Key::Tagline => "Navigate with purpose",
        Key::Descriptor => "The browser your agents can control",
        Key::Workspaces => "Workspaces",
        Key::ActiveSpacesOne => "{n} active space",
        Key::ActiveSpacesMany => "{n} active spaces",
        Key::SpaceTitle => "Space {n}",
        Key::EmptyTitle => "The next move is your agent's.",
        Key::EmptyBody => "Create a space through the JSONL protocol to observe its page.",
        Key::NoFrame => "No frame yet",
        Key::NoUrl => "No URL",
        Key::Scale => "scale {n} %",
        Key::AgentCursor => "Agent",
        Key::PhaseCreated => "Created",
        Key::PhaseLoading => "Loading",
        Key::PhaseLoaded => "Loaded",
        Key::PhaseFailed => "Error",
        Key::PhaseCrashed => "Renderer crashed",
        Key::PhaseClosing => "Closing",
        Key::PhaseClosed => "Closed",
        Key::ThemeSystem => "System",
        Key::ThemeLight => "Light",
        Key::ThemeDark => "Dark",
        Key::ThemeTooltip => "Theme: {n}. Click to switch to {next}.",
        Key::ThemeForced => "Forced",
        Key::ThemeForcedTooltip => "Theme: {n}. Forced by NAUTAZ_THEME; the control is locked.",
        Key::LanguageTooltip => "Interface language",
        Key::LanguageSpanish => "Spanish",
        Key::LanguageEnglish => "English",
        Key::LanguageSystemShort => "Auto",
        Key::LanguageSystemSpanish => "System (Spanish)",
        Key::LanguageSystemEnglish => "System (English)",
        Key::MaximizeTooltip => {
            "Maximize space {n} (or double-click its header). The others keep running."
        }
        Key::RestoreGrid => "Restore grid",
        Key::RestoreTooltip => "Back to the grid (Esc or double-click the header)",
        Key::OtherSpaces => "Other spaces",
        Key::NoOtherSpaces => "No other spaces",
        Key::SwitchTooltip => "Maximize space {n} instead",
        Key::Maximized => "Maximized",
        Key::BackgroundRunning => "{n} in the background, not paused",
        Key::Recording => "Recording",
        Key::MemoryNotAvailable => "RAM not available",
        Key::MemoryShared => "Process RAM {n}",
        Key::MemoryStale => "{n} · stale",
        Key::MemoryScope => {
            "Scope: the processes of this space (main page and cross-origin iframes). Not the JavaScript heap."
        }
        Key::MemorySharedWith => {
            "Process shared with {n} other space(s): the figure is the whole process RAM and the total does not count it twice."
        }
        Key::MemoryMetricPss => "Metric: PSS (shared pages are split between processes).",
        Key::MemoryMetricRss => "Metric: RSS (shared pages count in every process).",
        Key::MemoryMetricMixed => "Metric: mixed PSS and RSS.",
        Key::MemoryMeasuredAgo => "Measured {n} s ago.",
        Key::MemoryStaleNote => "Stale: sampling has not been refreshed.",
        Key::MemoryLastMeasured => "Last measured {n} s ago:",
        Key::MemoryReasonNotMeasured => "Not measured yet.",
        Key::MemoryReasonUnsupported => "This platform does not measure memory.",
        Key::MemoryReasonNoProcess => {
            "No measured process hosts this space (renderer gone or not created yet)."
        }
        Key::AppMemory => "Total RAM {n}",
        Key::AppMemoryNotAvailable => "Total RAM not available",
        Key::AppMemoryTooltip => {
            "Every Nautaz process measured once: browser, GPU, network/utility and renderers (processes: {n})."
        }
        Key::AppMemoryUnattributed => "Renderers without a space (Chromium spare): {n}.",
        Key::MemoryTypeBrowser => "browser",
        Key::MemoryTypeRenderer => "renderer",
        Key::MemoryTypeGpu => "GPU",
        Key::MemoryTypeUtility => "utility",
        Key::MemoryTypeZygote => "zygote",
        Key::MemoryTypeOther => "other",
        Key::MonitorMenuTitle => "Open on monitor",
        Key::MonitorCursor => "Where the cursor is",
        Key::MonitorCursorShort => "Cursor",
        Key::MonitorPrimary => "primary",
        Key::MonitorPrimaryChoice => "Primary monitor",
        Key::MonitorTooltip => {
            "Open on monitor: {n}. Saved for the next launch; choosing a monitor also moves the window now."
        }
        Key::MonitorOverride => {
            "This launch is set by {n}; your choice applies when it is not used."
        }
        Key::MonitorMissing => "{n} (not connected)",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        move |name| map.get(name).cloned()
    }

    #[test]
    fn lc_all_wins_over_lc_messages_and_lang() {
        let get = env(&[
            ("LC_ALL", "en_US.UTF-8"),
            ("LC_MESSAGES", "es_ES.UTF-8"),
            ("LANG", "es_ES.UTF-8"),
        ]);
        assert_eq!(system_locale(get), Locale::En);
    }

    #[test]
    fn lc_messages_wins_over_lang() {
        let get = env(&[("LC_MESSAGES", "en_GB.UTF-8"), ("LANG", "es_MX.UTF-8")]);
        assert_eq!(system_locale(get), Locale::En);
    }

    #[test]
    fn empty_variables_are_skipped() {
        let get = env(&[
            ("LC_ALL", ""),
            ("LC_MESSAGES", " "),
            ("LANG", "en_US.UTF-8"),
        ]);
        assert_eq!(system_locale(get), Locale::En);
    }

    #[test]
    fn language_first_entry_is_the_last_fallback() {
        assert_eq!(system_locale(env(&[("LANGUAGE", "en_US:es")])), Locale::En);
        assert_eq!(system_locale(env(&[("LANGUAGE", ":es:en")])), Locale::Es);
        // LANG is preferred over LANGUAGE.
        let get = env(&[("LANG", "es_ES.UTF-8"), ("LANGUAGE", "en")]);
        assert_eq!(system_locale(get), Locale::Es);
    }

    #[test]
    fn unsupported_or_missing_languages_fall_back_to_spanish() {
        assert_eq!(system_locale(env(&[("LANG", "fr_FR.UTF-8")])), Locale::Es);
        assert_eq!(system_locale(env(&[("LC_ALL", "C")])), Locale::Es);
        assert_eq!(system_locale(env(&[("LANG", "POSIX")])), Locale::Es);
        assert_eq!(system_locale(env(&[])), Locale::Es);
    }

    #[test]
    fn tags_parse_posix_and_bcp47_forms() {
        assert_eq!(Locale::from_tag("es"), Some(Locale::Es));
        assert_eq!(Locale::from_tag("es_ES.UTF-8@euro"), Some(Locale::Es));
        assert_eq!(Locale::from_tag("EN-us"), Some(Locale::En));
        assert_eq!(Locale::from_tag("en.UTF-8"), Some(Locale::En));
        assert_eq!(Locale::from_tag("est"), None);
        assert_eq!(Locale::from_tag("eng"), None);
        assert_eq!(Locale::from_tag(""), None);
    }

    #[test]
    fn every_key_renders_non_empty_in_both_locales() {
        for locale in Locale::ALL {
            for key in Key::ALL {
                assert!(
                    !tr(locale, key).trim().is_empty(),
                    "{key:?} is empty in {locale:?}"
                );
            }
        }
    }

    #[test]
    fn placeholders_match_across_locales() {
        for key in Key::ALL {
            for placeholder in ["{n}", "{next}"] {
                assert_eq!(
                    tr(Locale::Es, key).contains(placeholder),
                    tr(Locale::En, key).contains(placeholder),
                    "{key:?} placeholder {placeholder} differs"
                );
            }
        }
    }

    #[test]
    fn active_spaces_is_plural_aware() {
        assert_eq!(active_spaces(Locale::Es, 1), "1 espacio activo");
        assert_eq!(active_spaces(Locale::Es, 2), "2 espacios activos");
        assert_eq!(active_spaces(Locale::En, 0), "0 active spaces");
        assert_eq!(active_spaces(Locale::En, 1), "1 active space");
    }
}
