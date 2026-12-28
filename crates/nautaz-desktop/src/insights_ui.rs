//! Spec 014: the inspector's SEO and Rendimiento tabs.
//!
//! Data come from the engine's own read-only commands, run only while the tab is on
//! screen for the inspected space: `meta` once per page (and on «Actualizar»), `metrics`
//! once per page and then every `PERF_REFRESH_MS` while visible (LCP/CLS settle after the
//! load). Never per frame. The inspector reads are not recorded in Actividad nor in an
//! evidence timeline (`Engine::execute_observe`). CrUX field data are asked only by the
//! person, only with `NAUTAZ_CRUX_API_KEY` set and a public URL, on a worker thread.
//! Every page string is untrusted and rendered as plain text.

use crate::i18n::{Key, Locale, tr, tr_n};
use crate::insights::{
    self, Attribution, FetchStamp, InsightRow, InsightsSummary, ObserveKind, PerfSummary, Phase,
    SeoSummary, Severity, fetch_due, format_vital, insights_due, phase_shares, savings_text,
    thresholds_hint,
};
use crate::inspector_model::{self as model, ConsoleLevel, InspectorTab};
use crate::shell::{Icon, SpaceView, elided, tool_button};
use crate::{FAMILY_BOLD, FAMILY_SEMIBOLD, Viewer, family, fill};
use eframe::egui::{self, Color32, FontFamily, FontId, RichText, Sense, Stroke, Ui, vec2};
use nautaz_protocol::{
    Command, CommandError, InsightsQuery, MetaQuery, Rating, Vital, VitalReading,
};
use nautaz_runtime::window::SharedSurface;
use nautaz_theme as theme;
use serde_json::Value;
use std::sync::mpsc;

/// Lab metrics are re-read at this cadence while the Rendimiento tab is visible.
pub const PERF_REFRESH_MS: u64 = 5_000;
const LABEL_WIDTH: f32 = 128.0;

/// One on-demand read: which page it read, when, how long the probe took, and the result.
#[derive(Debug, Clone)]
pub(crate) struct Fetched<T> {
    pub stamp: FetchStamp,
    pub took_ms: f64,
    pub result: Result<T, (String, String)>,
}

/// CrUX field data of the inspected page (asked by the person only).
#[derive(Debug, Default)]
pub(crate) enum FieldState {
    #[default]
    Idle,
    Pending {
        url: String,
        form_factor: &'static str,
        rx: mpsc::Receiver<Result<Value, CommandError>>,
    },
    Done {
        url: String,
        form_factor: &'static str,
        vitals: Vec<VitalReading>,
        period: Option<String>,
    },
    Failed {
        code: String,
        message: String,
    },
}

/// Copies of the inspected space's SEO and lab metrics (dropped with the selection).
#[derive(Debug, Default)]
pub(crate) struct InsightsData {
    pub space: Option<String>,
    pub seo: Option<Fetched<SeoSummary>>,
    pub perf: Option<Fetched<PerfSummary>>,
    /// Spec 051: findings and LCP/CLS/INP attribution, read after each `metrics` read.
    pub findings: Option<Fetched<InsightsSummary>>,
    pub field: FieldState,
    pub seo_refresh: bool,
    pub perf_refresh: bool,
    /// Automatic re-reads of the current page's metrics (bounded by `MAX_AUTO_READS`).
    pub perf_auto_reads: u32,
    /// Spec 016: a read is queued or running (its result arrives in a later frame).
    pub observing: bool,
}

fn rating_key(rating: Rating) -> Key {
    match rating {
        Rating::Good => Key::RatingGood,
        Rating::NeedsImprovement => Key::RatingNeedsImprovement,
        Rating::Poor => Key::RatingPoor,
    }
}

fn rating_level(rating: Rating) -> ConsoleLevel {
    match rating {
        Rating::Good => ConsoleLevel::Log,
        Rating::NeedsImprovement => ConsoleLevel::Warning,
        Rating::Poor => ConsoleLevel::Error,
    }
}

fn rating_color(rating: Option<Rating>, palette: &theme::Theme) -> Color32 {
    fill(match rating {
        Some(Rating::Good) => palette.action,
        Some(Rating::NeedsImprovement) => palette.warning,
        Some(Rating::Poor) => palette.danger,
        None => palette.text_muted,
    })
}

fn vital_name(vital: Vital) -> &'static str {
    match vital {
        Vital::Lcp => "LCP",
        Vital::Cls => "CLS",
        Vital::Inp => "INP",
        Vital::Fcp => "FCP",
        Vital::Ttfb => "TTFB",
    }
}

fn vital_key(vital: Vital) -> Key {
    match vital {
        Vital::Lcp => Key::VitalLcp,
        Vital::Cls => Key::VitalCls,
        Vital::Inp => Key::VitalInp,
        Vital::Fcp => Key::VitalFcp,
        Vital::Ttfb => Key::VitalTtfb,
    }
}

/// Localized reason of a missing metric (engine reasons are short English phrases).
fn reason_text(locale: Locale, reason: &str) -> String {
    match reason {
        "no interaction" => tr(locale, Key::ReasonNoInteraction).to_owned(),
        "not reported" => tr(locale, Key::ReasonNotReported).to_owned(),
        "no field data" => tr(locale, Key::ReasonNoFieldData).to_owned(),
        other => other.to_owned(),
    }
}

