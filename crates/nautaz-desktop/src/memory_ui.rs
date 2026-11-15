//! Spec 011: memory labels of the tiles, the maximized view and the signature bar.
//!
//! Texts are built from the engine's views (`SpaceMemoryView`/`AppMemoryView`) so the UI
//! shows exactly what `status`/`memory` report: process scope, metric, age, and "not
//! available" instead of `0` when nothing was measured.

use crate::i18n::{Key, Locale, tr, tr_n};
use crate::{FAMILY_SEMIBOLD, family, fill};
use eframe::egui::{self, FontFamily, RichText};
use nautaz_protocol::{
    AppMemoryView, MemoryMetric, MemoryProcessKind, MemoryScope, SpaceMemoryView,
};
use nautaz_theme as theme;

const MB: f64 = 1_000_000.0;
const GB: f64 = 1_000_000_000.0;

/// Decimal units (1 MB = 10^6 bytes) with the locale's decimal separator.
pub fn format_bytes(locale: Locale, bytes: u64) -> String {
    let value = bytes as f64;
    let text = if value >= GB {
        format!("{:.1} GB", value / GB)
    } else if value >= 10.0 * MB {
        format!("{:.0} MB", value / MB)
    } else {
        format!("{:.1} MB", value / MB)
    };
    match locale {
        Locale::Es => text.replace('.', ","),
        Locale::En => text,
    }
}

/// Short tile label: `182 MB`, `RAM proceso 182 MB`, `… · desactualizada`, or
/// `RAM no disponible`.
pub fn space_label(locale: Locale, view: &SpaceMemoryView) -> String {
    let Some(bytes) = view.bytes.filter(|_| view.available) else {
        return tr(locale, Key::MemoryNotAvailable).to_string();
    };
    let amount = format_bytes(locale, bytes);
    let label = if view.scope == Some(MemoryScope::SharedProcess) {
        tr_n(locale, Key::MemoryShared, amount)
    } else {
        amount
    };
    if view.stale == Some(true) {
        tr_n(locale, Key::MemoryStale, label)
    } else {
        label
    }
}

fn kind_name(locale: Locale, kind: MemoryProcessKind) -> &'static str {
    tr(
        locale,
        match kind {
            MemoryProcessKind::Browser => Key::MemoryTypeBrowser,
            MemoryProcessKind::Renderer => Key::MemoryTypeRenderer,
            MemoryProcessKind::Gpu => Key::MemoryTypeGpu,
            MemoryProcessKind::Utility => Key::MemoryTypeUtility,
            MemoryProcessKind::Zygote => Key::MemoryTypeZygote,
            MemoryProcessKind::Other => Key::MemoryTypeOther,
        },
    )
}

fn metric_line(locale: Locale, metric: Option<MemoryMetric>) -> Option<&'static str> {
    Some(tr(
        locale,
        match metric? {
            MemoryMetric::Pss => Key::MemoryMetricPss,
            MemoryMetric::Rss => Key::MemoryMetricRss,
            MemoryMetric::Mixed => Key::MemoryMetricMixed,
        },
    ))
}

fn seconds(ms: u64) -> String {
    format!("{}", ms / 1000)
}

