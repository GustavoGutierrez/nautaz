//! Spec 044-A: deterministic inline SVG charts of the report.
//!
//! No chart library and no script: every coordinate is computed here and printed with a
//! fixed precision, so the same data gives the same bytes. Marks take their colors from
//! CSS classes (`m-series`, `m-pass`, `m-fail`, `m-review`, `m-unsupported`, `m-skipped`)
//! that the stylesheet maps to the resolved palette; text uses the text tokens. Each mark
//! carries a `<title>` (hover), and every chart is paired with a table view by the
//! renderer. Mark specs follow the dataviz rules: bars ≤ 24 px thick (16 here), 4 px
//! rounded data end, square at the baseline, 2 px surface gap between segments, one axis.

use super::super::*;

const WIDTH: f64 = 600.0;
const LABEL_W: f64 = 180.0;
const VALUE_W: f64 = 56.0;
const BAR_H: f64 = 16.0;
const ROW_H: f64 = 28.0;
/// Rough width of one character of 12 px text (labels are cut, never clipped).
const CHAR_W: f64 = 7.0;

/// One horizontal bar.
#[derive(Debug, Clone, PartialEq)]
pub struct ChartBar {
    pub label: String,
    pub value: u64,
    /// Mark class (`m-series` or `m-<status>`).
    pub class: &'static str,
    /// Prefix icon for status bars (`✗`), so color is never the only signal.
    pub icon: Option<&'static str>,
}

fn n(value: f64) -> String {
    let text = format!("{value:.1}");
    text.strip_suffix(".0").map(str::to_string).unwrap_or(text)
}

fn esc(text: &str) -> String {
    html_escape_text(text)
}

fn cut(label: &str, max_px: f64) -> String {
    let max = (max_px / CHAR_W).floor().max(4.0) as usize;
    if label.chars().count() <= max {
        label.to_string()
    } else {
        let mut out: String = label.chars().take(max - 1).collect();
        out.push('…');
        out
    }
}

/// Bar with a 4 px rounded data end (right) and a square baseline end (left).
fn bar_path(x: f64, y: f64, w: f64, h: f64) -> String {
    let r = 4.0_f64.min(w / 2.0).min(h / 2.0);
    format!(
        "M{x} {y}H{a}Q{b} {y} {b} {c}V{d}Q{b} {e} {a} {e}H{x}Z",
        x = n(x),
        y = n(y),
        a = n(x + w - r),
        b = n(x + w),
        c = n(y + r),
        d = n(y + h - r),
        e = n(y + h),
    )
}

/// Horizontal bar chart, rows in the given order, one axis (count from 0).
pub fn hbar_chart(bars: &[ChartBar], locale: ReportLocale) -> SafeHtml {
    let max = bars.iter().map(|b| b.value).max().unwrap_or(0).max(1) as f64;
    let plot = WIDTH - LABEL_W - VALUE_W;
    let height = bars.len() as f64 * ROW_H + 8.0;
    let mut svg = format!(
        "<svg viewBox=\"0 0 {w} {h}\" role=\"img\" aria-hidden=\"true\" focusable=\"false\">",
        w = n(WIDTH),
        h = n(height)
    );
    svg.push_str(&format!(
        "<line class=\"axis\" x1=\"{x}\" y1=\"0\" x2=\"{x}\" y2=\"{h}\"/>",
        x = n(LABEL_W),
        h = n(height - 4.0)
    ));
    for (i, bar) in bars.iter().enumerate() {
        let y = i as f64 * ROW_H + 6.0;
        let w = if bar.value == 0 {
            0.0
        } else {
            (bar.value as f64 / max * plot).max(2.0)
        };
        let value = locale.int(bar.value);
        let label = match bar.icon {
            Some(icon) => format!("{icon} {}", bar.label),
            None => bar.label.clone(),
        };
        svg.push_str(&format!(
            "<text x=\"{tx}\" y=\"{ty}\" text-anchor=\"end\">{label}</text>",
            tx = n(LABEL_W - 8.0),
            ty = n(y + 12.0),
            label = esc(&cut(&label, LABEL_W - 12.0)),
        ));
        if w > 0.0 {
            svg.push_str(&format!(
                "<path class=\"{class}\" d=\"{d}\"><title>{title}: {value}</title></path>",
                class = bar.class,
                d = bar_path(LABEL_W, y, w, BAR_H),
                title = esc(&bar.label),
            ));
        }
        svg.push_str(&format!(
            "<text x=\"{vx}\" y=\"{ty}\">{value}</text>",
            vx = n(LABEL_W + w + 6.0),
            ty = n(y + 12.0),
        ));
    }
    svg.push_str("</svg>");
    SafeHtml::trusted(svg)
}