fn severity_level(severity: Severity) -> (ConsoleLevel, Key) {
    match severity {
        Severity::Error => (ConsoleLevel::Error, Key::LevelError),
        Severity::Warning => (ConsoleLevel::Warning, Key::LevelWarning),
        Severity::Info => (ConsoleLevel::Info, Key::LevelInfo),
    }
}

/// Form factor CrUX is asked for: the space's own kind of viewport.
fn form_factor(view: &SpaceView) -> &'static str {
    match view.kind {
        crate::observe::ViewportKind::Desktop => "DESKTOP",
        _ => "PHONE",
    }
}

impl Viewer {
    /// `ui.view` report of a tab: reads so far, last read and what it showed.
    pub(crate) fn insights_report(&self, seo: bool) -> Value {
        use serde_json::json;
        let fetches = if seo {
            self.view.inspector.seo_fetches
        } else {
            self.view.inspector.perf_fetches
        };
        let last = if seo {
            self.insights.seo.as_ref().map(|f| {
                let data = match &f.result {
                    Ok(s) => json!({
                        "title": s.title, "titleLength": s.title_len, "indexable": s.indexable,
                        "canonical": s.canonical, "lang": s.lang, "h1": s.h1_count,
                        "imagesWithoutAlt": s.images_without_alt, "jsonld": s.jsonld.len(),
                        "issues": s.issues.iter().map(|i| json!({"code": i.code, "severity": format!("{:?}", i.severity).to_lowercase()})).collect::<Vec<_>>(),
                    }),
                    Err((code, _)) => json!({"error": code}),
                };
                json!({"navigationId": f.stamp.navigation_id, "atMs": f.stamp.at_ms, "tookMs": f.took_ms, "data": data})
            })
        } else {
            self.insights.perf.as_ref().map(|f| {
                let data = match &f.result {
                    Ok(p) => json!({
                        "vitals": p.vitals,
                        "load": p.load,
                        "heapUsed": p.heap_used,
                        "resources": p.resources.as_ref().map(|r| json!({"total": r.total, "errors": r.errors})),
                    }),
                    Err((code, _)) => json!({"error": code}),
                };
                json!({"navigationId": f.stamp.navigation_id, "atMs": f.stamp.at_ms, "tookMs": f.took_ms, "data": data})
            })
        };
        // Spec 051: what the findings list and the attribution rows showed.
        let findings = self.insights.findings.as_ref().map(|f| match &f.result {
            Ok(s) => json!({
                "navigationId": f.stamp.navigation_id,
                "findings": s.findings.iter().map(|r| json!({
                    "rule": r.rule, "metric": r.metric, "element": r.element,
                    "savingsMs": r.savings_ms, "savingsBytes": r.savings_bytes,
                    "hint": crate::insights::hint_text(self.prefs.locale(), r),
                })).collect::<Vec<_>>(),
                "more": s.more,
                "attribution": s.attribution.iter().map(|a| json!({
                    "vital": vital_name(a.vital), "value": a.value.as_ref().ok(),
                    "reason": a.value.as_ref().err(), "element": a.element,
                    "phases": a.phases.len(), "dominant": a.dominant.map(|p| format!("{p:?}")),
                })).collect::<Vec<_>>(),
            }),
            Err((code, _)) => json!({"error": code}),
        });
        let field = match &self.insights.field {
            FieldState::Idle => json!("idle"),
            FieldState::Pending { .. } => json!("pending"),
            FieldState::Done { vitals, .. } => json!({"vitals": vitals}),
            FieldState::Failed { code, .. } => json!({"error": code}),
        };
        json!({"fetches": fetches, "last": last, "field": if seo { Value::Null } else { field },
               "insights": if seo { Value::Null } else { json!(findings) }})
    }

    /// Runs the visible tab's read when due (see [`fetch_due`]) and collects a CrUX answer.
    pub(crate) fn refresh_insights(&mut self, inspected: Option<&str>, surfaces: &[SharedSurface]) {
        if let FieldState::Pending {
            url,
            form_factor,
            rx,
        } = &self.insights.field
            && let Ok(answer) = rx.try_recv()
        {
            let (url, form_factor) = (url.clone(), *form_factor);
            self.insights.field = match answer {
                Ok(value) => FieldState::Done {
                    url,
                    form_factor,
                    vitals: nautaz_protocol::vitals_from_crux(&value),
                    period: period_text(&value),
                },
                Err(error) => FieldState::Failed {
                    code: error.code,
                    message: error.message,
                },
            };
        }
        let view = &self.view.inspector;
        let tab = view.tab;
        if !view.open
            || view.collapsed
            || !matches!(tab, InspectorTab::Seo | InspectorTab::Performance)
        {
            return;
        }
        if self.insights.space.as_deref() != inspected {
            self.insights = InsightsData {
                space: inspected.map(str::to_owned),
                ..Default::default()
            };
        }
        let Some(space) = inspected else { return };
        let Some((navigation_id, ready)) = surfaces.iter().find_map(|s| {
            let s = s.lock().unwrap();
            (s.state().id == space).then(|| {
                (
                    s.state().navigation_id,
                    s.state().phase == nautaz_protocol::Phase::Loaded,
                )
            })
        }) else {
            return;
        };
        if self.insights.observing {
            return;
        }
        let now = nautaz_protocol::unix_time_ms();
        let space = space.to_owned();
        if tab == InspectorTab::Seo {
            let last = self.insights.seo.as_ref().map(|f| f.stamp);
            let refresh = std::mem::take(&mut self.insights.seo_refresh);
            if fetch_due(last, navigation_id, ready, now, refresh, None, 0) {
                let command = Command::Meta(MetaQuery {
                    space: space.clone(),
                    ..Default::default()
                });
                let stamp = FetchStamp {
                    navigation_id,
                    at_ms: now,
                };
                self.observe(ObserveKind::Seo, space, command, stamp);
            }
        } else {
            let last = self.insights.perf.as_ref().map(|f| f.stamp);
            let refresh = std::mem::take(&mut self.insights.perf_refresh);
            let auto = self.insights.perf_auto_reads;
            if fetch_due(
                last,
                navigation_id,
                ready,
                now,
                refresh,
                Some(PERF_REFRESH_MS),
                auto,
            ) {
                let same_page = last.is_some_and(|l| l.navigation_id == navigation_id);
                self.insights.perf_auto_reads = if same_page && !refresh { auto + 1 } else { 0 };
                let command = Command::Metrics {
                    space: space.clone(),
                    scope: "all".into(),
                    limit: 1,
                    since: None,
                };
                let stamp = FetchStamp {
                    navigation_id,
                    at_ms: now,
                };
                self.observe(ObserveKind::Metrics, space, command, stamp);
            } else if let Some(stamp) = last
                && insights_due(last, self.insights.findings.as_ref().map(|f| f.stamp))
            {
                // Spec 051: the findings of the page just measured (same stamp).
                let command = Command::Insights(Box::new(InsightsQuery::for_space(&space)));
                self.observe(ObserveKind::Insights, space, command, stamp);
            }
        }
    }