/// Details: scope, sharing, processes, metric and measurement age.
pub fn space_tooltip(locale: Locale, view: &SpaceMemoryView) -> String {
    let mut lines = Vec::new();
    if !view.available {
        lines.push(
            tr(
                locale,
                match view.reason {
                    Some(nautaz_protocol::MEMORY_UNSUPPORTED) => Key::MemoryReasonUnsupported,
                    Some(nautaz_protocol::MEMORY_NO_PROCESS) => Key::MemoryReasonNoProcess,
                    _ => Key::MemoryReasonNotMeasured,
                },
            )
            .to_string(),
        );
        if let (Some(bytes), Some(at)) = (view.last_bytes, view.last_measured_at) {
            let age = nautaz_protocol::unix_time_ms().saturating_sub(at);
            lines.push(format!(
                "{} {}",
                tr_n(locale, Key::MemoryLastMeasured, seconds(age)),
                format_bytes(locale, bytes)
            ));
        }
        return lines.join("\n");
    }
    lines.push(tr(locale, Key::MemoryScope).to_string());
    let processes = view.processes.as_deref().unwrap_or_default();
    let shared: std::collections::BTreeSet<&String> =
        processes.iter().flat_map(|p| &p.shared_with).collect();
    if !shared.is_empty() {
        lines.push(tr_n(locale, Key::MemorySharedWith, shared.len()));
    }
    for process in processes {
        lines.push(format!(
            "{} {} · {}",
            kind_name(locale, process.kind),
            process.pid,
            format_bytes(locale, process.bytes)
        ));
    }
    lines.extend(metric_line(locale, view.metric).map(str::to_string));
    if let Some(age) = view.age_ms {
        lines.push(tr_n(locale, Key::MemoryMeasuredAgo, seconds(age)));
    }
    if view.stale == Some(true) {
        lines.push(tr(locale, Key::MemoryStaleNote).to_string());
    }
    lines.join("\n")
}

/// Signature bar: `RAM total 1,2 GB`.
pub fn app_label(locale: Locale, view: &AppMemoryView) -> String {
    match view.bytes.filter(|_| view.available) {
        Some(bytes) => {
            let label = tr_n(locale, Key::AppMemory, format_bytes(locale, bytes));
            if view.stale == Some(true) {
                tr_n(locale, Key::MemoryStale, label)
            } else {
                label
            }
        }
        None => tr(locale, Key::AppMemoryNotAvailable).to_string(),
    }
}

pub fn app_tooltip(locale: Locale, view: &AppMemoryView) -> String {
    if !view.available {
        return tr(
            locale,
            if view.reason == Some(nautaz_protocol::MEMORY_UNSUPPORTED) {
                Key::MemoryReasonUnsupported
            } else {
                Key::MemoryReasonNotMeasured
            },
        )
        .to_string();
    }
    let mut lines = vec![tr_n(
        locale,
        Key::AppMemoryTooltip,
        view.process_count.unwrap_or(0),
    )];
    for (kind, bytes) in view.by_type.iter().flatten() {
        lines.push(format!(
            "{} · {}",
            kind_name(locale, *kind),
            format_bytes(locale, *bytes)
        ));
    }
    if let Some(bytes) = view.unattributed_renderer_bytes.filter(|b| *b > 0) {
        lines.push(tr_n(
            locale,
            Key::AppMemoryUnattributed,
            format_bytes(locale, bytes),
        ));
    }
    lines.extend(metric_line(locale, view.metric).map(str::to_string));
    if let Some(age) = view.age_ms {
        lines.push(tr_n(locale, Key::MemoryMeasuredAgo, seconds(age)));
    }
    if view.stale == Some(true) {
        lines.push(tr(locale, Key::MemoryStaleNote).to_string());
    }
    lines.join("\n")
}

/// Compact monospace label with the details as tooltip (tile headers).
pub fn badge(ui: &mut egui::Ui, label: &str, tooltip: &str, palette: &theme::Theme) {
    ui.add(
        egui::Label::new(
            RichText::new(label)
                .size(12.0)
                .family(FontFamily::Monospace)
                .color(fill(palette.text_muted)),
        )
        .sense(egui::Sense::hover()),
    )
    .on_hover_text(tooltip);
}

/// App total on the Abisal signature bar.
pub fn bar_badge(ui: &mut egui::Ui, label: &str, tooltip: &str) {
    ui.add(
        egui::Label::new(
            RichText::new(label)
                .size(13.0)
                .family(family(FAMILY_SEMIBOLD))
                .color(fill(theme::SIGNATURE_BAR.text)),
        )
        .sense(egui::Sense::hover()),
    )
    .on_hover_text(tooltip);
}