/// One part of the tall segmented bar.
#[derive(Debug, Clone, PartialEq)]
pub struct ChartPart {
    pub status: &'static str,
    pub label: String,
    pub value: u64,
}

/// Tall (28 px) segmented bar of one whole; shares printed inside when they fit.
pub fn segmented_bar(parts: &[ChartPart], locale: ReportLocale) -> SafeHtml {
    let total: u64 = parts.iter().map(|p| p.value).sum();
    let mut svg = format!(
        "<svg viewBox=\"0 0 {w} 32\" role=\"img\" aria-hidden=\"true\" focusable=\"false\">",
        w = n(WIDTH)
    );
    if total > 0 {
        let visible: Vec<&ChartPart> = parts.iter().filter(|p| p.value > 0).collect();
        let gaps = visible.len().saturating_sub(1) as f64 * 2.0;
        let usable = WIDTH - gaps;
        let mut x = 0.0;
        for part in visible {
            let w = (part.value as f64 / total as f64 * usable).max(2.0);
            let share = format!("{} %", locale.int(part.value * 100 / total));
            svg.push_str(&format!(
                "<rect class=\"m-{s}\" x=\"{x}\" y=\"2\" width=\"{w}\" height=\"28\" rx=\"4\"><title>{label}: {value} ({share})</title></rect>",
                s = part.status,
                x = n(x),
                w = n(w),
                label = esc(&part.label),
                value = locale.int(part.value),
            ));
            if (share.chars().count() as f64) * CHAR_W + 12.0 <= w {
                svg.push_str(&format!(
                    "<text class=\"inside\" x=\"{tx}\" y=\"21\">{share}</text>",
                    tx = n(x + 6.0)
                ));
            }
            x += w + 2.0;
        }
    }
    svg.push_str("</svg>");
    SafeHtml::trusted(svg)
}

/// One step of the timeline.
#[derive(Debug, Clone, PartialEq)]
pub struct ChartSpan {
    pub label: String,
    pub start_ms: u64,
    pub duration_ms: u64,
    pub status: &'static str,
}