    /// Queues a read-only engine command for the inspector (spec 016: a task; the result
    /// arrives in [`Viewer::finish_observe`]).
    fn observe(&mut self, kind: ObserveKind, space: String, command: Command, stamp: FetchStamp) {
        self.insights.observing = true;
        self.submit_ui(crate::commands::UiJob::Observe {
            kind,
            space,
            command,
            stamp,
        });
    }

    /// Stores a finished inspector read, unless the inspected space changed meanwhile.
    pub(crate) fn finish_observe(
        &mut self,
        kind: ObserveKind,
        space: &str,
        stamp: FetchStamp,
        took_ms: f64,
        result: Result<Value, CommandError>,
    ) {
        if self.insights.space.as_deref() != Some(space) {
            return;
        }
        self.insights.observing = false;
        let result = result.map_err(|e| (e.code, e.message));
        if kind == ObserveKind::Insights {
            self.insights.findings = Some(Fetched {
                stamp,
                took_ms,
                result: result.map(|v| insights::insights_summary(&v)),
            });
        } else if kind == ObserveKind::Seo {
            self.view.inspector.seo_fetches += 1;
            self.insights.seo = Some(Fetched {
                stamp,
                took_ms,
                result: result.map(|v| insights::seo_summary(&v)),
            });
        } else {
            self.view.inspector.perf_fetches += 1;
            self.insights.perf = Some(Fetched {
                stamp,
                took_ms,
                result: result.map(|v| insights::perf_summary(&v)),
            });
        }
    }

    /// Toolbar of both tabs: «Actualizar», the source label and the age of the data.
    fn insights_toolbar(&mut self, ui: &mut Ui, locale: Locale, palette: &theme::Theme, seo: bool) {
        let stamp = if seo {
            self.insights.seo.as_ref().map(|f| (f.stamp, f.took_ms))
        } else {
            self.insights.perf.as_ref().map(|f| (f.stamp, f.took_ms))
        };
        ui.horizontal(|ui| {
            ui.set_height(30.0);
            if tool_button(
                ui,
                Some(Icon::Refresh),
                tr(locale, Key::Refresh),
                false,
                true,
                tr(locale, Key::RefreshTooltip),
                palette,
                false,
            )
            .clicked()
            {
                if seo {
                    self.insights.seo_refresh = true;
                } else {
                    self.insights.perf_refresh = true;
                }
            }
            ui.add_space(4.0);
            badge(
                ui,
                tr(
                    locale,
                    if seo {
                        Key::SeoSourceBadge
                    } else {
                        Key::LabBadge
                    },
                ),
                palette,
            );
            if let Some((stamp, took)) = stamp {
                let age = nautaz_protocol::unix_time_ms().saturating_sub(stamp.at_ms) / 1000;
                ui.label(
                    RichText::new(format!(
                        "{} · #{} · {}",
                        tr_n(locale, Key::ReadAgo, age),
                        stamp.navigation_id,
                        model::format_duration(locale, took.round() as u64)
                    ))
                    .size(12.0)
                    .color(fill(palette.text_muted)),
                );
            }
        });
    }