#[cfg(test)]
mod tests {
    use super::*;
    use nautaz_protocol::{AppMemory, SpaceMemory, SpaceProcess};

    fn measured(scope: MemoryScope, shared_with: Vec<String>) -> SpaceMemory {
        SpaceMemory::Measured {
            bytes: 182_400_000,
            metric: MemoryMetric::Pss,
            scope,
            processes: vec![SpaceProcess {
                pid: 4242,
                kind: MemoryProcessKind::Renderer,
                renderer_id: Some(7),
                bytes: 182_400_000,
                metric: MemoryMetric::Pss,
                frames: 1,
                shared_with,
            }],
            measured_at_ms: 1_000,
        }
    }

    #[test]
    fn m011_bytes_use_decimal_units_and_locale_separator() {
        assert_eq!(format_bytes(Locale::En, 182_400_000), "182 MB");
        assert_eq!(format_bytes(Locale::Es, 1_234_000_000), "1,2 GB");
        assert_eq!(format_bytes(Locale::En, 1_234_000_000), "1.2 GB");
        assert_eq!(format_bytes(Locale::Es, 2_500_000), "2,5 MB");
        assert_eq!(format_bytes(Locale::En, 0), "0.0 MB");
    }

    #[test]
    fn m011_tile_label_marks_shared_stale_and_unavailable() {
        let exclusive = measured(MemoryScope::Process, vec![]).view(2_000);
        assert_eq!(space_label(Locale::Es, &exclusive), "182 MB");
        let shared = measured(MemoryScope::SharedProcess, vec!["b".into()]).view(2_000);
        assert_eq!(space_label(Locale::Es, &shared), "RAM proceso 182 MB");
        assert_eq!(space_label(Locale::En, &shared), "Process RAM 182 MB");
        let stale = measured(MemoryScope::Process, vec![]).view(60_000);
        assert_eq!(space_label(Locale::En, &stale), "182 MB · stale");
        let none = SpaceMemory::default().view(1);
        assert_eq!(space_label(Locale::Es, &none), "RAM no disponible");
        assert!(!space_label(Locale::Es, &none).contains('0'));
    }

    #[test]
    fn m011_tooltip_explains_scope_processes_metric_and_age() {
        let shared = measured(MemoryScope::SharedProcess, vec!["b".into()]).view(3_000);
        let text = space_tooltip(Locale::En, &shared);
        assert!(text.contains("Not the JavaScript heap"), "{text}");
        assert!(text.contains("shared with 1 other space"), "{text}");
        assert!(text.contains("renderer 4242 · 182 MB"), "{text}");
        assert!(text.contains("PSS"), "{text}");
        assert!(text.contains("Measured 2 s ago."), "{text}");
        let unsupported = SpaceMemory::unsupported().view(1);
        assert_eq!(
            space_tooltip(Locale::Es, &unsupported),
            "Esta plataforma no mide la memoria."
        );
    }

    #[test]
    fn m011_app_label_and_tooltip() {
        assert_eq!(
            app_label(Locale::Es, &AppMemory::default().view(1)),
            "RAM total no disponible"
        );
        let (_, app) = nautaz_protocol::attribute_memory(
            &[],
            &nautaz_protocol::MemorySample {
                measured_at_ms: 1_000,
                processes: vec![nautaz_protocol::ProcessMemory {
                    pid: 1,
                    kind: MemoryProcessKind::Browser,
                    subtype: None,
                    renderer_id: None,
                    bytes: 1_234_000_000,
                    metric: MemoryMetric::Pss,
                }],
            },
            &Default::default(),
        );
        let view = app.view(1_500);
        assert_eq!(app_label(Locale::En, &view), "Total RAM 1.2 GB");
        let tooltip = app_tooltip(Locale::Es, &view);
        assert!(tooltip.contains("(procesos: 1)"), "{tooltip}");
        assert!(tooltip.contains("navegador · 1,2 GB"), "{tooltip}");
    }
}