/// Gantt-like timeline: one row per step on a time axis from the start of the run.
pub fn timeline_chart(spans: &[ChartSpan], locale: ReportLocale) -> SafeHtml {
    let end = spans
        .iter()
        .map(|s| s.start_ms + s.duration_ms)
        .max()
        .unwrap_or(0)
        .max(1) as f64;
    let plot = WIDTH - LABEL_W - 8.0;
    let row = 22.0;
    let height = spans.len() as f64 * row + 28.0;
    let mut svg = format!(
        "<svg viewBox=\"0 0 {w} {h}\" role=\"img\" aria-hidden=\"true\" focusable=\"false\">",
        w = n(WIDTH),
        h = n(height)
    );
    let axis_y = spans.len() as f64 * row + 6.0;
    svg.push_str(&format!(
        "<line class=\"axis\" x1=\"{x}\" y1=\"{y}\" x2=\"{x2}\" y2=\"{y}\"/>",
        x = n(LABEL_W),
        x2 = n(WIDTH - 8.0),
        y = n(axis_y)
    ));
    for (i, tick) in [0.0, 0.5, 1.0].iter().enumerate() {
        let x = LABEL_W + plot * tick;
        let anchor = ["start", "middle", "end"][i];
        svg.push_str(&format!(
            "<text class=\"muted\" x=\"{x}\" y=\"{y}\" text-anchor=\"{anchor}\">{v}</text>",
            x = n(x),
            y = n(axis_y + 16.0),
            v = locale.ms((end * tick).round() as u64),
        ));
    }
    for (i, span) in spans.iter().enumerate() {
        let y = i as f64 * row + 4.0;
        let x = LABEL_W + span.start_ms as f64 / end * plot;
        let w = (span.duration_ms as f64 / end * plot).max(2.0);
        let failed = span.status == "fail";
        let label = if failed {
            format!("✗ {}", span.label)
        } else {
            span.label.clone()
        };
        let class = if failed { "m-fail" } else { "m-series" };
        svg.push_str(&format!(
            "<text x=\"{tx}\" y=\"{ty}\" text-anchor=\"end\">{label}</text>",
            tx = n(LABEL_W - 8.0),
            ty = n(y + 11.0),
            label = esc(&cut(&label, LABEL_W - 12.0)),
        ));
        svg.push_str(&format!(
            "<rect class=\"{class}\" x=\"{x}\" y=\"{y}\" width=\"{w}\" height=\"14\" rx=\"3\"><title>{label}: {start} + {dur}</title></rect>",
            x = n(x),
            y = n(y),
            w = n(w),
            label = esc(&label),
            start = locale.ms(span.start_ms),
            dur = locale.ms(span.duration_ms),
        ));
    }
    svg.push_str("</svg>");
    SafeHtml::trusted(svg)
}