    pub(crate) fn seo_tab(&mut self, ui: &mut Ui, locale: Locale, palette: &theme::Theme) {
        self.insights_toolbar(ui, locale, palette, true);
        let Some(fetched) = self.insights.seo.clone() else {
            muted(ui, tr(locale, Key::InsightsWaiting), palette);
            self.view.inspector.shown_rows = 0;
            return;
        };
        let summary = match fetched.result {
            Ok(summary) => summary,
            Err((code, message)) => {
                error_line(ui, &code, &message, palette);
                self.view.inspector.shown_rows = 0;
                return;
            }
        };
        self.view.inspector.shown_rows = summary.issues.len();
        egui::ScrollArea::vertical()
            .id_salt("seo")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let wide = ui.available_width() >= 760.0;
                if wide {
                    ui.columns(2, |columns| {
                        seo_overview(&mut columns[0], &summary, locale, palette);
                        seo_issues(&mut columns[1], &summary, locale, palette);
                    });
                } else {
                    seo_issues(ui, &summary, locale, palette);
                    ui.add_space(8.0);
                    seo_overview(ui, &summary, locale, palette);
                }
            });
    }

    pub(crate) fn performance_tab(
        &mut self,
        ui: &mut Ui,
        space: &SpaceView,
        locale: Locale,
        palette: &theme::Theme,
    ) {
        self.insights_toolbar(ui, locale, palette, false);
        let Some(fetched) = self.insights.perf.clone() else {
            muted(ui, tr(locale, Key::InsightsWaiting), palette);
            self.view.inspector.shown_rows = 0;
            return;
        };
        egui::ScrollArea::vertical()
            .id_salt("performance")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                match &fetched.result {
                    Ok(perf) => {
                        self.view.inspector.shown_rows = perf.vitals.len();
                        section(ui, tr(locale, Key::LabHeading), palette);
                        muted(ui, tr(locale, Key::LabNote), palette);
                        vital_cards(ui, &perf.vitals, locale, palette);
                        ui.add_space(8.0);
                        // Spec 051: causes (findings, then where the time goes) before the raw
                        // navigation numbers.
                        if let Some(findings) = &self.insights.findings {
                            match &findings.result {
                                Ok(summary) => {
                                    findings_section(ui, summary, locale, palette);
                                    ui.add_space(8.0);
                                    attribution_section(ui, summary, locale, palette);
                                }
                                Err((code, message)) => error_line(ui, code, message, palette),
                            }
                            ui.add_space(8.0);
                        }
                        perf_details(ui, perf, locale, palette);
                    }
                    Err((code, message)) => {
                        self.view.inspector.shown_rows = 0;
                        error_line(ui, code, message, palette);
                    }
                }
                ui.add_space(12.0);
                self.field_section(ui, space, locale, palette);
            });
    }

    /// CrUX: a button, never automatic; explains why it is unavailable.
    fn field_section(
        &mut self,
        ui: &mut Ui,
        space: &SpaceView,
        locale: Locale,
        palette: &theme::Theme,
    ) {
        section(ui, tr(locale, Key::FieldHeading), palette);
        let key_set =
            std::env::var_os(nautaz_runtime::crux::CRUX_API_KEY_ENV).is_some_and(|v| !v.is_empty());
        if !key_set {
            muted(ui, tr(locale, Key::FieldNoKey), palette);
            return;
        }
        let factor = form_factor(space);
        let request =
            nautaz_protocol::CruxRequest::new(Some(space.url.clone()), None, factor, vec![], false);
        let request = match request {
            Ok(request) => request,
            Err(error) => {
                let text = if error.code == "CRUX_INTERNAL_URL" {
                    tr(locale, Key::FieldInternal).to_owned()
                } else {
                    format!("{}: {}", error.code, error.message)
                };
                muted(ui, &text, palette);
                return;
            }
        };
        let pending = matches!(self.insights.field, FieldState::Pending { .. });
        let label = tr_n(locale, Key::FieldAsk, factor);
        if tool_button(
            ui,
            None,
            &label,
            false,
            !pending,
            tr(locale, Key::FieldAskTooltip),
            palette,
            false,
        )
        .clicked()
            && !pending
        {
            let (tx, rx) = mpsc::channel();
            std::thread::spawn(move || {
                let _ = tx.send(nautaz_runtime::crux::query_cached(&request));
            });
            self.insights.field = FieldState::Pending {
                url: space.url.clone(),
                form_factor: factor,
                rx,
            };
        }
        match &self.insights.field {
            FieldState::Idle => {}
            FieldState::Pending { .. } => muted(ui, tr(locale, Key::FieldPending), palette),
            FieldState::Done {
                url,
                form_factor,
                vitals,
                period,
            } => {
                let mut note = tr_n(locale, Key::FieldNote, form_factor);
                if let Some(period) = period {
                    note = format!("{note} · {period}");
                }
                if *url != space.url {
                    note = format!("{note} · {url}");
                }
                muted(ui, &note, palette);
                vital_cards(ui, vitals, locale, palette);
            }
            FieldState::Failed { code, message, .. } => error_line(ui, code, message, palette),
        }
    }
}

fn period_text(value: &Value) -> Option<String> {
    let period = &value["collectionPeriod"];
    let date = |d: &Value| {
        Some(format!(
            "{:04}-{:02}-{:02}",
            d["year"].as_u64()?,
            d["month"].as_u64()?,
            d["day"].as_u64()?
        ))
    };
    Some(format!(
        "{} – {}",
        date(&period["firstDate"])?,
        date(&period["lastDate"])?
    ))
}

fn muted(ui: &mut Ui, text: &str, palette: &theme::Theme) {
    ui.add(
        egui::Label::new(
            RichText::new(text)
                .size(12.0)
                .color(fill(palette.text_muted)),
        )
        .wrap(),
    );
}

fn error_line(ui: &mut Ui, code: &str, message: &str, palette: &theme::Theme) {
    ui.horizontal_wrapped(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
        crate::inspector::paint_level_pub(
            ui.painter(),
            rect.center(),
            ConsoleLevel::Error,
            fill(palette.danger),
        );
        ui.label(
            RichText::new(code)
                .size(12.0)
                .family(FontFamily::Monospace)
                .color(fill(palette.danger)),
        );
        ui.label(RichText::new(message).size(12.0).color(fill(palette.text)));
    });
}

