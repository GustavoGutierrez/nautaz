//! Spec 013: "Abrir en monitor" selector of the signature bar (labels are pure
//! and tested; the widget reuses the bar styles).
use crate::i18n::{Key, Locale, tr, tr_n};
use crate::monitor::{Launch, MonitorInfo, MonitorPref, Source};

/// Menu entry of one detected monitor: `HDMI-1-0 · 1200×1920 · principal`.
pub fn option_label(locale: Locale, monitor: &MonitorInfo) -> String {
    let mut label = format!("{} · {}×{}", monitor.name, monitor.width, monitor.height);
    if monitor.primary {
        label.push_str(" · ");
        label.push_str(tr(locale, Key::MonitorPrimary));
    }
    label
}

/// Name of the saved choice; a saved monitor that is not connected says so.
pub fn pref_name(locale: Locale, pref: &MonitorPref, monitors: &[MonitorInfo]) -> String {
    match pref {
        MonitorPref::Cursor => tr(locale, Key::MonitorCursor).to_owned(),
        MonitorPref::Primary => tr(locale, Key::MonitorPrimaryChoice).to_owned(),
        MonitorPref::Named(name) => match monitors.iter().find(|m| m.name == *name) {
            Some(monitor) => option_label(locale, monitor),
            None => tr_n(locale, Key::MonitorMissing, name),
        },
    }
}

/// Compact text of the bar button.
pub fn short_label(locale: Locale, pref: &MonitorPref) -> String {
    match pref {
        MonitorPref::Cursor => tr(locale, Key::MonitorCursorShort).to_owned(),
        MonitorPref::Primary => tr(locale, Key::MonitorPrimary).to_owned(),
        MonitorPref::Named(name) => name.clone(),
    }
}

pub fn tooltip(locale: Locale, launch: &Launch) -> String {
    let mut text = tr_n(
        locale,
        Key::MonitorTooltip,
        pref_name(locale, &launch.saved, &launch.monitors),
    );
    let by = match launch.source {
        Source::Flag => Some(crate::monitor::FLAG),
        Source::Env => Some(crate::monitor::ENV),
        Source::Saved | Source::Default => None,
    };
    if let Some(by) = by {
        text.push(' ');
        text.push_str(&tr_n(locale, Key::MonitorOverride, by));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::monitor::Backend;

    fn monitors() -> Vec<MonitorInfo> {
        vec![
            MonitorInfo {
                name: "DP-1".into(),
                x: 1920,
                y: 638,
                width: 1920,
                height: 1080,
                primary: true,
            },
            MonitorInfo {
                name: "HDMI-1-0".into(),
                x: 3840,
                y: 0,
                width: 1200,
                height: 1920,
                primary: false,
            },
        ]
    }

    #[test]
    fn spec013_labels_show_name_resolution_and_primary_mark() {
        let list = monitors();
        assert_eq!(
            option_label(Locale::Es, &list[0]),
            "DP-1 · 1920×1080 · principal"
        );
        assert_eq!(
            option_label(Locale::En, &list[0]),
            "DP-1 · 1920×1080 · primary"
        );
        assert_eq!(option_label(Locale::En, &list[1]), "HDMI-1-0 · 1200×1920");
        assert_eq!(
            pref_name(Locale::Es, &MonitorPref::Cursor, &list),
            "Donde está el cursor"
        );
        assert_eq!(
            pref_name(Locale::En, &MonitorPref::Named("HDMI-2".into()), &list),
            "HDMI-2 (not connected)"
        );
        assert_eq!(short_label(Locale::En, &MonitorPref::Cursor), "Cursor");
        assert_eq!(
            short_label(Locale::Es, &MonitorPref::Named("DP-1".into())),
            "DP-1"
        );
    }

    #[test]
    fn spec013_tooltip_says_next_launch_and_names_an_override() {
        let saved = Launch::new(
            Backend::X11,
            Ok(monitors()),
            MonitorPref::Named("DP-1".into()),
            Source::Saved,
            MonitorPref::Named("DP-1".into()),
            1.0,
        );
        let text = tooltip(Locale::Es, &saved);
        assert!(
            text.contains("próximo arranque") && text.contains("DP-1"),
            "{text}"
        );
        assert!(!text.contains("--monitor"));
        let flag = Launch::new(
            Backend::X11,
            Ok(monitors()),
            MonitorPref::Named("HDMI-1-0".into()),
            Source::Flag,
            MonitorPref::Cursor,
            1.0,
        );
        let text = tooltip(Locale::En, &flag);
        assert!(
            text.contains("next launch") && text.contains("--monitor"),
            "{text}"
        );
    }
}
