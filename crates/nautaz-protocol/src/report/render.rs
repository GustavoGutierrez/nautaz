//! Spec 044-A: the report HTML from the versioned templates in `report/templates/`.
//!
//! `report_v1.html` is the page, `report_v1_parts.html` the reusable fragments,
//! `report_v1.css` the stylesheet and `report_v1.js` the only script (filters and step
//! navigation; its SHA-256 goes into the CSP). Nothing here reads the clock, random
//! numbers or the system locale: the same report, manifest, brand, locale and assets give
//! the same bytes. Page strings are always escaped; URLs are text, never links.

use super::super::*;

use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub const REPORT_TEMPLATE_VERSION: &str = "report_v1";
const PAGE: &str = include_str!("templates/report_v1.html");
const PARTS: &str = include_str!("templates/report_v1_parts.html");
const CSS: &str = include_str!("templates/report_v1.css");
/// The inline script (also hashed for the CSP).
pub const REPORT_SCRIPT: &str = include_str!("templates/report_v1.js");
const MANROPE_REGULAR: &[u8] =
    include_bytes!("../../../../docs/manual-marca/assets/Manrope-Regular.ttf");
const MANROPE_BOLD: &[u8] = include_bytes!("../../../../docs/manual-marca/assets/Manrope-Bold.ttf");
/// Steps drawn on the timeline chart (the table lists all of them).
pub const MAX_TIMELINE_STEPS: usize = 40;
/// Rules on the findings-by-rule chart before folding into «Other».
pub const MAX_RULE_BARS: usize = 8;
const DETAIL_CHARS: usize = 600;

/// Where images come from.
#[derive(Debug, Clone, Copy)]
pub enum ReportAssets<'a> {
    /// Single file: images as `data:` URIs from these bytes (by attachment id).
    Inline(&'a BTreeMap<String, Vec<u8>>),
    /// ZIP: images as relative `data/<id>.<ext>` files next to `index.html`.
    Relative,
}

/// Everything the page needs.
pub struct ReportRender<'a> {
    pub report: &'a Value,
    pub manifest: &'a Value,
    pub brand: &'a ResolvedBrand,
    pub locale: ReportLocale,
    pub assets: ReportAssets<'a>,
}

/// `sha256-…` source of the inline script.
pub fn report_script_hash() -> String {
    crate::csp_sha256(REPORT_SCRIPT)
}

/// The page CSP: nothing remote, images and fonts from `data:` (plus relative files in the
/// ZIP), inline styles, and only the hashed script.
pub fn report_csp(assets: ReportAssets<'_>) -> String {
    let img = match assets {
        ReportAssets::Inline(_) => "data:",
        ReportAssets::Relative => "data: 'self' file:",
    };
    format!(
        "default-src 'none'; img-src {img}; font-src data:; style-src 'unsafe-inline'; script-src '{}'; base-uri 'none'; form-action 'none'",
        report_script_hash()
    )
}

fn part(name: &str) -> Result<&'static str, CommandError> {
    let open = format!("<!--part:{name}-->");
    let start = PARTS
        .find(&open)
        .ok_or_else(|| CommandError::new("REPORT_TEMPLATE_INVALID", format!("no part {name:?}")))?
        + open.len();
    let end = PARTS[start..].find("<!--/part-->").ok_or_else(|| {
        CommandError::new(
            "REPORT_TEMPLATE_INVALID",
            format!("unterminated part {name:?}"),
        )
    })?;
    Ok(PARTS[start..start + end].trim_matches('\n'))
}

fn fill(name: &str, slots: &[(&str, Slot)]) -> Result<SafeHtml, CommandError> {
    render_template(part(name)?, slots)
}

fn text(value: impl Into<String>) -> Slot {
    Slot::Text(value.into())
}

fn html(value: SafeHtml) -> Slot {
    Slot::Html(value)
}

fn json_text(value: &Value) -> String {
    let text = match value {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    };
    if text.chars().count() > DETAIL_CHARS {
        let mut cut: String = text.chars().take(DETAIL_CHARS).collect();
        cut.push('…');
        cut
    } else {
        text
    }
}

fn status_icon(status: &str) -> &'static str {
    match status {
        "pass" => "✓",
        "fail" => "✗",
        "review" => "!",
        "unsupported" => "?",
        _ => "–",
    }
}

fn badge(locale: ReportLocale, status: &str) -> Result<SafeHtml, CommandError> {
    fill(
        "badge",
        &[
            ("status", text(status)),
            ("icon", text(status_icon(status))),
            ("label", text(report_status_label(locale, status))),
        ],
    )
}

fn td(class: &str, body: SafeHtml) -> Result<SafeHtml, CommandError> {
    fill("td", &[("class", text(class)), ("body", html(body))])
}

fn table(heads: &[(&str, &str)], rows: SafeHtml) -> Result<SafeHtml, CommandError> {
    let mut head = SafeHtml::default();
    for (label, class) in heads {
        head.push(&fill(
            "th",
            &[("class", text(*class)), ("text", text(*label))],
        )?);
    }
    fill("table", &[("head", html(head)), ("rows", html(rows))])
}

fn section(id: &str, title: &str, body: SafeHtml) -> Result<SafeHtml, CommandError> {
    fill(
        "section",
        &[
            ("id", text(id)),
            ("title", text(title)),
            ("body", html(body)),
        ],
    )
}

fn empty(t: &str) -> Result<SafeHtml, CommandError> {
    fill("empty", &[("text", text(t))])
}

struct Page<'a> {
    r: &'a ReportRender<'a>,
    l: ReportLocale,
    /// Spec 050 (D3): whether the «Repeatable case» section carries the `.spec.ts` (left
    /// out when the page would exceed `maxHtmlBytes` with it).
    spec: bool,
}