fn section(ui: &mut Ui, text: &str, palette: &theme::Theme) {
    ui.add_space(4.0);
    ui.label(
        RichText::new(text)
            .size(13.0)
            .family(family(FAMILY_SEMIBOLD))
            .color(fill(palette.text)),
    );
}

fn badge(ui: &mut Ui, text: &str, palette: &theme::Theme) {
    let galley = ui.painter().layout_no_wrap(
        text.to_owned(),
        FontId::new(11.0, family(FAMILY_SEMIBOLD)),
        fill(palette.text),
    );
    let (rect, _) = ui.allocate_exact_size(galley.size() + vec2(12.0, 6.0), Sense::hover());
    ui.painter().rect(
        rect,
        egui::CornerRadius::same(theme::RADIUS_CONTROL),
        fill(palette.surface_muted),
        Stroke::new(1.0_f32, fill(palette.border)),
        egui::StrokeKind::Inside,
    );
    ui.painter()
        .galley(rect.min + vec2(6.0, 3.0), galley, fill(palette.text));
}

/// One `label: value` row (22 px); values are untrusted page text, elided with the full
/// text on hover.
fn field_row(ui: &mut Ui, label: &str, value: Option<&str>, missing: &str, palette: &theme::Theme) {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::hover());
    let painter = ui.painter_at(rect);
    let label_galley = elided(
        ui,
        label,
        FontId::new(12.0, family(crate::FAMILY_REGULAR)),
        fill(palette.text_muted),
        LABEL_WIDTH - 8.0,
    );
    painter.galley(
        egui::pos2(rect.left(), rect.center().y - label_galley.size().y / 2.0),
        label_galley,
        fill(palette.text_muted),
    );
    let width = (rect.width() - LABEL_WIDTH).max(40.0);
    let (text, color) = match value {
        Some(value) if !value.is_empty() => (value, fill(palette.text)),
        _ => (missing, fill(palette.text_muted)),
    };
    let galley = elided(
        ui,
        text,
        FontId::new(13.0, family(crate::FAMILY_REGULAR)),
        color,
        width,
    );
    painter.galley(
        egui::pos2(
            rect.left() + LABEL_WIDTH,
            rect.center().y - galley.size().y / 2.0,
        ),
        galley,
        color,
    );
    let name = format!("{label}: {text}");
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &name));
    if value.is_some_and(|v| !v.is_empty()) {
        response.on_hover_text(text);
    }
}

fn seo_overview(ui: &mut Ui, s: &SeoSummary, locale: Locale, palette: &theme::Theme) {
    let none = tr(locale, Key::NotAvailable);
    section(ui, tr(locale, Key::SeoSummary), palette);
    let with_len = |text: &Option<String>, len: Option<u64>| {
        text.as_ref().map(|t| {
            format!(
                "{t}  ·  {}",
                tr_n(locale, Key::CharsCount, len.unwrap_or(0))
            )
        })
    };
    field_row(
        ui,
        tr(locale, Key::SeoTitle),
        with_len(&s.title, s.title_len).as_deref(),
        tr(locale, Key::SeoMissingTitle),
        palette,
    );
    field_row(
        ui,
        tr(locale, Key::SeoDescription),
        with_len(&s.description, s.description_len).as_deref(),
        tr(locale, Key::SeoMissingDescription),
        palette,
    );
    field_row(
        ui,
        tr(locale, Key::SeoCanonical),
        s.canonical.as_deref(),
        tr(locale, Key::SeoMissingCanonical),
        palette,
    );
    let mut robots = if s.indexable {
        tr(locale, Key::SeoIndexable).to_owned()
    } else {
        tr(locale, Key::SeoNotIndexable).to_owned()
    };
    if !s.robots.is_empty() {
        robots = format!("{robots} · {}", s.robots.join(", "));
    }
    field_row(
        ui,
        tr(locale, Key::SeoIndexing),
        Some(&robots),
        none,
        palette,
    );
    field_row(
        ui,
        "X-Robots-Tag",
        s.x_robots_tag.as_deref(),
        tr(locale, Key::SeoNoHeader),
        palette,
    );
    field_row(
        ui,
        tr(locale, Key::SeoLanguage),
        s.lang.as_deref(),
        tr(locale, Key::SeoMissingLang),
        palette,
    );
    let hreflang = if s.hreflang_total == 0 {
        None
    } else if s.hreflang_missing_x_default {
        Some(format!(
            "{} · {}",
            tr_n(locale, Key::SeoAlternates, s.hreflang_total),
            tr(locale, Key::SeoNoXDefault)
        ))
    } else {
        Some(tr_n(locale, Key::SeoAlternates, s.hreflang_total))
    };
    field_row(
        ui,
        "hreflang",
        hreflang.as_deref(),
        tr(locale, Key::SeoNone),
        palette,
    );
    ui.add_space(6.0);
    section(ui, tr(locale, Key::SeoSocial), palette);
    if s.og.is_empty() && s.twitter.is_empty() {
        muted(ui, tr(locale, Key::SeoNoSocial), palette);
    }
    for (name, value) in s.og.iter().chain(s.twitter.iter()) {
        field_row(ui, name, Some(value), none, palette);
    }
    ui.add_space(6.0);
    section(ui, &tr_n(locale, Key::SeoJsonLd, s.jsonld.len()), palette);
    for (index, (types, ok)) in s.jsonld.iter().enumerate() {
        let value = match (types, ok) {
            (Some(types), true) => types.clone(),
            (Some(types), false) => format!("{types} · {}", tr(locale, Key::SeoInvalid)),
            (None, true) => tr(locale, Key::SeoNoType).to_owned(),
            (None, false) => tr(locale, Key::SeoInvalid).to_owned(),
        };
        field_row(ui, &format!("#{}", index + 1), Some(&value), none, palette);
    }
    ui.add_space(6.0);
    section(ui, &tr_n(locale, Key::SeoHeadings, s.h1_count), palette);
    for (level, text) in &s.outline {
        ui.horizontal(|ui| {
            ui.add_space(f32::from(level.saturating_sub(1)) * 12.0);
            ui.label(
                RichText::new(format!("H{level}"))
                    .size(11.0)
                    .family(FontFamily::Monospace)
                    .color(fill(palette.text_muted)),
            );
            let text = if text.is_empty() {
                tr(locale, Key::SeoEmptyHeading)
            } else {
                text
            };
            ui.add(
                egui::Label::new(RichText::new(text).size(12.0).color(fill(palette.text)))
                    .truncate(),
            );
        });
    }
    if s.outline_truncated {
        muted(ui, tr(locale, Key::SeoOutlineTruncated), palette);
    }
    ui.add_space(6.0);
    field_row(
        ui,
        tr(locale, Key::SeoImages),
        Some(
            &tr_n(locale, Key::SeoImagesValue, s.images)
                .replace("{next}", &s.images_without_alt.to_string()),
        ),
        none,
        palette,
    );
}