/// Spec 044-C: one request of the network waterfall.
#[derive(Debug, Clone, PartialEq)]
pub struct WaterfallRow {
    pub label: String,
    pub start_ms: f64,
    /// `None`: not finished when exported (drawn to the end, outlined).
    pub duration_ms: Option<f64>,
    /// `(phase, start relative to the request, duration)`; empty = start→end only.
    pub phases: Vec<(&'static str, f64, f64)>,
    pub failed: bool,
}

const WF_WIDTH: f64 = 900.0;
const WF_LABEL_W: f64 = 230.0;
const WF_VALUE_W: f64 = 74.0;
const WF_ROW_H: f64 = 22.0;
const WF_BAR_H: f64 = 12.0;
const WF_AXIS_H: f64 = 24.0;

/// A round tick step (1, 2 or 5 × 10ⁿ ms) giving about four intervals.
fn tick_step(end: f64) -> f64 {
    let raw = (end / 4.0).max(1.0);
    let magnitude = 10f64.powf(raw.log10().floor());
    [1.0, 2.0, 5.0, 10.0]
        .iter()
        .map(|m| m * magnitude)
        .find(|step| *step >= raw)
        .unwrap_or(10.0 * magnitude)
}

/// Horizontal waterfall on one time axis from the start of the run (DevTools/HAR viewer
/// style): one row per request, a bar from its start to its end, split into connection,
/// waiting and download when Resource Timing has them. Failed requests carry ✗.
pub fn waterfall_chart(rows: &[WaterfallRow], locale: ReportLocale) -> SafeHtml {
    let end = rows
        .iter()
        .map(|r| r.start_ms + r.duration_ms.unwrap_or(0.0))
        .fold(1.0_f64, f64::max);
    let step = tick_step(end);
    let ticks = (end / step).ceil().max(1.0);
    let axis_end = ticks * step;
    let plot = WF_WIDTH - WF_LABEL_W - WF_VALUE_W;
    let x_of = |ms: f64| WF_LABEL_W + ms / axis_end * plot;
    let height = WF_AXIS_H + rows.len() as f64 * WF_ROW_H + 4.0;
    let mut svg = format!(
        "<svg class=\"waterfall\" viewBox=\"0 0 {w} {h}\" role=\"img\" aria-hidden=\"true\" focusable=\"false\">",
        w = n(WF_WIDTH),
        h = n(height)
    );
    // Recessive grid: one line per tick, labelled on top.
    for i in 0..=(ticks as u64) {
        let ms = i as f64 * step;
        let x = x_of(ms);
        svg.push_str(&format!(
            "<line class=\"grid\" x1=\"{x}\" y1=\"{y1}\" x2=\"{x}\" y2=\"{y2}\"/>",
            x = n(x),
            y1 = n(WF_AXIS_H - 4.0),
            y2 = n(height - 2.0),
        ));
        let anchor = if i == 0 { "start" } else { "middle" };
        svg.push_str(&format!(
            "<text class=\"muted\" x=\"{x}\" y=\"14\" text-anchor=\"{anchor}\">{v}</text>",
            x = n(x),
            v = locale.ms(ms.round() as u64),
        ));
    }
    for (i, row) in rows.iter().enumerate() {
        let y = WF_AXIS_H + i as f64 * WF_ROW_H;
        let bar_y = y + (WF_ROW_H - WF_BAR_H) / 2.0;
        let label = if row.failed {
            format!("✗ {}", row.label)
        } else {
            row.label.clone()
        };
        svg.push_str(&format!(
            "<text x=\"{tx}\" y=\"{ty}\" text-anchor=\"end\">{label}</text>",
            tx = n(WF_LABEL_W - 8.0),
            ty = n(y + 15.0),
            label = esc(&cut(&label, WF_LABEL_W - 12.0)),
        ));
        let x = x_of(row.start_ms);
        let (duration, value) = match row.duration_ms {
            Some(d) => (d, locale.ms(d.round() as u64)),
            None => (axis_end - row.start_ms, "…".to_string()),
        };
        let w = (duration / axis_end * plot).max(2.0);
        let title = format!(
            "{}: {} + {}",
            esc(&label),
            locale.ms(row.start_ms.round() as u64),
            esc(&value)
        );
        if row.phases.is_empty() || row.duration_ms.is_none() {
            let class = match (row.duration_ms, row.failed) {
                (None, _) => "wf-open",
                (_, true) => "m-fail",
                _ => "m-nophase",
            };
            svg.push_str(&format!(
                "<rect class=\"{class}\" x=\"{x}\" y=\"{y}\" width=\"{w}\" height=\"{h}\" rx=\"3\"><title>{title}</title></rect>",
                x = n(x),
                y = n(bar_y),
                w = n(w),
                h = n(WF_BAR_H),
            ));
        } else {
            // Track for the whole request, phases on top with a 2 px surface gap.
            svg.push_str(&format!(
                "<rect class=\"wf-track\" x=\"{x}\" y=\"{y}\" width=\"{w}\" height=\"2\"><title>{title}</title></rect>",
                x = n(x),
                y = n(bar_y + WF_BAR_H / 2.0 - 1.0),
                w = n(w),
            ));
            for (phase, start, length) in &row.phases {
                let px = x + start / axis_end * plot;
                let pw = (length / axis_end * plot).max(2.0);
                svg.push_str(&format!(
                    "<rect class=\"m-ph-{phase}\" x=\"{x}\" y=\"{y}\" width=\"{w}\" height=\"{h}\" rx=\"2\"><title>{title} · {phase}: {d}</title></rect>",
                    x = n(px),
                    y = n(bar_y),
                    w = n(pw),
                    h = n(WF_BAR_H),
                    d = locale.ms(length.round() as u64),
                ));
            }
        }
        svg.push_str(&format!(
            "<text x=\"{vx}\" y=\"{ty}\">{value}</text>",
            vx = n((x + w + 6.0).min(WF_WIDTH - WF_VALUE_W + 6.0)),
            ty = n(y + 15.0),
            value = esc(&value),
        ));
    }
    svg.push_str("</svg>");
    SafeHtml::trusted(svg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn e01_bars_are_deterministic_escaped_and_rounded_at_the_data_end() {
        let bars = vec![
            ChartBar {
                label: "<b>serious</b>".into(),
                value: 3,
                class: "m-series",
                icon: None,
            },
            ChartBar {
                label: "minor".into(),
                value: 0,
                class: "m-series",
                icon: None,
            },
        ];
        let a = hbar_chart(&bars, ReportLocale::En);
        assert_eq!(a, hbar_chart(&bars, ReportLocale::En));
        let svg = a.as_str();
        assert!(svg.contains("&lt;b&gt;serious&lt;/b&gt;"));
        assert!(!svg.contains("<b>"));
        // Full-width bar: 600 - 180 - 56 = 364 px, rounded end at x = 544.
        assert!(
            svg.contains("d=\"M180 6H540Q544 6 544 10V18Q544 22 540 22H180Z\""),
            "{svg}"
        );
        // A zero bar draws no mark but keeps its value label.
        assert_eq!(svg.matches("<path").count(), 1);
        assert!(svg.contains(">0</text>"));
    }

    #[test]
    fn e01_segmented_bar_prints_shares_only_where_they_fit() {
        let parts = vec![
            ChartPart {
                status: "pass",
                label: "pass".into(),
                value: 98,
            },
            ChartPart {
                status: "fail",
                label: "fail".into(),
                value: 2,
            },
            ChartPart {
                status: "review",
                label: "review".into(),
                value: 0,
            },
        ];
        let svg = segmented_bar(&parts, ReportLocale::Es);
        let svg = svg.as_str();
        assert_eq!(svg.matches("<rect").count(), 2);
        assert!(svg.contains(">98 %</text>"));
        assert!(!svg.contains(">2 %</text>"));
        assert!(svg.contains("<title>fail: 2 (2 %)</title>"));
    }

    #[test]
    fn e01_timeline_marks_failures_with_icon_and_label() {
        let spans = vec![
            ChartSpan {
                label: "#1 navigate".into(),
                start_ms: 0,
                duration_ms: 400,
                status: "pass",
            },
            ChartSpan {
                label: "#8 click".into(),
                start_ms: 2_000,
                duration_ms: 30,
                status: "fail",
            },
        ];
        let svg = timeline_chart(&spans, ReportLocale::En);
        assert!(svg.as_str().contains("✗ #8 click"));
        assert!(svg.as_str().contains("class=\"m-fail\""));
        assert!(svg.as_str().contains(">2,030 ms</text>"));
    }

    #[test]
    fn e06_waterfall_draws_phases_failures_and_open_requests_on_one_axis() {
        let rows = vec![
            WaterfallRow {
                label: "/slow.js".into(),
                start_ms: 30.0,
                duration_ms: Some(810.0),
                phases: vec![
                    ("connection", 1.0, 4.0),
                    ("waiting", 6.0, 800.0),
                    ("download", 806.0, 4.0),
                ],
                failed: false,
            },
            WaterfallRow {
                label: "/api/<missing>".into(),
                start_ms: 1010.0,
                duration_ms: Some(3.0),
                phases: vec![],
                failed: true,
            },
            WaterfallRow {
                label: "/late.png".into(),
                start_ms: 1500.0,
                duration_ms: None,
                phases: vec![],
                failed: false,
            },
        ];
        let a = waterfall_chart(&rows, ReportLocale::En);
        assert_eq!(a, waterfall_chart(&rows, ReportLocale::En));
        let svg = a.as_str();
        for class in [
            "m-ph-connection",
            "m-ph-waiting",
            "m-ph-download",
            "wf-track",
            "m-fail",
            "wf-open",
        ] {
            assert!(svg.contains(&format!("class=\"{class}\"")), "{class}");
        }
        assert!(svg.contains("✗ /api/&lt;missing&gt;"));
        // Round ticks: 0, 500, 1,000, 1,500 ms.
        assert!(svg.contains(">500 ms</text>"));
        assert!(svg.contains(">1,500 ms</text>"));
        assert_eq!(tick_step(1_513.0), 500.0);
        assert_eq!(tick_step(30.0), 10.0);
    }
}