impl Page<'_> {
    fn t(&self, key: ReportKey) -> &'static str {
        self.l.text(key)
    }

    fn image_src(&self, id: &str) -> Option<String> {
        let attachment = self.r.report["attachments"]
            .as_array()?
            .iter()
            .find(|a| a["id"] == id)?;
        let content_type = attachment["contentType"].as_str().unwrap_or("image/png");
        match self.r.assets {
            ReportAssets::Inline(bytes) => bytes
                .get(id)
                .map(|data| format!("data:{content_type};base64,{}", crate::base64_encode(data))),
            ReportAssets::Relative => Some(report_asset_path(id, content_type)),
        }
    }

    fn image(&self, id: &str, caption: &str) -> Result<SafeHtml, CommandError> {
        match self.image_src(id) {
            Some(src) => fill(
                "image",
                &[
                    ("id", text(id)),
                    ("src", text(src)),
                    ("caption", text(caption)),
                ],
            ),
            None => fill(
                "missing_image",
                &[
                    ("id", text(id)),
                    ("caption", text(caption)),
                    ("missing", text(self.t(ReportKey::Missing))),
                ],
            ),
        }
    }

    fn figure(
        &self,
        id: &str,
        title: &str,
        svg: SafeHtml,
        legend: SafeHtml,
        note: SafeHtml,
        table_html: SafeHtml,
    ) -> Result<SafeHtml, CommandError> {
        fill(
            "figure",
            &[
                ("id", text(id)),
                ("title", text(title)),
                ("svg", html(svg)),
                ("legend", html(legend)),
                ("note", html(note)),
                ("table_label", text(self.t(ReportKey::TableView))),
                ("table", html(table_html)),
            ],
        )
    }

    fn count_table(&self, label: &str, bars: &[ChartBar]) -> Result<SafeHtml, CommandError> {
        let mut rows = SafeHtml::default();
        for bar in bars {
            let cells = SafeHtml::join([
                td("", SafeHtml::text(&bar.label))?,
                td("num", SafeHtml::text(&self.l.int(bar.value)))?,
            ]);
            rows.push(&fill("plain_row", &[("cells", html(cells))])?);
        }
        table(&[(label, ""), (self.t(ReportKey::ColCount), "num")], rows)
    }

    fn bar_figure(
        &self,
        id: &str,
        title: &str,
        label: &str,
        bars: &[ChartBar],
    ) -> Result<SafeHtml, CommandError> {
        self.figure(
            id,
            title,
            hbar_chart(bars, self.l),
            SafeHtml::default(),
            SafeHtml::default(),
            self.count_table(label, bars)?,
        )
    }

    fn outcome(&self) -> Result<SafeHtml, CommandError> {
        let outcome = &self.r.report["summary"]["outcome"];
        let total: u64 = REPORT_STATUSES
            .iter()
            .map(|s| outcome[*s].as_u64().unwrap_or(0))
            .sum();
        if total == 0 {
            return Ok(SafeHtml::default());
        }
        // Validated order (dataviz palette check, light and dark): review, pass, fail,
        // then the not-evaluated statuses.
        let order = ["review", "pass", "fail", "unsupported", "skipped"];
        let parts: Vec<ChartPart> = order
            .iter()
            .map(|s| ChartPart {
                status: s,
                label: report_status_label(self.l, s).to_string(),
                value: outcome[*s].as_u64().unwrap_or(0),
            })
            .collect();
        let mut legend = SafeHtml::trusted("<ul class=\"legend\">");
        let mut rows = SafeHtml::default();
        for p in parts.iter().filter(|p| p.value > 0) {
            legend.push(&fill(
                "legend_item",
                &[
                    ("status", text(p.status)),
                    (
                        "label",
                        text(format!("{} {}", status_icon(p.status), p.label)),
                    ),
                ],
            )?);
        }
        legend.push(&SafeHtml::trusted("</ul>"));
        for p in &parts {
            let cells = SafeHtml::join([
                td("", badge(self.l, p.status)?)?,
                td("num", SafeHtml::text(&self.l.int(p.value)))?,
                td(
                    "num",
                    SafeHtml::text(&format!("{} %", self.l.int(p.value * 100 / total))),
                )?,
            ]);
            rows.push(&fill("plain_row", &[("cells", html(cells))])?);
        }
        let table_html = table(
            &[
                (self.t(ReportKey::ColStatus), ""),
                (self.t(ReportKey::ColCount), "num"),
                (self.t(ReportKey::ColShare), "num"),
            ],
            rows,
        )?;
        self.figure(
            "chart-outcome",
            self.t(ReportKey::ChartOutcome),
            segmented_bar(&parts, self.l),
            legend,
            SafeHtml::default(),
            table_html,
        )
    }

    fn open_findings(&self) -> Vec<&Value> {
        self.r.report["findings"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|f| f["status"] != "pass")
            .collect()
    }

    fn rule_label(&self, rule: &str) -> String {
        report_rule_label(self.l, rule).map_or_else(|| rule.to_string(), str::to_string)
    }

    fn severity_bars(&self, findings: &[&Value]) -> Vec<ChartBar> {
        REPORT_SEVERITIES
            .iter()
            .map(|s| ChartBar {
                label: report_severity_label(self.l, s).to_string(),
                value: findings.iter().filter(|f| f["impact"] == *s).count() as u64,
                class: "m-series",
                icon: None,
            })
            .collect()
    }

    fn charts(&self) -> Result<SafeHtml, CommandError> {
        let mut figures = SafeHtml::default();
        let open = self.open_findings();
        if !open.is_empty() {
            figures.push(&self.bar_figure(
                "chart-severity",
                self.t(ReportKey::ChartSeverity),
                self.t(ReportKey::ColSeverity),
                &self.severity_bars(&open),
            )?);
            let mut by_rule: BTreeMap<String, u64> = BTreeMap::new();
            for f in &open {
                *by_rule
                    .entry(f["ruleId"].as_str().unwrap_or("").to_string())
                    .or_default() += 1;
            }
            let mut rules: Vec<(String, u64)> = by_rule.into_iter().collect();
            rules.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            let mut bars: Vec<ChartBar> = rules
                .iter()
                .take(MAX_RULE_BARS)
                .map(|(rule, count)| ChartBar {
                    label: self.rule_label(rule),
                    value: *count,
                    class: "m-series",
                    icon: None,
                })
                .collect();
            let other: u64 = rules.iter().skip(MAX_RULE_BARS).map(|(_, c)| c).sum();
            if other > 0 {
                bars.push(ChartBar {
                    label: self.t(ReportKey::Other).into(),
                    value: other,
                    class: "m-series",
                    icon: None,
                });
            }
            figures.push(&self.bar_figure(
                "chart-rules",
                self.t(ReportKey::ChartRules),
                self.t(ReportKey::ColRule),
                &bars,
            )?);
            // Small multiples: one panel per viewport, same scale.
            let mut viewports: BTreeMap<String, Vec<&Value>> = BTreeMap::new();
            for f in &open {
                viewports
                    .entry(viewport_label(&f["viewport"]))
                    .or_default()
                    .push(f);
            }
            if viewports.len() >= 2 {
                let mut panels = SafeHtml::trusted("<div class=\"small-multiples\">");
                let mut rows = SafeHtml::default();
                let max = viewports.values().map(|v| v.len()).max().unwrap_or(1) as u64;
                for (label, findings) in &viewports {
                    let mut bars = self.severity_bars(findings);
                    // Same scale in every panel: an invisible max row is not drawn, so pad
                    // the scale through a zero-height reference instead.
                    bars.retain(|b| b.value > 0);
                    let scale_bar = ChartBar {
                        label: String::new(),
                        value: max,
                        class: "m-none",
                        icon: None,
                    };
                    let mut scaled = bars.clone();
                    scaled.push(scale_bar);
                    let svg = hbar_chart(&scaled, self.l).into_string();
                    // Drop the reference row's mark (it only fixes the scale).
                    let svg = svg.replace(
                        " class=\"m-none\"",
                        " class=\"m-none\" visibility=\"hidden\"",
                    );
                    panels.push(&SafeHtml::trusted(format!(
                        "<div><h3>{}</h3>",
                        html_escape_text(label)
                    )));
                    panels.push(&SafeHtml::trusted(svg));
                    panels.push(&SafeHtml::trusted("</div>"));
                    for bar in &bars {
                        let cells = SafeHtml::join([
                            td("", SafeHtml::text(label))?,
                            td("", SafeHtml::text(&bar.label))?,
                            td("num", SafeHtml::text(&self.l.int(bar.value)))?,
                        ]);
                        rows.push(&fill("plain_row", &[("cells", html(cells))])?);
                    }
                }
                panels.push(&SafeHtml::trusted("</div>"));
                let table_html = table(
                    &[
                        (self.t(ReportKey::ColViewport), ""),
                        (self.t(ReportKey::ColSeverity), ""),
                        (self.t(ReportKey::ColCount), "num"),
                    ],
                    rows,
                )?;
                figures.push(&self.figure(
                    "chart-viewports",
                    self.t(ReportKey::ChartViewports),
                    panels,
                    SafeHtml::default(),
                    SafeHtml::default(),
                    table_html,
                )?);
            }
        }
        let steps: Vec<&Value> = self.r.report["steps"]
            .as_array()
            .into_iter()
            .flatten()
            .collect();
        if steps.len() >= 2 {
            let spans: Vec<ChartSpan> = steps
                .iter()
                .take(MAX_TIMELINE_STEPS)
                .map(|s| ChartSpan {
                    label: format!("#{} {}", s["seq"], s["op"].as_str().unwrap_or("")),
                    start_ms: s["tMs"].as_u64().unwrap_or(0),
                    duration_ms: s["durationMs"].as_u64().unwrap_or(0),
                    status: if s["status"] == "fail" {
                        "fail"
                    } else {
                        "pass"
                    },
                })
                .collect();
            let mut rows = SafeHtml::default();
            for (span, step) in spans.iter().zip(&steps) {
                let cells = SafeHtml::join([
                    td("", SafeHtml::text(&span.label))?,
                    td("num", SafeHtml::text(&self.l.ms(span.start_ms)))?,
                    td("num", SafeHtml::text(&self.l.ms(span.duration_ms)))?,
                    td("", badge(self.l, step["status"].as_str().unwrap_or(""))?)?,
                ]);
                rows.push(&fill("plain_row", &[("cells", html(cells))])?);
            }
            let note = if steps.len() > MAX_TIMELINE_STEPS {
                fill(
                    "empty",
                    &[(
                        "text",
                        text(
                            self.t(ReportKey::TimelineCapped)
                                .replace("{n}", &self.l.int(MAX_TIMELINE_STEPS as u64)),
                        ),
                    )],
                )?
            } else {
                SafeHtml::default()
            };
            let table_html = table(
                &[
                    (self.t(ReportKey::ColAction), ""),
                    (self.t(ReportKey::ColTime), "num"),
                    (self.t(ReportKey::ColDuration), "num"),
                    (self.t(ReportKey::ColResult), ""),
                ],
                rows,
            )?;
            figures.push(&self.figure(
                "chart-timeline",
                &format!(
                    "{} ({})",
                    self.t(ReportKey::ChartTimeline),
                    self.t(ReportKey::AxisMsFromStart)
                ),
                timeline_chart(&spans, self.l),
                SafeHtml::default(),
                note,
                table_html,
            )?);
        }
        let network = &self.r.report["network"];
        if network["available"] == true && network["summary"]["total"].as_u64().unwrap_or(0) > 0 {
            for (id, key, title) in [
                (
                    "chart-net-status",
                    "byStatus",
                    ReportKey::ChartNetworkStatus,
                ),
                ("chart-net-type", "byType", ReportKey::ChartNetworkType),
            ] {
                let mut bars: Vec<ChartBar> = network["summary"][key]
                    .as_object()
                    .into_iter()
                    .flatten()
                    .map(|(label, count)| ChartBar {
                        label: label.clone(),
                        value: count.as_u64().unwrap_or(0),
                        class: "m-series",
                        icon: None,
                    })
                    .collect();
                if key == "byType" {
                    bars.sort_by(|a, b| b.value.cmp(&a.value).then_with(|| a.label.cmp(&b.label)));
                }
                if !bars.is_empty() {
                    figures.push(&self.bar_figure(
                        id,
                        self.t(title),
                        self.t(ReportKey::ColType),
                        &bars,
                    )?);
                }
            }
        }
        if figures.is_empty() {
            return Ok(SafeHtml::default());
        }
        let body = SafeHtml::join([
            SafeHtml::trusted("<div class=\"charts\">"),
            figures,
            SafeHtml::trusted("</div>"),
        ]);
        section("charts", self.t(ReportKey::ChartsTitle), body)
    }

    fn row(
        &self,
        id: &str,
        class: &str,
        space: &str,
        severity: &str,
        kind: &str,
        cells: SafeHtml,
    ) -> Result<SafeHtml, CommandError> {
        fill(
            "row",
            &[
                ("id", text(id)),
                ("class", text(class)),
                ("space", text(space)),
                ("severity", text(severity)),
                ("type", text(kind)),
                ("cells", html(cells)),
            ],
        )
    }

    fn steps(&self) -> Result<SafeHtml, CommandError> {
        let report = self.r.report;
        let mut merged: Vec<(&Value, bool)> = report["steps"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|s| (s, true))
            .chain(
                report["events"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|e| (e, false)),
            )
            .collect();
        if merged.iter().all(|(_, step)| !step) && merged.is_empty() {
            return section(
                "steps",
                self.t(ReportKey::StepsTitle),
                empty(self.t(ReportKey::NoSteps))?,
            );
        }
        merged.sort_by_key(|(v, _)| v["seq"].as_u64().unwrap_or(0));
        let mut rows = SafeHtml::default();
        for (value, is_step) in merged {
            let seq = value["seq"].as_u64().unwrap_or(0);
            let space = value["spaceId"].as_str().unwrap_or("");
            let nav = value["navigationId"]
                .as_u64()
                .map(|n| n.to_string())
                .unwrap_or_default();
            if is_step {
                let status = value["status"].as_str().unwrap_or("");
                let mut result = badge(self.l, status)?;
                if status != "pass" {
                    result.push(&SafeHtml::text(&format!(
                        " {}",
                        value["code"].as_str().unwrap_or("")
                    )));
                }
                let frame = match value["frame"].as_str() {
                    Some(id) => fill("frame_link", &[("id", text(id)), ("label", text(id))])?,
                    None => SafeHtml::default(),
                };
                let cells = SafeHtml::join([
                    td("num", SafeHtml::text(&seq.to_string()))?,
                    td(
                        "num",
                        SafeHtml::text(&self.l.ms(value["tMs"].as_u64().unwrap_or(0))),
                    )?,
                    td("mono", SafeHtml::text(value["op"].as_str().unwrap_or("")))?,
                    td("mono detail", SafeHtml::text(&json_text(&value["args"])))?,
                    td("", result)?,
                    td(
                        "num",
                        SafeHtml::text(&self.l.ms(value["durationMs"].as_u64().unwrap_or(0))),
                    )?,
                    td("num", SafeHtml::text(&nav))?,
                    td("", frame)?,
                ]);
                let class = if status == "fail" {
                    "step fail"
                } else {
                    "step"
                };
                rows.push(&self.row(
                    &format!("step-{seq}"),
                    class,
                    space,
                    row_severity(status),
                    "step",
                    cells,
                )?);
            } else if value["kind"] == "handoff" {
                // Spec 053 (H11): the agent's reason, who answered and how long it took.
                let data = &value["data"];
                let state = data["state"].as_str().unwrap_or("");
                let by = ["returnedBy", "takenBy", "endedBy", "requestedBy"]
                    .iter()
                    .map(|key| &data[*key])
                    .find(|party| party.is_object())
                    .map(|party| {
                        format!(
                            "{} · {}",
                            party["client"].as_str().unwrap_or(""),
                            party["via"].as_str().unwrap_or("")
                        )
                    })
                    .unwrap_or_default();
                let duration = data["durationMs"]
                    .as_u64()
                    .map(|ms| self.l.ms(ms))
                    .unwrap_or_default();
                let cells = SafeHtml::join([
                    td("num", SafeHtml::text(&seq.to_string()))?,
                    td(
                        "num",
                        SafeHtml::text(&self.l.ms(value["tMs"].as_u64().unwrap_or(0))),
                    )?,
                    td("mono", SafeHtml::text(&format!("handoff · {state}")))?,
                    td(
                        "detail",
                        SafeHtml::text(data["reason"].as_str().unwrap_or("")),
                    )?,
                    td("", SafeHtml::text(&by))?,
                    td("num", SafeHtml::text(&duration))?,
                    td("num", SafeHtml::text(&nav))?,
                    td("", SafeHtml::default())?,
                ]);
                rows.push(&self.row(
                    &format!("event-{seq}"),
                    "event handoff",
                    space,
                    "info",
                    "event",
                    cells,
                )?);
            } else {
                let cells = SafeHtml::join([
                    td("num", SafeHtml::text(&seq.to_string()))?,
                    td(
                        "num",
                        SafeHtml::text(&self.l.ms(value["tMs"].as_u64().unwrap_or(0))),
                    )?,
                    td("mono", SafeHtml::text(value["kind"].as_str().unwrap_or("")))?,
                    td("mono detail", SafeHtml::text(&json_text(&value["data"])))?,
                    td("", SafeHtml::default())?,
                    td("", SafeHtml::default())?,
                    td("num", SafeHtml::text(&nav))?,
                    td("", SafeHtml::default())?,
                ]);
                rows.push(&self.row(
                    &format!("event-{seq}"),
                    "event",
                    space,
                    "info",
                    "event",
                    cells,
                )?);
            }
        }
        let body = SafeHtml::join([
            fill("empty", &[("text", text(self.t(ReportKey::EventsInline)))])?,
            table(
                &[
                    (self.t(ReportKey::ColSeq), "num"),
                    (self.t(ReportKey::ColTime), "num"),
                    (self.t(ReportKey::ColAction), ""),
                    (self.t(ReportKey::ColDetails), ""),
                    (self.t(ReportKey::ColResult), ""),
                    (self.t(ReportKey::ColDuration), "num"),
                    (self.t(ReportKey::ColNavigation), "num"),
                    (self.t(ReportKey::ColFrame), ""),
                ],
                rows,
            )?,
        ]);
        section("steps", self.t(ReportKey::StepsTitle), body)
    }

    fn scenarios(&self) -> Result<SafeHtml, CommandError> {
        let scenarios = self.r.report["scenarios"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        if scenarios.is_empty() {
            return Ok(SafeHtml::default());
        }
        let has_cells = scenarios.iter().any(|s| s["cell"].is_string());
        let mut rows = SafeHtml::default();
        for (i, s) in scenarios.iter().enumerate() {
            let status = s["status"].as_str().unwrap_or("");
            let steps: Vec<String> = s["steps"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|st| {
                    // The runner's JSON trims the keyword; Cucumber's keeps its space.
                    format!(
                        "{} {} {}",
                        status_icon(st["status"].as_str().unwrap_or("")),
                        st["keyword"].as_str().unwrap_or("").trim_end(),
                        st["text"].as_str().unwrap_or("")
                    )
                })
                .collect();
            let mut name = SafeHtml::text(s["name"].as_str().unwrap_or(""));
            if let Some(feature) = s["feature"].as_str().filter(|f| !f.is_empty()) {
                name.push(&SafeHtml::trusted("<div class=\"sub\">"));
                name.push(&SafeHtml::text(feature));
                name.push(&SafeHtml::trusted("</div>"));
            }
            // Spec 044-C: the earlier attempts of a retried scenario stay visible.
            name.push(&self.scenario_extra(s)?);
            let report = match s["report"].as_str() {
                Some(path) => self.report_link(path)?,
                None => SafeHtml::default(),
            };
            let mut cells = vec![];
            if has_cells {
                cells.push(td(
                    "mono",
                    SafeHtml::text(s["cell"].as_str().unwrap_or("")),
                )?);
            }
            cells.extend([
                td("", name)?,
                td("", badge(self.l, status)?)?,
                td(
                    "num",
                    SafeHtml::text(&self.l.ms(s["durationMs"].as_u64().unwrap_or(0))),
                )?,
                td("num", SafeHtml::text(&s["attempts"].to_string()))?,
                td("mono detail", SafeHtml::text(&steps.join("\n")))?,
                td("", report)?,
            ]);
            let cells = SafeHtml::join(cells);
            let space = self.r.report["spaces"][0].as_str().unwrap_or("");
            rows.push(&self.row(
                &format!("scenario-{i}"),
                "",
                space,
                row_severity(status),
                "step",
                cells,
            )?);
        }
        let mut heads = vec![];
        if has_cells {
            heads.push((self.t(ReportKey::ColCell), ""));
        }
        heads.extend([
            (self.t(ReportKey::ColScenario), ""),
            (self.t(ReportKey::ColStatus), ""),
            (self.t(ReportKey::ColDuration), "num"),
            (self.t(ReportKey::ColAttempts), "num"),
            (self.t(ReportKey::StepsTitle), ""),
            (self.t(ReportKey::ColReport), ""),
        ]);
        let body = table(&heads, rows)?;
        section("scenarios", self.t(ReportKey::ScenariosTitle), body)
    }

    fn assertions(&self) -> Result<SafeHtml, CommandError> {
        let assertions = self.r.report["assertions"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        if assertions.is_empty() {
            return section(
                "assertions",
                self.t(ReportKey::AssertionsTitle),
                empty(self.t(ReportKey::NoAssertions))?,
            );
        }
        let mut cards = SafeHtml::trusted("<div class=\"cards\">");
        for a in &assertions {
            let status = a["status"].as_str().unwrap_or("");
            let mut rows = SafeHtml::default();
            for (key, label) in [
                ("expected", ReportKey::Expected),
                ("actual", ReportKey::Actual),
            ] {
                let cells = SafeHtml::join([
                    td("", SafeHtml::text(self.t(label)))?,
                    td("mono detail", SafeHtml::text(&json_text(&a[key])))?,
                ]);
                rows.push(&fill("plain_row", &[("cells", html(cells))])?);
            }
            let mut images = SafeHtml::default();
            for (kind, label) in [
                ("baseline", ReportKey::Expected),
                ("actual", ReportKey::ActualImage),
                ("diff", ReportKey::DiffImage),
            ] {
                if let Some(id) = a["attachments"][kind].as_str() {
                    images.push(&self.image(id, self.t(label))?);
                }
            }
            cards.push(&fill(
                "card",
                &[
                    ("space", text(a["spaceId"].as_str().unwrap_or(""))),
                    ("severity", text(row_severity(status))),
                    (
                        "title",
                        text(format!("expect {}", a["kind"].as_str().unwrap_or(""))),
                    ),
                    ("badge", html(badge(self.l, status)?)),
                    ("seq", text(a["seq"].to_string())),
                    ("reason", text(a["reason"].as_str().unwrap_or(""))),
                    ("rows", html(rows)),
                    ("images", html(images)),
                ],
            )?);
        }
        cards.push(&SafeHtml::trusted("</div>"));
        section("assertions", self.t(ReportKey::AssertionsTitle), cards)
    }

    fn findings(&self) -> Result<SafeHtml, CommandError> {
        let findings = self.r.report["findings"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        if findings.is_empty() {
            return section(
                "findings",
                self.t(ReportKey::FindingsTitle),
                empty(self.t(ReportKey::NoFindings))?,
            );
        }
        let mut rows = SafeHtml::default();
        for f in &findings {
            let status = f["status"].as_str().unwrap_or("");
            let impact = f["impact"].as_str().unwrap_or("info");
            let targets: Vec<&str> = f["nodes"][0]["target"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            let tags: Vec<&str> = f["tags"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            let mut rule = SafeHtml::text(&self.rule_label(f["ruleId"].as_str().unwrap_or("")));
            rule.push(&SafeHtml::trusted("<br><span class=\"sub mono\">"));
            rule.push(&SafeHtml::text(&format!(
                "{} · WCAG {} · {}",
                f["ruleId"].as_str().unwrap_or(""),
                f["wcagVersion"].as_str().unwrap_or(""),
                tags.join(" ")
            )));
            rule.push(&SafeHtml::trusted("</span>"));
            let mut summary = SafeHtml::text(f["summary"].as_str().unwrap_or(""));
            if let Some(reason) = f["nodes"][0]["failureSummary"].as_str() {
                summary.push(&SafeHtml::trusted("<br><span class=\"sub\">"));
                summary.push(&SafeHtml::text(reason));
                summary.push(&SafeHtml::trusted("</span>"));
            }
            if let Some(url) = f["helpUrl"].as_str() {
                summary.push(&SafeHtml::trusted("<br><span class=\"sub mono\">"));
                summary.push(&SafeHtml::text(&format!(
                    "{}: {url}",
                    self.t(ReportKey::Help)
                )));
                summary.push(&SafeHtml::trusted("</span>"));
            }
            let cells = SafeHtml::join([
                td("", badge(self.l, status)?)?,
                td(
                    "",
                    fill(
                        "sev",
                        &[("label", text(report_severity_label(self.l, impact)))],
                    )?,
                )?,
                td("", rule)?,
                td("mono detail", SafeHtml::text(&targets.join(" › ")))?,
                td("detail", summary)?,
                td("mono", SafeHtml::text(&viewport_label(&f["viewport"])))?,
            ]);
            rows.push(&self.row(
                &format!("finding-{}", f["findingId"].as_str().unwrap_or("")),
                if status == "fail" { "fail" } else { "" },
                f["spaceId"].as_str().unwrap_or(""),
                impact,
                "finding",
                cells,
            )?);
        }
        let body = SafeHtml::join([
            fill(
                "notice",
                &[("text", text(self.t(ReportKey::A11yDisclaimer)))],
            )?,
            table(
                &[
                    (self.t(ReportKey::ColStatus), ""),
                    (self.t(ReportKey::ColSeverity), ""),
                    (self.t(ReportKey::ColRule), ""),
                    (self.t(ReportKey::ColElement), ""),
                    (self.t(ReportKey::ColSummary), ""),
                    (self.t(ReportKey::ColViewport), ""),
                ],
                rows,
            )?,
        ]);
        section("findings", self.t(ReportKey::FindingsTitle), body)
    }

    fn console(&self) -> Result<SafeHtml, CommandError> {
        let console = self.r.report["console"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        if console.is_empty() {
            return section(
                "console",
                self.t(ReportKey::ConsoleTitle),
                empty(self.t(ReportKey::NoConsole))?,
            );
        }
        let mut rows = SafeHtml::default();
        for c in &console {
            let seq = c["seq"].as_u64().unwrap_or(0);
            let source = match (c["source"].as_str(), c["line"].as_i64()) {
                (Some(s), Some(l)) => format!("{s}:{l}"),
                (Some(s), None) => s.to_string(),
                _ => String::new(),
            };
            let cells = SafeHtml::join([
                td("num", SafeHtml::text(&seq.to_string()))?,
                td(
                    "num",
                    SafeHtml::text(&self.l.ms(c["tMs"].as_u64().unwrap_or(0))),
                )?,
                td("", SafeHtml::text(c["level"].as_str().unwrap_or("")))?,
                td("mono detail", self.console_message(c)?)?,
                td("mono detail", SafeHtml::text(&source))?,
                td("", self.console_step(c)?)?,
            ]);
            rows.push(&self.row(
                &format!("console-{seq}"),
                "fail",
                c["spaceId"].as_str().unwrap_or(""),
                "serious",
                "console",
                cells,
            )?);
        }
        let body = table(
            &[
                (self.t(ReportKey::ColSeq), "num"),
                (self.t(ReportKey::ColTime), "num"),
                (self.t(ReportKey::ColLevel), ""),
                (self.t(ReportKey::ColMessage), ""),
                (self.t(ReportKey::ColSource), ""),
                (self.t(ReportKey::ColStep), ""),
            ],
            rows,
        )?;
        section("console", self.t(ReportKey::ConsoleTitle), body)
    }

    fn network(&self) -> Result<SafeHtml, CommandError> {
        let network = &self.r.report["network"];
        if network["available"] != true {
            return Ok(SafeHtml::default());
        }
        let summary = &network["summary"];
        let mut body = SafeHtml::trusted("<div class=\"tiles\">");
        body.push(&fill(
            "tile",
            &[
                ("label", text(self.t(ReportKey::TotalRequests))),
                (
                    "value",
                    text(self.l.int(summary["total"].as_u64().unwrap_or(0))),
                ),
                ("detail", text("")),
            ],
        )?);
        body.push(&fill(
            "tile",
            &[
                ("label", text(self.t(ReportKey::FailedRequests))),
                (
                    "value",
                    text(
                        self.l.int(
                            self.r.report["summary"]["failedRequests"]
                                .as_u64()
                                .unwrap_or(0),
                        ),
                    ),
                ),
                ("detail", text("")),
            ],
        )?);
        body.push(&fill(
            "tile",
            &[
                ("label", text(self.t(ReportKey::ReceivedBytes))),
                (
                    "value",
                    text(self.l.bytes(summary["receivedBytes"].as_u64().unwrap_or(0))),
                ),
                ("detail", text("")),
            ],
        )?);
        body.push(&SafeHtml::trusted("</div>"));
        let failed = network["failed"].as_array().cloned().unwrap_or_default();
        if failed.is_empty() {
            body.push(&empty(self.t(ReportKey::NoFailedRequests))?);
        } else {
            let mut rows = SafeHtml::default();
            for r in &failed {
                let result = match (r["status"].as_i64(), r["error"].as_str()) {
                    (_, Some(e)) => e.to_string(),
                    (Some(s), None) => s.to_string(),
                    _ => String::new(),
                };
                let cells = SafeHtml::join([
                    td("mono", SafeHtml::text(r["method"].as_str().unwrap_or("")))?,
                    td(
                        "mono detail",
                        SafeHtml::text(r["url"].as_str().unwrap_or("")),
                    )?,
                    td("mono", SafeHtml::text(&result))?,
                    td("", SafeHtml::text(r["type"].as_str().unwrap_or("")))?,
                    td(
                        "num",
                        SafeHtml::text(&self.l.ms(r["durationMs"].as_u64().unwrap_or(0))),
                    )?,
                ]);
                rows.push(&self.row(
                    &format!("request-{}", r["id"]),
                    "fail",
                    r["spaceId"].as_str().unwrap_or(""),
                    "serious",
                    "network",
                    cells,
                )?);
            }
            body.push(&table(
                &[
                    (self.t(ReportKey::ColMethod), ""),
                    (self.t(ReportKey::ColUrl), ""),
                    (self.t(ReportKey::ColError), ""),
                    (self.t(ReportKey::ColType), ""),
                    (self.t(ReportKey::ColDuration), "num"),
                ],
                rows,
            )?);
        }
        section("network", self.t(ReportKey::NetworkTitle), body)
    }

    /// Spec 044-B (E03): replay of the recorded session. Every step, page event and console
    /// error in order, each with the last frame recorded up to it; the script moves through
    /// them by time (play/pause, previous/next, scrubber). Images are the frame gallery's own.
    fn replay(&self) -> Result<SafeHtml, CommandError> {
        let report = self.r.report;
        let mut rows: Vec<(&Value, &str)> = Vec::new();
        for (section, kind) in [
            ("steps", "step"),
            ("events", "event"),
            ("console", "console"),
        ] {
            for value in report[section].as_array().into_iter().flatten() {
                rows.push((value, kind));
            }
        }
        if rows.is_empty() {
            return section(
                "replay",
                self.t(ReportKey::ReplayTitle),
                empty(self.t(ReportKey::ReplayEmpty))?,
            );
        }
        rows.sort_by_key(|(v, _)| v["seq"].as_u64().unwrap_or(0));
        let hidden = |name: &str| {
            report["hiddenSections"]
                .as_array()
                .is_some_and(|h| h.iter().any(|s| s == name))
        };
        let frames_shown = !hidden("frames");
        let mut steps: Vec<&Value> = report["steps"].as_array().into_iter().flatten().collect();
        steps.sort_by_key(|s| s["seq"].as_u64().unwrap_or(0));
        let mut viewer = StepViewer::new(self, &steps)?;
        let mut items = SafeHtml::default();
        let mut frame = String::new();
        let mut frame_caption = String::new();
        let mut end = 0u64;
        let mut last_t = 0u64;
        for (value, kind) in &rows {
            let seq = value["seq"].as_u64().unwrap_or(0);
            // Times never go backwards on the scrubber, even if a clock did.
            let t = value["tMs"].as_u64().unwrap_or(0).max(last_t);
            last_t = t;
            end = end.max(t + value["durationMs"].as_u64().unwrap_or(0));
            // Spec 050 (V02): the frame before this event is the last one recorded earlier.
            let before = frame.clone();
            let before_caption = frame_caption.clone();
            if let Some(id) = value["frame"].as_str()
                && frames_shown
                && self.image_src(id).is_some()
            {
                frame = id.to_string();
                frame_caption = format!(
                    "{} #{} · {}",
                    self.t(ReportKey::FrameCaption),
                    seq,
                    value["op"].as_str().unwrap_or("")
                );
            }
            let (op, detail, badge_html, class) = match *kind {
                "step" => {
                    let status = value["status"].as_str().unwrap_or("");
                    let mut result = badge(self.l, status)?;
                    if status != "pass" {
                        result.push(&SafeHtml::text(&format!(
                            " {}",
                            value["code"].as_str().unwrap_or("")
                        )));
                    }
                    (
                        value["op"].as_str().unwrap_or("").to_string(),
                        replay_args(&value["args"]),
                        result,
                        if status == "fail" {
                            "rp-fail"
                        } else {
                            "rp-step"
                        },
                    )
                }
                "console" => (
                    format!("console.{}", value["level"].as_str().unwrap_or("error")),
                    json_text(&value["message"]),
                    SafeHtml::default(),
                    "rp-fail",
                ),
                _ => (
                    value["kind"].as_str().unwrap_or("").to_string(),
                    replay_event(&value["data"]),
                    SafeHtml::default(),
                    "rp-event",
                ),
            };
            // Spec 050 (V03/V04): which page, network and console blocks this event shows,
            // and a `#paso-N` link on every step.
            let keys = viewer.keys(seq)?;
            let link = if *kind == "step" {
                fill(
                    "replay_link",
                    &[
                        ("seq", text(seq.to_string())),
                        ("label", text(self.t(ReportKey::ReplayStepLink))),
                    ],
                )?
            } else {
                SafeHtml::default()
            };
            items.push(&fill(
                "replay_item",
                &[
                    ("seq", text(seq.to_string())),
                    ("class", text(class)),
                    ("t", text(t.to_string())),
                    ("frame", text(frame.clone())),
                    ("caption", text(frame_caption.clone())),
                    ("kind", text(*kind)),
                    ("before", text(before)),
                    ("before_caption", text(before_caption)),
                    ("page", text(keys.page)),
                    ("page_note", text(keys.page_note)),
                    ("net", text(keys.net)),
                    ("con", text(keys.con)),
                    (
                        "time",
                        text(format!("{} s", self.l.decimal(t as f64 / 1000.0))),
                    ),
                    ("op", text(op)),
                    ("badge", html(badge_html)),
                    ("link", html(link)),
                    ("detail", text(detail)),
                ],
            )?);
        }
        let body = fill(
            "replay",
            &[
                ("intro", text(self.t(ReportKey::ReplayIntro))),
                ("keys", text(self.t(ReportKey::ReplayKeys))),
                ("before", text(self.t(ReportKey::ReplayBefore))),
                ("after", text(self.t(ReportKey::ReplayAfter))),
                ("no_before", text(self.t(ReportKey::ReplayNoBefore))),
                ("details", text(self.t(ReportKey::ReplayDetails))),
                ("tab_page", text(self.t(ReportKey::TabPage))),
                ("tab_network", text(self.t(ReportKey::TabNetwork))),
                ("tab_console", text(self.t(ReportKey::TabConsole))),
                ("pages", html(viewer.pages)),
                ("networks", html(viewer.networks)),
                ("consoles", html(viewer.consoles)),
                ("end", text(end.max(last_t).to_string())),
                ("no_frame", text(self.t(ReportKey::ReplayNoFrame))),
                ("controls", text(self.t(ReportKey::ReplayControls))),
                ("prev", text(self.t(ReportKey::ReplayPrev))),
                ("play", text(self.t(ReportKey::ReplayPlay))),
                ("pause", text(self.t(ReportKey::ReplayPause))),
                ("next", text(self.t(ReportKey::ReplayNext))),
                ("speed", text(self.t(ReportKey::ReplaySpeed))),
                ("time", text(self.t(ReportKey::ReplayTime))),
                ("count", text(rows.len().to_string())),
                ("items", html(items)),
            ],
        )?;
        section("replay", self.t(ReportKey::ReplayTitle), body)
    }

    /// Spec 044-B (E03): the session promoted to a repeatable case, as Gherkin in the
    /// report's language and as a typed plan, with what needs review. Text only.
    fn case(&self) -> Result<SafeHtml, CommandError> {
        let report = self.r.report;
        let case = &report["case"];
        if !case.is_object() {
            return if report["steps"].as_array().is_none_or(Vec::is_empty) {
                Ok(SafeHtml::default())
            } else {
                section(
                    "case",
                    self.t(ReportKey::CaseTitle),
                    empty(self.t(ReportKey::CaseNone))?,
                )
            };
        }
        let mut rows = SafeHtml::default();
        for step in case["steps"].as_array().into_iter().flatten() {
            let status = step["status"].as_str().unwrap_or("");
            if status == "ok" {
                continue;
            }
            let shown = if status == "unsupported" && step["gherkin"].is_null() {
                "unsupported"
            } else {
                status
            };
            let cells = SafeHtml::join([
                td("num", SafeHtml::text(&step["seq"].to_string()))?,
                td("mono", SafeHtml::text(step["op"].as_str().unwrap_or("")))?,
                td("", badge(self.l, shown)?)?,
                td(
                    "",
                    SafeHtml::text(&case_reason_text(
                        self.l,
                        step["reason"].as_str().unwrap_or(""),
                    )),
                )?,
            ]);
            rows.push(&fill("plain_row", &[("cells", html(cells))])?);
        }
        let notes = if rows.is_empty() {
            SafeHtml::default()
        } else {
            SafeHtml::join([
                SafeHtml::trusted("<h3>"),
                SafeHtml::text(self.t(ReportKey::CaseNotes)),
                SafeHtml::trusted("</h3>"),
                table(
                    &[
                        (self.t(ReportKey::ColSeq), "num"),
                        (self.t(ReportKey::ColAction), ""),
                        (self.t(ReportKey::ColStatus), ""),
                        (self.t(ReportKey::ColReason), ""),
                    ],
                    rows,
                )?,
            ])
        };
        let until = case["source"]["untilSeq"].as_u64().unwrap_or(0);
        let secrets: String = case["secrets"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|s| s["name"].as_str())
            .map(|n| format!(" --secret {n}=…"))
            .collect();
        let run = format!(
            "nautaz gherkin promote timeline.json --until {until} --locale {} --out-dir case\nnautaz gherkin case/case.feature{secrets}",
            self.l.code()
        );
        // Spec 050 (D3): the same case as an `@playwright/test` file, with a Copy button.
        let spec = if self.spec {
            let export = case_playwright(case);
            let copy = fill(
                "copy",
                &[
                    ("target", text("case-spec")),
                    ("done", text(self.t(ReportKey::Copied))),
                    ("label", text(self.t(ReportKey::Copy))),
                ],
            )?;
            fill(
                "case_spec",
                &[
                    ("label", text(self.t(ReportKey::CaseSpec))),
                    ("intro", text(self.t(ReportKey::CaseSpecIntro))),
                    ("copy", html(copy)),
                    ("spec", text(export.text)),
                ],
            )?
        } else {
            SafeHtml::join([
                SafeHtml::trusted("<h3>"),
                SafeHtml::text(self.t(ReportKey::CaseSpec)),
                SafeHtml::trusted("</h3>"),
                fill(
                    "notice_info",
                    &[("text", text(self.t(ReportKey::CaseSpecOmitted)))],
                )?,
            ])
        };
        let body = fill(
            "case",
            &[
                ("intro", text(self.t(ReportKey::CaseIntro))),
                ("source_label", text(self.t(ReportKey::CaseSource))),
                ("from", text(case["source"]["fromSeq"].to_string())),
                ("until", text(until.to_string())),
                ("notes", html(notes)),
                ("feature_label", text(self.t(ReportKey::CaseFeature))),
                ("feature", text(case_feature(case, self.l))),
                ("plan_label", text(self.t(ReportKey::CasePlan))),
                (
                    "plan",
                    text(serde_json::to_string_pretty(&case["plan"]).unwrap_or_default()),
                ),
                ("run_label", text(self.t(ReportKey::CaseRun))),
                ("run", text(run)),
                ("spec", html(spec)),
            ],
        )?;
        section("case", self.t(ReportKey::CaseTitle), body)
    }

    fn frames(&self) -> Result<SafeHtml, CommandError> {
        if self.r.report["hiddenSections"]
            .as_array()
            .is_some_and(|h| h.iter().any(|s| s == "frames"))
        {
            return Ok(SafeHtml::default());
        }
        let mut gallery = SafeHtml::trusted("<div class=\"gallery\">");
        let mut any = false;
        for step in self.r.report["steps"].as_array().into_iter().flatten() {
            if let Some(id) = step["frame"].as_str() {
                any = true;
                let caption = format!(
                    "{} #{} · {}",
                    self.t(ReportKey::FrameCaption),
                    step["seq"],
                    step["op"].as_str().unwrap_or("")
                );
                gallery.push(&self.image(id, &caption)?);
            }
        }
        gallery.push(&SafeHtml::trusted("</div>"));
        let body = if any {
            SafeHtml::join([
                fill(
                    "notice",
                    &[("text", text(self.t(ReportKey::VisualNotRedacted)))],
                )?,
                gallery,
            ])
        } else {
            empty(self.t(ReportKey::NoFrames))?
        };
        section("frames", self.t(ReportKey::FramesTitle), body)
    }

    fn conditions(&self) -> Result<SafeHtml, CommandError> {
        let report = self.r.report;
        let env = &report["environment"];
        let cond = &report["conditions"];
        let emulation = match cond["emulation"].as_object() {
            Some(map) if map.values().any(|v| !v.is_null()) => {
                let kept: serde_json::Map<String, Value> = map
                    .iter()
                    .filter(|(_, v)| !v.is_null())
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
                Value::Object(kept).to_string()
            }
            _ => self.t(ReportKey::NoEmulation).to_string(),
        };
        let network = match &cond["network"] {
            Value::Null => self.t(ReportKey::RealNetwork).to_string(),
            other => other.to_string(),
        };
        let os = [
            &env["os"]["platform"],
            &env["os"]["arch"],
            &env["os"]["release"],
        ]
        .iter()
        .filter_map(|v| v.as_str())
        .collect::<Vec<_>>()
        .join(" ");
        let spaces: Vec<&str> = report["spaces"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let rows_data = [
            (ReportKey::Product, product_label(env)),
            (ReportKey::Engine, engine_label(env)),
            (ReportKey::OperatingSystem, os),
            (ReportKey::Viewport, viewport_label(&cond["viewport"])),
            (
                ReportKey::DevicePixelRatio,
                cond["viewport"]["dpr"]
                    .as_f64()
                    .map(|d| self.l.decimal(d))
                    .unwrap_or_default(),
            ),
            (ReportKey::Emulation, emulation),
            (ReportKey::NetworkConditions, network),
            (ReportKey::Spaces, spaces.join(", ")),
        ];
        let mut rows = SafeHtml::default();
        for (key, value) in rows_data {
            let cells = SafeHtml::join([
                td("", SafeHtml::text(self.t(key)))?,
                td("mono detail", SafeHtml::text(&value))?,
            ]);
            rows.push(&fill("plain_row", &[("cells", html(cells))])?);
        }
        section(
            "conditions",
            self.t(ReportKey::ConditionsTitle),
            table(&[(self.t(ReportKey::ColDetails), ""), ("", "")], rows)?,
        )
    }

    fn tiles(&self) -> Result<SafeHtml, CommandError> {
        let s = &self.r.report["summary"];
        let g = |k: &str| s[k].as_u64().unwrap_or(0);
        let open: u64 = REPORT_SEVERITIES
            .iter()
            .map(|sev| s["findingsBySeverity"][*sev].as_u64().unwrap_or(0))
            .sum();
        let mut out = SafeHtml::default();
        for (label, value, detail) in [
            (
                ReportKey::StepsCount,
                g("steps"),
                format!(
                    "{}: {}",
                    self.t(ReportKey::FailedSteps),
                    self.l.int(g("failedSteps"))
                ),
            ),
            (
                ReportKey::AssertionsCount,
                g("assertions"),
                format!(
                    "{}: {}",
                    self.t(ReportKey::AssertionsFailed),
                    self.l.int(g("failedAssertions"))
                ),
            ),
            (
                ReportKey::FindingsCount,
                g("findings"),
                format!(
                    "{}: {}",
                    self.t(ReportKey::FindingsFailed),
                    self.l.int(open)
                ),
            ),
            (ReportKey::ConsoleErrors, g("consoleErrors"), String::new()),
            (
                ReportKey::FailedRequests,
                g("failedRequests"),
                String::new(),
            ),
            (ReportKey::AttachmentsCount, g("attachments"), String::new()),
        ] {
            out.push(&fill(
                "tile",
                &[
                    ("label", text(self.t(label))),
                    ("value", text(self.l.int(value))),
                    ("detail", text(detail)),
                ],
            )?);
        }
        Ok(out)
    }

    fn options(&self) -> Result<(SafeHtml, SafeHtml, SafeHtml), CommandError> {
        let report = self.r.report;
        let mut spaces = BTreeSet::new();
        let mut severities = BTreeSet::new();
        let mut types = BTreeSet::new();
        for (section, kind) in [
            ("steps", "step"),
            ("events", "event"),
            ("assertions", "assertion"),
            ("findings", "finding"),
            ("console", "console"),
        ] {
            for row in report[section].as_array().into_iter().flatten() {
                if let Some(space) = row["spaceId"].as_str().filter(|s| !s.is_empty()) {
                    spaces.insert(space.to_string());
                }
                types.insert(kind);
                let severity = match kind {
                    "finding" => row["impact"].as_str().unwrap_or("info"),
                    "console" => "serious",
                    "event" => "info",
                    _ => row_severity(row["status"].as_str().unwrap_or("")),
                };
                severities.insert(severity_rank(severity));
            }
        }
        if !report["network"]["failed"]
            .as_array()
            .is_none_or(Vec::is_empty)
        {
            types.insert("network");
            severities.insert(severity_rank("serious"));
        }
        if !report["scenarios"].as_array().is_none_or(Vec::is_empty) {
            types.insert("step");
        }
        let opt = |value: &str, label: &str| {
            fill("option", &[("value", text(value)), ("label", text(label))])
        };
        let mut space_html = SafeHtml::default();
        for s in &spaces {
            space_html.push(&opt(s, s)?);
        }
        let mut sev_html = SafeHtml::default();
        for rank in &severities {
            if let Some(sev) = REPORT_SEVERITIES.get(*rank) {
                sev_html.push(&opt(sev, report_severity_label(self.l, sev))?);
            }
        }
        let mut type_html = SafeHtml::default();
        for kind in REPORT_ROW_TYPES {
            if types.contains(kind) {
                type_html.push(&opt(kind, report_type_label(self.l, kind))?);
            }
        }
        Ok((space_html, sev_html, type_html))
    }

    fn coverage(&self) -> Result<(SafeHtml, SafeHtml), CommandError> {
        let mut notes = SafeHtml::default();
        for n in self.r.report["coverage"]["notes"]
            .as_array()
            .into_iter()
            .flatten()
        {
            let line = report_note_text(
                self.l,
                n["code"].as_str().unwrap_or(""),
                n["count"].as_u64().unwrap_or(0),
            );
            notes.push(&fill("note_item", &[("text", text(line))])?);
        }
        notes.push(&fill(
            "note_item",
            &[("text", text(self.t(ReportKey::VisualNotRedacted)))],
        )?);
        let mut selection = SafeHtml::default();
        let hidden: Vec<&str> = self.r.report["hiddenSections"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        if !hidden.is_empty() {
            selection.push(&fill(
                "empty",
                &[(
                    "text",
                    text(format!(
                        "{}: {}",
                        self.t(ReportKey::HiddenSections),
                        hidden.join(", ")
                    )),
                )],
            )?);
        }
        let excluded: Vec<&str> = self.r.manifest["excluded"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        if !excluded.is_empty() {
            selection.push(&fill(
                "empty",
                &[(
                    "text",
                    text(format!(
                        "{}: {}",
                        self.t(ReportKey::ExcludedItems),
                        excluded.join(", ")
                    )),
                )],
            )?);
        }
        Ok((notes, selection))
    }
}

fn viewport_label(viewport: &Value) -> String {
    match (viewport["width"].as_u64(), viewport["height"].as_u64()) {
        (Some(w), Some(h)) => {
            let dpr = viewport["dpr"].as_f64().unwrap_or(1.0);
            let dpr = format!("{dpr}");
            format!("{w} × {h} @{dpr}x")
        }
        _ => String::new(),
    }
}

fn product_label(env: &Value) -> String {
    format!(
        "{} {}",
        env["product"]["name"].as_str().unwrap_or("Nautaz Browser"),
        env["product"]["version"].as_str().unwrap_or("")
    )
    .trim()
    .to_string()
}

fn engine_label(env: &Value) -> String {
    let one = |engine: &Value| {
        let cef = engine["cef"].as_str();
        match (engine["chromium"].as_str(), engine["name"].as_str()) {
            (Some(chromium), _) => match cef {
                Some(cef) => format!("Chromium {chromium} (CEF {cef})"),
                None => format!("Chromium {chromium}"),
            },
            // Spec 056 (M07): the engines of a run, by name, version and build.
            (None, Some(name)) if name != "cef" => {
                let version = engine["version"].as_str().unwrap_or_default();
                match engine["build"].as_str() {
                    Some(build) => format!("{name} {version} ({build})"),
                    None => format!("{name} {version}").trim_end().to_owned(),
                }
            }
            _ => String::new(),
        }
    };
    match env["engines"].as_array() {
        Some(engines) => engines.iter().map(one).collect::<Vec<_>>().join(", "),
        None => one(&env["engine"]),
    }
}

fn fonts_css() -> String {
    format!(
        "/* Manrope (SIL Open Font License 1.1, Copyright The Manrope Project Authors), embedded. */\n@font-face{{font-family:Manrope;font-weight:400;src:url(data:font/ttf;base64,{}) format(\"truetype\")}}\n@font-face{{font-family:Manrope;font-weight:600 700;src:url(data:font/ttf;base64,{}) format(\"truetype\")}}",
        crate::base64_encode(MANROPE_REGULAR),
        crate::base64_encode(MANROPE_BOLD)
    )
}

fn svg_uri(svg: &str) -> String {
    format!(
        "data:image/svg+xml;base64,{}",
        crate::base64_encode(svg.as_bytes())
    )
}

/// Render the report page.
pub fn render_report_html(r: &ReportRender<'_>) -> Result<String, CommandError> {
    // Spec 050 (D3): the `.spec.ts` of the case only while the page stays within
    // `maxHtmlBytes`; otherwise the section says it was left out and how to write it.
    let page = render_page(r, true)?;
    match r.manifest["maxHtmlBytes"].as_u64() {
        Some(max) if page.len() as u64 > max && r.report["case"].is_object() => {
            render_page(r, false)
        }
        _ => Ok(page),
    }
}

fn render_page(r: &ReportRender<'_>, spec: bool) -> Result<String, CommandError> {
    let p = Page {
        r,
        l: r.locale,
        spec,
    };
    let report = r.report;
    let brand = r.brand;
    let env = &report["environment"];
    let version = env["product"]["version"].as_str().unwrap_or("").to_string();
    let hidden = |s: &str| {
        report["hiddenSections"]
            .as_array()
            .is_some_and(|h| h.iter().any(|x| x == s))
    };
    // Header: issuer logo, else the Nautaz symbol (positive, with the negative for dark).
    let issuer_mark = match brand.issuer.as_ref().and_then(|i| i.logo.as_ref()) {
        Some(logo) => fill(
            "logo",
            &[
                ("src", text(logo.data_uri())),
                (
                    "alt",
                    text(brand.issuer.as_ref().map_or("", |i| i.name.as_str())),
                ),
            ],
        )?,
        None if !brand.custom || brand.issuer.is_none() => {
            let dark = if brand.dark.is_some() {
                fill(
                    "mark_dark",
                    &[("src", text(svg_uri(NAUTAZ_SYMBOL_INVERSE_SVG)))],
                )?
            } else {
                SafeHtml::default()
            };
            fill(
                "mark",
                &[
                    ("light", text(svg_uri(NAUTAZ_SYMBOL_SVG))),
                    ("dark", html(dark)),
                ],
            )?
        }
        None => SafeHtml::default(),
    };
    let issuer_line = match &brand.issuer {
        Some(issuer) => fill(
            "issuer_line",
            &[
                ("label", text(p.t(ReportKey::IssuedBy))),
                ("name", text(issuer.name.clone())),
                (
                    "url",
                    text(
                        issuer
                            .url
                            .as_ref()
                            .map(|u| format!(" · {u}"))
                            .unwrap_or_default(),
                    ),
                ),
            ],
        )?,
        None => SafeHtml::text(&format!("Nautaz Browser {version}")),
    };
    let recipient_block = match &brand.recipient {
        Some(recipient) => {
            let logo = match &recipient.logo {
                Some(logo) => fill(
                    "logo",
                    &[
                        ("src", text(logo.data_uri())),
                        ("alt", text(recipient.name.clone())),
                    ],
                )?,
                None => SafeHtml::default(),
            };
            fill(
                "recipient",
                &[
                    ("label", text(p.t(ReportKey::PreparedFor))),
                    ("logo", html(logo)),
                    ("name", text(recipient.name.clone())),
                ],
            )?
        }
        None => SafeHtml::default(),
    };
    let time = &report["time"];
    let started = p.l.datetime(time["startedAtMs"].as_u64().unwrap_or(0));
    let stopped = match time["stoppedAtMs"].as_u64() {
        Some(ms) => p.l.datetime(ms),
        None => p.t(ReportKey::StillRecording).to_string(),
    };
    let profile = match report["profile"].as_str() {
        Some("full") => p.t(ReportKey::ProfileFull),
        _ => p.t(ReportKey::ProfileShare),
    };
    let redactions = r.manifest["redaction"]["count"].as_u64().unwrap_or(0);
    let branding_notice = if brand.warnings.is_empty() {
        SafeHtml::default()
    } else {
        fill(
            "notice",
            &[(
                "text",
                text(
                    p.t(ReportKey::BrandingAdjusted)
                        .replace("{n}", &p.l.int(brand.warnings.len() as u64)),
                ),
            )],
        )?
    };
    let (space_options, severity_options, type_options) = p.options()?;
    let charts = if hidden("charts") {
        SafeHtml::default()
    } else {
        p.charts()?
    };
    let conditions = if hidden("conditions") {
        SafeHtml::default()
    } else {
        p.conditions()?
    };
    let steps = if hidden("steps") {
        SafeHtml::default()
    } else {
        p.steps()?
    };
    let assertions = if hidden("assertions") {
        SafeHtml::default()
    } else {
        p.assertions()?
    };
    let findings = if hidden("findings") {
        SafeHtml::default()
    } else {
        p.findings()?
    };
    let console = if hidden("console") {
        SafeHtml::default()
    } else {
        p.console()?
    };
    let network = if hidden("network") {
        SafeHtml::default()
    } else {
        p.network()?
    };
    let replay = if hidden("replay") {
        SafeHtml::default()
    } else {
        p.replay()?
    };
    let case = if hidden("case") {
        SafeHtml::default()
    } else {
        p.case()?
    };
    let diagnostics = if hidden("diagnostics") {
        SafeHtml::default()
    } else {
        p.diagnostics()?
    };
    let scenarios = p.scenarios()?;
    let frames = p.frames()?;
    let mut toc = SafeHtml::default();
    for (id, key, present) in [
        ("summary", ReportKey::SummaryTitle, true),
        ("charts", ReportKey::ChartsTitle, !charts.is_empty()),
        (
            "conditions",
            ReportKey::ConditionsTitle,
            !conditions.is_empty(),
        ),
        (
            "scenarios",
            ReportKey::ScenariosTitle,
            !scenarios.is_empty(),
        ),
        ("steps", ReportKey::StepsTitle, !steps.is_empty()),
        ("replay", ReportKey::ReplayTitle, !replay.is_empty()),
        (
            "assertions",
            ReportKey::AssertionsTitle,
            !assertions.is_empty(),
        ),
        ("findings", ReportKey::FindingsTitle, !findings.is_empty()),
        ("case", ReportKey::CaseTitle, !case.is_empty()),
        ("console", ReportKey::ConsoleTitle, !console.is_empty()),
        ("network", ReportKey::NetworkTitle, !network.is_empty()),
        (
            "diagnostics",
            ReportKey::DiagnosticsTitle,
            !diagnostics.is_empty(),
        ),
        ("frames", ReportKey::FramesTitle, !frames.is_empty()),
        ("coverage", ReportKey::CoverageTitle, true),
    ] {
        if present {
            toc.push(&fill(
                "toc_item",
                &[("id", text(id)), ("title", text(p.t(key)))],
            )?);
        }
    }
    let (coverage_notes, selection_notes) = p.coverage()?;
    let row_count: usize = ["steps", "events", "findings", "console"]
        .iter()
        .map(|s| report[*s].as_array().map_or(0, Vec::len))
        .sum::<usize>()
        + report["assertions"].as_array().map_or(0, Vec::len)
        + report["network"]["failed"].as_array().map_or(0, Vec::len)
        + report["diagnostics"]["waterfall"]["requests"]
            .as_array()
            .map_or(0, Vec::len)
        + report["scenarios"].as_array().map_or(0, Vec::len);
    let palette_dark = match &brand.dark {
        Some(dark) => format!(
            "@media (prefers-color-scheme: dark){{:root{{{}}}.brand .sym-light{{display:none}}.brand .sym-dark{{display:inline}}}}",
            dark.css_vars()
        ),
        None => String::new(),
    };
    let custom_footer = match &brand.footer {
        Some(footer) => SafeHtml::join([
            SafeHtml::trusted("<p>"),
            SafeHtml::text(footer),
            SafeHtml::trusted("</p>"),
        ]),
        None => SafeHtml::default(),
    };
    let viewport = viewport_label(&report["conditions"]["viewport"]);
    let page = render_template_with(
        PAGE,
        &[
            ("lang", text(r.locale.code())),
            ("csp", text(report_csp(r.assets))),
            ("product_version", text(version.clone())),
            ("run_id", text(report["runId"].as_str().unwrap_or(""))),
            ("fonts_css", html(SafeHtml::trusted(fonts_css()))),
            (
                "palette_light",
                html(SafeHtml::trusted(brand.light.css_vars())),
            ),
            ("palette_dark", html(SafeHtml::trusted(palette_dark))),
            ("css", html(SafeHtml::trusted(CSS))),
            ("issuer_mark", html(issuer_mark)),
            ("issuer_line", html(issuer_line)),
            ("recipient_block", html(recipient_block)),
            ("started", text(started)),
            ("stopped", text(stopped)),
            (
                "duration",
                text(p.l.ms(time["durationMs"].as_u64().unwrap_or(0))),
            ),
            ("product", text(product_label(env))),
            ("engine", text(engine_label(env))),
            ("viewport", text(viewport)),
            ("profile", text(profile)),
            (
                "redaction_banner",
                text(
                    p.t(ReportKey::RedactionApplied)
                        .replace("{n}", &p.l.int(redactions))
                        + ".",
                ),
            ),
            ("branding_notice", html(branding_notice)),
            ("toc", html(toc)),
            ("tiles", html(p.tiles()?)),
            (
                "outcome_chart",
                html(if hidden("charts") {
                    SafeHtml::default()
                } else {
                    p.outcome()?
                }),
            ),
            ("space_options", html(space_options)),
            ("severity_options", html(severity_options)),
            ("type_options", html(type_options)),
            ("row_count", text(row_count.to_string())),
            ("charts_section", html(charts)),
            ("conditions_section", html(conditions)),
            ("scenarios_section", html(scenarios)),
            ("steps_section", html(steps)),
            ("replay_section", html(replay)),
            ("assertions_section", html(assertions)),
            ("findings_section", html(findings)),
            ("case_section", html(case)),
            ("console_section", html(console)),
            ("network_section", html(network)),
            ("diagnostics_section", html(diagnostics)),
            ("frames_section", html(frames)),
            ("coverage_notes", html(coverage_notes)),
            ("selection_notes", html(selection_notes)),
            ("custom_footer", html(custom_footer)),
            (
                "attachments_hash",
                text(report["hashes"]["attachments"].as_str().unwrap_or("")),
            ),
            (
                "manifest_hash",
                text(r.manifest["manifestHash"].as_str().unwrap_or("")),
            ),
            ("script", html(SafeHtml::trusted(REPORT_SCRIPT))),
        ],
        &|name| {
            name.strip_prefix("t_")
                .and_then(ReportKey::from_snake)
                .map(|key| Slot::Text(r.locale.text(key).to_string()))
        },
    )?;
    Ok(page.into_string())
}

/// Spec 044-B: a step's arguments for the replay list, without the lease token.
fn replay_args(args: &Value) -> String {
    let mut args = args.clone();
    if let Some(map) = args.as_object_mut() {
        map.remove("lease");
        map.retain(|_, v| !v.is_null());
    }
    json_text(&args)
}

/// Spec 044-B: a page event in a few words (`commit · Sign in · http://…`) instead of JSON.
fn replay_event(data: &Value) -> String {
    let words: Vec<&str> = [
        "type", "action", "level", "title", "url", "message", "state", "name",
    ]
    .iter()
    .filter_map(|key| data[*key].as_str())
    .filter(|text| !text.is_empty())
    .collect();
    if words.is_empty() {
        let mut data = data.clone();
        if let Some(map) = data.as_object_mut() {
            map.remove("atMs");
        }
        json_text(&data)
    } else {
        words.join(" · ")
    }
}

#[path = "render_diag.rs"]
mod render_diag;

#[path = "render_viewer.rs"]
mod render_viewer;
use render_viewer::StepViewer;

#[cfg(test)]
#[path = "render_tests.rs"]
mod tests;