fn seo_issues(ui: &mut Ui, s: &SeoSummary, locale: Locale, palette: &theme::Theme) {
    section(ui, &tr_n(locale, Key::SeoIssues, s.issues.len()), palette);
    muted(ui, tr(locale, Key::SeoHeuristicNote), palette);
    if s.issues.is_empty() {
        muted(ui, tr(locale, Key::SeoNoIssues), palette);
    }
    for issue in &s.issues {
        let (level, key) = severity_level(issue.severity);
        let color = crate::inspector::level_color_pub(level, palette);
        ui.horizontal_wrapped(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(16.0, 18.0), Sense::hover());
            crate::inspector::paint_level_pub(ui.painter(), rect.center(), level, color);
            ui.label(
                RichText::new(tr(locale, key))
                    .size(12.0)
                    .family(family(FAMILY_SEMIBOLD))
                    .color(color),
            );
            ui.label(
                RichText::new(&issue.code)
                    .size(11.0)
                    .family(FontFamily::Monospace)
                    .color(fill(palette.text)),
            );
            ui.label(
                RichText::new(&issue.message)
                    .size(12.0)
                    .color(fill(palette.text_muted)),
            );
        });
    }
}

/// One card per vital: name, value, rating with icon and label, thresholds.
fn vital_cards(ui: &mut Ui, vitals: &[VitalReading], locale: Locale, palette: &theme::Theme) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
        for reading in vitals {
            let (rect, response) = ui.allocate_exact_size(vec2(168.0, 92.0), Sense::hover());
            let painter = ui.painter();
            painter.rect(
                rect,
                egui::CornerRadius::same(theme::RADIUS_CONTROL),
                fill(palette.surface),
                Stroke::new(1.0_f32, fill(palette.border)),
                egui::StrokeKind::Inside,
            );
            let color = rating_color(reading.rating, palette);
            // Rating stripe on the left edge (colour + icon + text carry the state).
            painter.rect_filled(
                egui::Rect::from_min_size(rect.min, vec2(3.0, rect.height()))
                    .shrink2(vec2(0.0, 6.0)),
                egui::CornerRadius::same(2),
                color,
            );
            let x = rect.left() + 12.0;
            let name = vital_name(reading.vital);
            painter.text(
                egui::pos2(x, rect.top() + 8.0),
                egui::Align2::LEFT_TOP,
                name,
                FontId::new(12.0, family(FAMILY_SEMIBOLD)),
                fill(palette.text),
            );
            painter.text(
                egui::pos2(rect.right() - 8.0, rect.top() + 9.0),
                egui::Align2::RIGHT_TOP,
                if reading.vital.is_core() {
                    tr(locale, Key::CoreVital)
                } else {
                    tr(locale, Key::Diagnostic)
                },
                FontId::new(10.0, family(crate::FAMILY_REGULAR)),
                fill(palette.text_muted),
            );
            let (value_text, rating_text) = match (reading.value, reading.rating) {
                (Some(value), Some(rating)) => (
                    format_vital(locale, reading.vital, value),
                    tr(locale, rating_key(rating)).to_owned(),
                ),
                (Some(value), None) => (format_vital(locale, reading.vital, value), String::new()),
                (None, _) => (
                    tr(locale, Key::NotAvailable).to_owned(),
                    reading
                        .reason
                        .as_deref()
                        .map(|r| reason_text(locale, r))
                        .unwrap_or_default(),
                ),
            };
            let big = reading.value.is_some();
            painter.text(
                egui::pos2(x, rect.top() + 26.0),
                egui::Align2::LEFT_TOP,
                &value_text,
                FontId::new(if big { 20.0 } else { 14.0 }, family(FAMILY_BOLD)),
                if big {
                    fill(palette.text)
                } else {
                    fill(palette.text_muted)
                },
            );
            match reading.rating {
                Some(Rating::Good) => crate::shell::paint_icon(
                    painter,
                    egui::pos2(x + 6.0, rect.top() + 62.0),
                    Icon::Check,
                    color,
                ),
                Some(rating) => crate::inspector::paint_level_pub(
                    painter,
                    egui::pos2(x + 6.0, rect.top() + 62.0),
                    rating_level(rating),
                    color,
                ),
                None => {}
            }
            let offset = if reading.rating.is_some() { 16.0 } else { 0.0 };
            painter.text(
                egui::pos2(x + offset, rect.top() + 55.0),
                egui::Align2::LEFT_TOP,
                &rating_text,
                FontId::new(12.0, family(FAMILY_SEMIBOLD)),
                color,
            );
            painter.text(
                egui::pos2(x, rect.top() + 74.0),
                egui::Align2::LEFT_TOP,
                thresholds_hint(locale, reading.vital),
                FontId::new(10.0, family(crate::FAMILY_REGULAR)),
                fill(palette.text_muted),
            );
            let name = format!(
                "{} ({}): {} {}",
                name,
                tr(locale, vital_key(reading.vital)),
                value_text,
                rating_text
            );
            response
                .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &name));
            response.on_hover_text(format!(
                "{}\n{}",
                tr(locale, vital_key(reading.vital)),
                tr(locale, Key::ThresholdsTooltip)
            ));
        }
    });
}

fn perf_details(ui: &mut Ui, perf: &PerfSummary, locale: Locale, palette: &theme::Theme) {
    let none = tr(locale, Key::NotAvailable);
    let ms = |v: Option<f64>| v.map(|v| model::format_duration(locale, v.round() as u64));
    section(ui, tr(locale, Key::PerfNavigation), palette);
    field_row(
        ui,
        "DOMContentLoaded",
        ms(perf.dom_content_loaded).as_deref(),
        none,
        palette,
    );
    field_row(ui, "load", ms(perf.load).as_deref(), none, palette);
    field_row(
        ui,
        tr(locale, Key::PerfNavigationType),
        perf.navigation_type.as_deref(),
        none,
        palette,
    );
    section(ui, tr(locale, Key::PerfHeap), palette);
    let heap = perf.heap_used.map(|used| match perf.heap_total {
        Some(total) => format!(
            "{} / {}",
            model::format_size(locale, used as i64),
            model::format_size(locale, total as i64)
        ),
        None => model::format_size(locale, used as i64),
    });
    field_row(
        ui,
        tr(locale, Key::PerfHeapUsed),
        heap.as_deref(),
        none,
        palette,
    );
    muted(ui, tr(locale, Key::PerfHeapNote), palette);
    section(ui, tr(locale, Key::PerfResources), palette);
    match &perf.resources {
        Some(r) => {
            let mut text = format!(
                "{} · {}",
                tr_n(locale, Key::PerfRequests, r.total),
                model::format_size(locale, r.bytes as i64)
            );
            if r.errors > 0 {
                text = format!("{text} · {}", tr_n(locale, Key::PerfErrors, r.errors));
            }
            if let Some(d) = r.duration_ms {
                text = format!(
                    "{text} · {}",
                    model::format_duration(locale, d.round() as u64)
                );
            }
            field_row(
                ui,
                tr(locale, Key::PerfResourcesTotal),
                Some(&text),
                none,
                palette,
            );
            muted(ui, tr(locale, Key::PerfResourcesNote), palette);
        }
        None => field_row(ui, tr(locale, Key::PerfResourcesTotal), None, none, palette),
    }
}

// ---------- spec 051: findings and attribution ----------

fn phase_label(locale: Locale, phase: Phase) -> &'static str {
    match phase {
        Phase::Ttfb => "TTFB",
        Phase::LoadDelay => tr(locale, Key::PhaseLoadDelay),
        Phase::LoadTime => tr(locale, Key::PhaseLoadTime),
        Phase::RenderDelay => tr(locale, Key::PhaseRenderDelay),
        Phase::InputDelay => tr(locale, Key::PhaseInputDelay),
        Phase::Processing => tr(locale, Key::PhaseProcessing),
        Phase::Presentation => tr(locale, Key::PhasePresentation),
    }
}

/// Phase colors: the dominant phase in the brand action color, the others in muted
/// tones (the label next to the bar names every phase, never color alone).
fn phase_color(dominant: bool, index: usize, palette: &theme::Theme) -> Color32 {
    if dominant {
        return fill(palette.action);
    }
    let muted = fill(palette.text_muted);
    let alpha = [150u8, 105, 70, 45][index % 4];
    Color32::from_rgba_unmultiplied(muted.r(), muted.g(), muted.b(), alpha)
}

fn rule_title(locale: Locale, rule: &str) -> Option<&'static str> {
    Some(tr(
        locale,
        match rule {
            "lcpBreakdown" => Key::RuleLcpBreakdown,
            "renderBlocking" => Key::RuleRenderBlocking,
            "documentLatency" => Key::RuleDocumentLatency,
            "imageDelivery" => Key::RuleImageDelivery,
            "clsCulprits" => Key::RuleClsCulprits,
            "longTaskAttribution" => Key::RuleLongTasks,
            "thirdParties" => Key::RuleThirdParties,
            "cacheHeaders" => Key::RuleCacheHeaders,
            _ => return None,
        },
    ))
}

fn metric_name(metric: &str) -> String {
    match metric {
        "lcp" | "cls" | "inp" | "fcp" | "ttfb" | "tbt" => metric.to_uppercase(),
        other => other.to_owned(),
    }
}

/// A line of monospace text (an element or an evidence summary), elided with the full
/// text on hover. Page strings are untrusted: plain text only.
fn mono_line(ui: &mut Ui, text: &str, color: Color32) {
    let width = ui.available_width().max(40.0);
    let galley = elided(
        ui,
        text,
        FontId::new(12.0, FontFamily::Monospace),
        color,
        width,
    );
    let (rect, response) = ui.allocate_exact_size(vec2(width, galley.size().y), Sense::hover());
    ui.painter().galley(rect.min, galley, color);
    response.on_hover_text(text);
}

fn attribution_section(
    ui: &mut Ui,
    summary: &InsightsSummary,
    locale: Locale,
    palette: &theme::Theme,
) {
    section(ui, tr(locale, Key::AttributionHeading), palette);
    for a in &summary.attribution {
        attribution_row(ui, a, locale, palette);
    }
}

fn attribution_row(ui: &mut Ui, a: &Attribution, locale: Locale, palette: &theme::Theme) {
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.set_min_height(20.0);
        ui.add_sized(
            vec2(44.0, 20.0),
            egui::Label::new(
                RichText::new(vital_name(a.vital))
                    .size(13.0)
                    .family(family(FAMILY_SEMIBOLD))
                    .color(fill(palette.text)),
            ),
        );
        match &a.value {
            Ok(value) => {
                ui.label(
                    RichText::new(format_vital(locale, a.vital, *value))
                        .size(13.0)
                        .family(family(FAMILY_BOLD))
                        .color(fill(palette.text)),
                );
                let mut extra = Vec::new();
                if let Some(event) = &a.event {
                    extra.push(event.clone());
                }
                if let Some(shifts) = a.shifts {
                    extra.push(if shifts == 1 {
                        tr(locale, Key::ShiftsOne).to_owned()
                    } else {
                        tr_n(locale, Key::ShiftsCount, shifts)
                    });
                }
                if !extra.is_empty() {
                    ui.label(
                        RichText::new(extra.join(" · "))
                            .size(12.0)
                            .color(fill(palette.text_muted)),
                    );
                }
                if let Some(element) = &a.element {
                    mono_line(ui, element, fill(palette.text));
                }
            }
            Err(reason) => {
                ui.label(
                    RichText::new(reason_text(locale, reason))
                        .size(12.0)
                        .color(fill(palette.text_muted)),
                );
            }
        }
    });
    let shares = phase_shares(&a.phases);
    if shares.is_empty() {
        return;
    }
    // Stacked bar: one segment per phase, the dominant one in the action color.
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
    let mut x = rect.left();
    for (index, (phase, share)) in shares.iter().enumerate() {
        let width = rect.width() * share;
        let segment =
            egui::Rect::from_min_size(egui::pos2(x, rect.top()), vec2(width, rect.height()));
        ui.painter().rect_filled(
            segment.shrink2(vec2(0.5, 0.0)),
            egui::CornerRadius::same(2),
            phase_color(a.dominant == Some(*phase), index, palette),
        );
        x += width;
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        for (phase, ms) in &a.phases {
            let dominant = a.dominant == Some(*phase);
            let text = format!(
                "{} {}",
                phase_label(locale, *phase),
                model::format_duration(locale, ms.round().max(0.0) as u64)
            );
            let mut rich = RichText::new(text).size(12.0);
            rich = if dominant {
                rich.family(family(FAMILY_SEMIBOLD))
                    .color(fill(palette.text))
            } else {
                rich.color(fill(palette.text_muted))
            };
            ui.label(rich);
        }
    });
}

fn findings_section(
    ui: &mut Ui,
    summary: &InsightsSummary,
    locale: Locale,
    palette: &theme::Theme,
) {
    section(ui, tr(locale, Key::InsightsHeading), palette);
    muted(ui, tr(locale, Key::InsightsNote), palette);
    if summary.findings.is_empty() {
        ui.add_space(4.0);
        ui.label(
            RichText::new(tr(locale, Key::InsightsNone))
                .size(13.0)
                .color(fill(palette.text)),
        );
        return;
    }
    for row in &summary.findings {
        finding_row(ui, row, locale, palette);
    }
    if summary.more > 0 {
        ui.add_space(4.0);
        muted(ui, &tr_n(locale, Key::InsightsMore, summary.more), palette);
    }
}

fn finding_row(ui: &mut Ui, row: &InsightRow, locale: Locale, palette: &theme::Theme) {
    ui.add_space(6.0);
    let frame = egui::Frame::new()
        .fill(fill(palette.surface))
        .stroke(Stroke::new(1.0_f32, fill(palette.border)))
        .corner_radius(egui::CornerRadius::same(theme::RADIUS_CONTROL))
        .inner_margin(egui::Margin::symmetric(10, 8));
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let title = rule_title(locale, &row.rule).unwrap_or(&row.rule);
            ui.label(
                RichText::new(title)
                    .size(13.0)
                    .family(family(FAMILY_SEMIBOLD))
                    .color(fill(palette.text)),
            );
            badge(ui, &metric_name(&row.metric), palette);
            if let Some(savings) = savings_text(locale, row) {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(tr_n(locale, Key::InsightSaves, savings))
                            .size(12.0)
                            .family(family(FAMILY_SEMIBOLD))
                            .color(fill(palette.text)),
                    );
                });
            }
        });
        if let Some(element) = &row.element {
            mono_line(ui, element, fill(palette.text));
        }
        if !row.evidence.is_empty() {
            mono_line(ui, &row.evidence, fill(palette.text_muted));
        }
        let hint = crate::insights::hint_text(locale, row);
        if !hint.is_empty() {
            ui.add(
                egui::Label::new(RichText::new(hint).size(12.0).color(fill(palette.text))).wrap(),
            );
        }
    });
}
