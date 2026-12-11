//! Spec 044-C (E06): the «Diagnostics» section of the report page — network waterfall,
//! step ↔ request ↔ console correlation, lab metrics of the run and the comparison with
//! another run — plus the Gherkin suite rows (retries and evidence links).

use super::*;
use serde_json::Value;

/// A relative link to a file next to the report (`cell/evidence/report.html`); anything
/// else (absolute paths, `..`, URLs) stays text.
pub(super) fn relative_link(path: &str) -> Option<&str> {
    is_safe_bundle_path(path).then_some(path)
}

fn reason_text(l: ReportLocale, reason: &str) -> String {
    let key = match reason {
        "notMeasured" => ReportKey::ReasonNotMeasured,
        "noTrace" => ReportKey::ReasonNoTrace,
        "notReported" | "not reported" => ReportKey::ReasonNotReported,
        "no interaction" => ReportKey::ReasonNoInteraction,
        "crossOriginNoTiming" => ReportKey::ReasonCrossOrigin,
        "noResourceTiming" => ReportKey::ReasonNoResourceTiming,
        "navigationNotInResourceTiming" => ReportKey::ReasonNavigation,
        other => return other.to_string(),
    };
    l.text(key).to_string()
}

fn metric_label(l: ReportLocale, name: &str) -> String {
    match name {
        "ttfb" => "TTFB".into(),
        "fcp" => "FCP".into(),
        "lcp" => "LCP".into(),
        "cls" => "CLS".into(),
        "inp" => "INP".into(),
        "domContentLoaded" => "DOMContentLoaded".into(),
        "load" => l.text(ReportKey::MetricLoad).into(),
        "totalBlockingTime" => l.text(ReportKey::MetricTbt).into(),
        "longTasks" => l.text(ReportKey::MetricLongTasks).into(),
        "layoutShifts" => l.text(ReportKey::MetricLayoutShifts).into(),
        other => other.into(),
    }
}

fn metric_value(l: ReportLocale, value: &Value, unit: &str) -> String {
    match value.as_f64() {
        None => "—".into(),
        Some(v) => match unit {
            "ms" => l.ms(v.round().max(0.0) as u64),
            "score" => {
                let text = format!("{v:.3}");
                if l == ReportLocale::Es {
                    text.replace('.', ",")
                } else {
                    text
                }
            }
            _ => l.int(v.round().max(0.0) as u64),
        },
    }
}

fn signed(l: ReportLocale, value: &Value, unit: &str) -> String {
    match value.as_f64() {
        None => "—".into(),
        Some(v) => {
            let sign = if v > 0.0 {
                "+"
            } else if v < 0.0 {
                "−"
            } else {
                "±"
            };
            format!(
                "{sign}{}",
                metric_value(l, &serde_json::json!(v.abs()), unit)
            )
        }
    }
}

/// Path of a URL for the waterfall labels (`/slow.js`); the full URL is in the table.
/// Spec 051: how a finding or an attribution names its element (selector, else role and
/// accessible name; never the session ref).
fn element_label(element: &Value) -> String {
    if let Some(selector) = element["selector"].as_str() {
        return selector.to_string();
    }
    match (element["role"].as_str(), element["name"].as_str()) {
        (Some(role), Some(name)) if !name.is_empty() => format!("{role} \u{201c}{name}\u{201d}"),
        (Some(role), _) => role.to_string(),
        (None, Some(name)) => name.to_string(),
        _ => String::new(),
    }
}

/// Spec 051: `file:line:column` of a stack frame (original position first when resolved).
fn frame_text(locale: ReportLocale, frame: &Value) -> String {
    let at = |url: &Value, line: &Value, column: &Value| {
        format!(
            "{}:{}:{}",
            url.as_str().unwrap_or(""),
            line.as_u64().unwrap_or(0),
            column.as_u64().unwrap_or(0)
        )
    };
    let function = frame["function"]
        .as_str()
        // The protocol writes `(anonymous)` (stack_trace.rs); the report says it in its language.
        .filter(|f| !f.is_empty() && *f != "(anonymous)")
        .unwrap_or(locale.text(ReportKey::AnonymousFunction));
    let original = &frame["original"];
    if original.is_object() {
        let name = original["name"].as_str().unwrap_or(function);
        format!(
            "{name} \u{2014} {} ({})",
            at(&original["source"], &original["line"], &original["column"]),
            at(&frame["url"], &frame["line"], &frame["column"])
        )
    } else {
        let mut text = format!(
            "{function} \u{2014} {}",
            at(&frame["url"], &frame["line"], &frame["column"])
        );
        if let Some(reason) = frame["unresolved"].as_str() {
            text.push_str(&format!(" [{reason}]"));
        }
        text
    }
}

fn short_url(url: &str) -> String {
    match url.split_once("://") {
        Some((_, rest)) => match rest.find('/') {
            Some(i) => rest[i..].to_string(),
            None => rest.to_string(),
        },
        None => url.to_string(),
    }
}

impl Page<'_> {
    fn step_link(&self, seq: &Value) -> Result<SafeHtml, CommandError> {
        match seq.as_u64() {
            Some(seq) => fill(
                "anchor",
                &[
                    ("href", text(format!("#step-{seq}"))),
                    ("label", text(format!("#{seq}"))),
                ],
            ),
            None => Ok(SafeHtml::default()),
        }
    }

    pub(super) fn console_step(&self, row: &Value) -> Result<SafeHtml, CommandError> {
        self.step_link(&row["stepSeq"])
    }

    /// Spec 051 (E01–E03): a console message with its stack, one frame per line (original
    /// position first) and, in the `full` profile, the source lines around the throw.
    pub(super) fn console_message(&self, row: &Value) -> Result<SafeHtml, CommandError> {
        let mut out = SafeHtml::text(&json_text(&row["message"]));
        let stack = &row["stack"];
        for frame in stack["frames"].as_array().into_iter().flatten().take(12) {
            out.push(&SafeHtml::trusted("<br>\u{2003}"));
            out.push(&SafeHtml::text(&frame_text(self.l, frame)));
        }
        if let Some(snippet) = stack["frames"]
            .as_array()
            .into_iter()
            .flatten()
            .find_map(|f| f["original"]["snippet"].as_object())
        {
            let start = snippet
                .get("startLine")
                .and_then(Value::as_u64)
                .unwrap_or(1);
            let highlight = snippet
                .get("highlight")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            for (i, line) in snippet
                .get("lines")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .enumerate()
            {
                let number = start + i as u64;
                let mark = if number == highlight { "\u{203a}" } else { " " };
                out.push(&SafeHtml::trusted("<br>"));
                out.push(&SafeHtml::text(&format!(
                    "{mark} {number:>4} | {}",
                    line.as_str().unwrap_or("")
                )));
            }
        }
        Ok(out)
    }

    /// Spec 051 (I01–I04): the last `insights` reading of the run: LCP/CLS/INP
    /// attribution and the findings with evidence, estimated savings and hint.
    fn insights(&self, d: &Value) -> Result<SafeHtml, CommandError> {
        let reading = &d["insights"];
        if !reading.is_object() {
            return Ok(SafeHtml::default());
        }
        let attribution = &reading["attribution"];
        let mut rows = SafeHtml::default();
        for metric in ["lcp", "cls", "inp"] {
            let a = &attribution[metric];
            if !a.is_object() {
                continue;
            }
            let (value, element, detail) = if a["available"] == false {
                (
                    "\u{2014}".to_string(),
                    String::new(),
                    a["reason"]
                        .as_str()
                        .map_or(String::new(), |r| reason_text(self.l, r)),
                )
            } else {
                match metric {
                    "lcp" => {
                        let p = &a["phases"];
                        (
                            metric_value(self.l, &a["lcpMs"], "ms"),
                            element_label(&a["element"]),
                            format!(
                                "TTFB {} \u{b7} {} {} \u{b7} {} {} \u{b7} {} {}",
                                metric_value(self.l, &p["ttfbMs"], "ms"),
                                self.t(ReportKey::PhaseLoadDelay),
                                metric_value(self.l, &p["loadDelayMs"], "ms"),
                                self.t(ReportKey::PhaseLoadTime),
                                metric_value(self.l, &p["loadTimeMs"], "ms"),
                                self.t(ReportKey::PhaseRenderDelay),
                                metric_value(self.l, &p["renderDelayMs"], "ms"),
                            ),
                        )
                    }
                    "cls" => {
                        let first = &a["elements"][0];
                        (
                            metric_value(self.l, &a["value"], "score"),
                            element_label(&first["element"]),
                            self.t(ReportKey::ShiftCount)
                                .replace("{n}", &self.l.int(a["shiftCount"].as_u64().unwrap_or(0))),
                        )
                    }
                    _ => (
                        metric_value(self.l, &a["valueMs"], "ms"),
                        element_label(&a["target"]),
                        format!(
                            "{} \u{b7} {} {} \u{b7} {} {} \u{b7} {} {}",
                            a["event"].as_str().unwrap_or(""),
                            self.t(ReportKey::PhaseInputDelay),
                            metric_value(self.l, &a["inputDelayMs"], "ms"),
                            self.t(ReportKey::PhaseProcessing),
                            metric_value(self.l, &a["processingMs"], "ms"),
                            self.t(ReportKey::PhasePresentation),
                            metric_value(self.l, &a["presentationMs"], "ms"),
                        ),
                    ),
                }
            };
            let cells = SafeHtml::join([
                td("", SafeHtml::text(&metric_label(self.l, metric)))?,
                td("num", SafeHtml::text(&value))?,
                td("mono detail", SafeHtml::text(&element))?,
                td("detail", SafeHtml::text(&detail))?,
            ]);
            rows.push(&fill("plain_row", &[("cells", html(cells))])?);
        }
        let mut out = SafeHtml::join([
            SafeHtml::trusted("<h3>"),
            SafeHtml::text(self.t(ReportKey::InsightsTitle)),
            SafeHtml::trusted("</h3>"),
            fill("empty", &[("text", text(self.t(ReportKey::InsightsNote)))])?,
            SafeHtml::trusted("<h4>"),
            SafeHtml::text(self.t(ReportKey::AttributionTitle)),
            SafeHtml::trusted("</h4>"),
            table(
                &[
                    (self.t(ReportKey::ColMetric), ""),
                    (self.t(ReportKey::ColValue), "num"),
                    (self.t(ReportKey::ColElement), ""),
                    (self.t(ReportKey::ColDetails), ""),
                ],
                rows,
            )?,
        ]);
        let findings = reading["findings"].as_array().cloned().unwrap_or_default();
        if findings.is_empty() {
            out.push(&fill(
                "empty",
                &[("text", text(self.t(ReportKey::NoInsightFindings)))],
            )?);
            return Ok(out);
        }
        let mut rows = SafeHtml::default();
        for f in &findings {
            let mut savings = Vec::new();
            if f["estimatedSavingsMs"].is_number() {
                savings.push(metric_value(self.l, &f["estimatedSavingsMs"], "ms"));
            }
            if let Some(bytes) = f["estimatedSavingsBytes"].as_u64() {
                savings.push(self.l.bytes(bytes));
            }
            let cells = SafeHtml::join([
                td("", {
                    let rule = f["rule"].as_str().unwrap_or("");
                    SafeHtml::text(report_insight_rule_label(self.l, rule).unwrap_or(rule))
                })?,
                td(
                    "",
                    SafeHtml::text(&metric_label(self.l, f["metric"].as_str().unwrap_or(""))),
                )?,
                td("mono detail", SafeHtml::text(&element_label(&f["element"])))?,
                td("mono detail", SafeHtml::text(&json_text(&f["evidence"])))?,
                td(
                    "num",
                    SafeHtml::text(&if savings.is_empty() {
                        "\u{2014}".to_string()
                    } else {
                        savings.join(" \u{b7} ")
                    }),
                )?,
                td(
                    "detail",
                    SafeHtml::text(
                        report_insight_hint(self.l, f)
                            .unwrap_or_else(|| f["hint"].as_str().unwrap_or("")),
                    ),
                )?,
            ]);
            rows.push(&fill("plain_row", &[("cells", html(cells))])?);
        }
        out.push(&table(
            &[
                (self.t(ReportKey::ColRule), ""),
                (self.t(ReportKey::ColMetric), ""),
                (self.t(ReportKey::ColElement), ""),
                (self.t(ReportKey::ColEvidence), ""),
                (self.t(ReportKey::ColSavings), "num"),
                (self.t(ReportKey::ColHint), ""),
            ],
            rows,
        )?);
        Ok(out)
    }

    fn waterfall(&self, d: &Value) -> Result<SafeHtml, CommandError> {
        let requests = d["waterfall"]["requests"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        if requests.is_empty() {
            return empty(self.t(ReportKey::NoRequests));
        }
        let rows: Vec<WaterfallRow> = requests
            .iter()
            .take(MAX_WATERFALL_ROWS)
            .map(|r| WaterfallRow {
                label: short_url(r["url"].as_str().unwrap_or("")),
                start_ms: r["startMs"].as_f64().unwrap_or(0.0),
                duration_ms: r["durationMs"].as_f64(),
                phases: r["phases"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|p| {
                        let name = WATERFALL_PHASES
                            .iter()
                            .find(|n| p["name"] == **n)
                            .copied()?;
                        Some((
                            name,
                            p["startMs"].as_f64().unwrap_or(0.0),
                            p["durationMs"].as_f64().unwrap_or(0.0),
                        ))
                    })
                    .collect(),
                failed: r["failed"] == true,
            })
            .collect();
        let mut legend = SafeHtml::trusted("<ul class=\"legend\">");
        for (class, key) in [
            ("ph-connection", ReportKey::PhaseConnection),
            ("ph-waiting", ReportKey::PhaseWaiting),
            ("ph-download", ReportKey::PhaseDownload),
            ("nophase", ReportKey::PhaseTotal),
            ("open", ReportKey::PhaseOpen),
        ] {
            legend.push(&fill(
                "legend_item",
                &[("status", text(class)), ("label", text(self.t(key)))],
            )?);
        }
        legend.push(&fill(
            "legend_item",
            &[
                ("status", text("fail")),
                (
                    "label",
                    text(format!("✗ {}", report_status_label(self.l, "fail"))),
                ),
            ],
        )?);
        legend.push(&SafeHtml::trusted("</ul>"));
        let note = if requests.len() > MAX_WATERFALL_ROWS {
            fill(
                "empty",
                &[(
                    "text",
                    text(
                        self.t(ReportKey::WaterfallCapped)
                            .replace("{n}", &self.l.int(MAX_WATERFALL_ROWS as u64)),
                    ),
                )],
            )?
        } else {
            SafeHtml::default()
        };
        let mut table_rows = SafeHtml::default();
        for r in &requests {
            let status = if r["failed"] == true { "fail" } else { "pass" };
            let result = match (r["status"].as_i64(), r["error"].as_str()) {
                (_, Some(e)) => e.to_string(),
                (Some(s), None) => s.to_string(),
                _ => "…".into(),
            };
            let phases = match r["phases"].as_array() {
                Some(list) => list
                    .iter()
                    .map(|p| {
                        let key = match p["name"].as_str() {
                            Some("connection") => ReportKey::PhaseConnection,
                            Some("waiting") => ReportKey::PhaseWaiting,
                            _ => ReportKey::PhaseDownload,
                        };
                        format!(
                            "{}: {}",
                            self.t(key),
                            self.l
                                .ms(p["durationMs"].as_f64().unwrap_or(0.0).round() as u64)
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n"),
                None => reason_text(self.l, r["phasesReason"].as_str().unwrap_or("")),
            };
            let mut step = self.step_link(&r["stepSeq"])?;
            if r["link"] == "after" {
                step = SafeHtml::join([
                    SafeHtml::text(&format!("{} ", self.t(ReportKey::LinkAfter))),
                    step,
                ]);
            }
            let duration = match r["durationMs"].as_u64() {
                Some(d) => self.l.ms(d),
                None => self.t(ReportKey::PhaseOpen).to_string(),
            };
            let cells = SafeHtml::join([
                td("mono", SafeHtml::text(r["method"].as_str().unwrap_or("")))?,
                td(
                    "mono detail",
                    SafeHtml::text(r["url"].as_str().unwrap_or("")),
                )?,
                td("mono", SafeHtml::text(&result))?,
                td("", SafeHtml::text(r["type"].as_str().unwrap_or("")))?,
                td("", step)?,
                td(
                    "num",
                    SafeHtml::text(&self.l.ms(r["startMs"].as_u64().unwrap_or(0))),
                )?,
                td("num", SafeHtml::text(&duration))?,
                td("detail", SafeHtml::text(&phases))?,
            ]);
            table_rows.push(&self.row(
                &format!("wf-{}", r["id"]),
                if status == "fail" { "fail" } else { "" },
                self.r.report["spaces"][0].as_str().unwrap_or(""),
                row_severity(status),
                "network",
                cells,
            )?);
        }
        let table_html = table(
            &[
                (self.t(ReportKey::ColMethod), ""),
                (self.t(ReportKey::ColUrl), ""),
                (self.t(ReportKey::ColError), ""),
                (self.t(ReportKey::ColType), ""),
                (self.t(ReportKey::ColStep), ""),
                (self.t(ReportKey::ColStart), "num"),
                (self.t(ReportKey::ColDuration), "num"),
                (self.t(ReportKey::ColPhases), ""),
            ],
            table_rows,
        )?;
        // The table is the primary view here (it is filtered with the rest); the figure
        // shows the same rows on the time axis.
        Ok(SafeHtml::join([
            fill(
                "wide_figure",
                &[
                    ("id", text("chart-waterfall")),
                    ("title", text(self.t(ReportKey::WaterfallTitle))),
                    ("svg", html(waterfall_chart(&rows, self.l))),
                    ("legend", html(legend)),
                    ("note", html(note)),
                ],
            )?,
            table_html,
        ]))
    }

    fn correlation(&self, d: &Value) -> Result<SafeHtml, CommandError> {
        let rows_data = d["correlation"].as_array().cloned().unwrap_or_default();
        if rows_data.is_empty() {
            return empty(self.t(ReportKey::NoCorrelation));
        }
        let mut rows = SafeHtml::default();
        for c in &rows_data {
            let status = c["status"].as_str().unwrap_or("");
            let requests = c["requests"].as_array().map_or(0, Vec::len) as u64;
            let failed = c["failedRequests"].as_u64().unwrap_or(0);
            let mut req = SafeHtml::text(&self.l.int(requests));
            if failed > 0 {
                req.push(&SafeHtml::text(&format!(
                    " ({}: {})",
                    self.t(ReportKey::FailedRequests),
                    self.l.int(failed)
                )));
            }
            let mut console = SafeHtml::default();
            for (i, seq) in c["console"].as_array().into_iter().flatten().enumerate() {
                if i > 0 {
                    console.push(&SafeHtml::text(" "));
                }
                console.push(&fill(
                    "anchor",
                    &[
                        ("href", text(format!("#console-{seq}"))),
                        ("label", text(format!("#{seq}"))),
                    ],
                )?);
            }
            let cells = SafeHtml::join([
                td("", self.step_link(&c["seq"])?)?,
                td("mono", SafeHtml::text(c["op"].as_str().unwrap_or("")))?,
                td("", badge(self.l, status)?)?,
                td("num", req)?,
                td("", console)?,
            ]);
            rows.push(&fill("plain_row", &[("cells", html(cells))])?);
        }
        Ok(SafeHtml::join([
            SafeHtml::trusted("<h3>"),
            SafeHtml::text(self.t(ReportKey::CorrelationTitle)),
            SafeHtml::trusted("</h3>"),
            table(
                &[
                    (self.t(ReportKey::ColStep), ""),
                    (self.t(ReportKey::ColAction), ""),
                    (self.t(ReportKey::ColResult), ""),
                    (self.t(ReportKey::ColRequests), "num"),
                    (self.t(ReportKey::ColConsoleErrors), ""),
                ],
                rows,
            )?,
        ]))
    }

    fn lab(&self, d: &Value) -> Result<SafeHtml, CommandError> {
        let mut rows = SafeHtml::default();
        for m in d["lab"]["metrics"].as_array().into_iter().flatten() {
            let unit = m["unit"].as_str().unwrap_or("");
            let range = if m["available"] == true {
                format!(
                    "{} – {}",
                    metric_value(self.l, &m["min"], unit),
                    metric_value(self.l, &m["max"], unit)
                )
            } else {
                "—".into()
            };
            let cells = SafeHtml::join([
                td(
                    "",
                    SafeHtml::text(&metric_label(self.l, m["name"].as_str().unwrap_or(""))),
                )?,
                td(
                    "num",
                    SafeHtml::text(&self.l.int(m["samples"].as_u64().unwrap_or(0))),
                )?,
                td(
                    "num",
                    SafeHtml::text(&metric_value(self.l, &m["median"], unit)),
                )?,
                td("num", SafeHtml::text(&range))?,
                td(
                    "",
                    SafeHtml::text(
                        &m["reason"]
                            .as_str()
                            .map_or(String::new(), |r| reason_text(self.l, r)),
                    ),
                )?,
            ]);
            rows.push(&fill("plain_row", &[("cells", html(cells))])?);
        }
        Ok(SafeHtml::join([
            SafeHtml::trusted("<h3>"),
            SafeHtml::text(self.t(ReportKey::LabTitle)),
            SafeHtml::trusted("</h3>"),
            fill("empty", &[("text", text(self.t(ReportKey::LabNote)))])?,
            table(
                &[
                    (self.t(ReportKey::ColMetric), ""),
                    (self.t(ReportKey::ColSamples), "num"),
                    (self.t(ReportKey::ColMedian), "num"),
                    (self.t(ReportKey::ColRange), "num"),
                    (self.t(ReportKey::ColNote), ""),
                ],
                rows,
            )?,
        ]))
    }

    fn comparison(&self, cmp: &Value) -> Result<SafeHtml, CommandError> {
        if !cmp.is_object() {
            return Ok(SafeHtml::default());
        }
        let mut out = SafeHtml::join([
            SafeHtml::trusted("<h3>"),
            SafeHtml::text(self.t(ReportKey::CompareTitle)),
            SafeHtml::trusted("</h3>"),
            fill(
                "empty",
                &[(
                    "text",
                    text(
                        self.t(ReportKey::CompareIntro)
                            .replace("{base}", cmp["base"]["runId"].as_str().unwrap_or("?"))
                            .replace("{change}", cmp["change"]["runId"].as_str().unwrap_or("?")),
                    ),
                )],
            )?,
        ]);
        if cmp["conditionsKnown"] != true {
            out.push(&fill(
                "notice",
                &[("text", text(self.t(ReportKey::ConditionsUnknown)))],
            )?);
        } else if let Some(list) = cmp["conditionsDiffer"].as_array().filter(|l| !l.is_empty()) {
            let names: Vec<&str> = list.iter().filter_map(Value::as_str).collect();
            out.push(&fill(
                "notice",
                &[(
                    "text",
                    text(
                        self.t(ReportKey::ConditionsDiffer)
                            .replace("{list}", &names.join(", ")),
                    ),
                )],
            )?);
        }
        let mut rows = SafeHtml::default();
        for m in cmp["metrics"].as_array().into_iter().flatten() {
            let unit = m["unit"].as_str().unwrap_or("");
            let side = |s: &Value| {
                format!(
                    "{} (n={})",
                    metric_value(self.l, &s["median"], unit),
                    s["samples"].as_u64().unwrap_or(0)
                )
            };
            let compared = m["status"] == "compared";
            let delta = if compared {
                let pct = match m["deltaPct"].as_f64() {
                    Some(p) => format!(
                        " ({}{} %)",
                        if p > 0.0 { "+" } else { "" },
                        self.l.decimal(p)
                    ),
                    None => String::new(),
                };
                format!("{}{pct}", signed(self.l, &m["delta"], unit))
            } else {
                "—".into()
            };
            let note = if compared {
                self.t(ReportKey::Compared).to_string()
            } else {
                let side = match m["missing"].as_str() {
                    Some("both") => ReportKey::ReasonMissingBoth,
                    Some("base") => ReportKey::ReasonMissingBase,
                    _ => ReportKey::ReasonMissingChange,
                };
                format!(
                    "{} · {} · {}",
                    self.t(ReportKey::Partial),
                    self.t(side),
                    reason_text(self.l, m["reason"].as_str().unwrap_or(""))
                )
            };
            let cells = SafeHtml::join([
                td(
                    "",
                    SafeHtml::text(&metric_label(self.l, m["name"].as_str().unwrap_or(""))),
                )?,
                td("num", SafeHtml::text(&side(&m["base"])))?,
                td("num", SafeHtml::text(&side(&m["change"])))?,
                td("num", SafeHtml::text(&delta))?,
                td("", SafeHtml::text(&note))?,
            ]);
            let class = if compared { "" } else { "partial" };
            rows.push(&fill(
                "class_row",
                &[("class", text(class)), ("cells", html(cells))],
            )?);
        }
        out.push(&table(
            &[
                (self.t(ReportKey::ColMetric), ""),
                (self.t(ReportKey::ColBase), "num"),
                (self.t(ReportKey::ColThisRun), "num"),
                (self.t(ReportKey::ColDifference), "num"),
                (self.t(ReportKey::ColNote), ""),
            ],
            rows,
        )?);
        Ok(out)
    }

    pub(super) fn diagnostics(&self) -> Result<SafeHtml, CommandError> {
        let d = &self.r.report["diagnostics"];
        if !d.is_object() {
            return Ok(SafeHtml::default());
        }
        let hidden_network = self.r.report["hiddenSections"]
            .as_array()
            .is_some_and(|h| h.iter().any(|s| s == "network"));
        let mut body = fill(
            "notice_info",
            &[("text", text(self.t(ReportKey::DiagnosticsIntro)))],
        )?;
        if d["available"] == true && !hidden_network {
            body.push(&self.waterfall(d)?);
        }
        body.push(&self.correlation(d)?);
        body.push(&self.lab(d)?);
        body.push(&self.insights(d)?);
        body.push(&self.comparison(&d["comparison"])?);
        section("diagnostics", self.t(ReportKey::DiagnosticsTitle), body)
    }

    /// Spec 044-C: a scenario's earlier attempts and evidence report links.
    pub(super) fn scenario_extra(&self, s: &Value) -> Result<SafeHtml, CommandError> {
        let mut out = SafeHtml::default();
        if s["flaky"] == true {
            out.push(&SafeHtml::trusted("<p class=\"sub\">"));
            out.push(&SafeHtml::text(self.t(ReportKey::Flaky)));
            out.push(&SafeHtml::trusted("</p>"));
        }
        for r in s["retries"].as_array().into_iter().flatten() {
            out.push(&SafeHtml::trusted("<p class=\"retry\">"));
            out.push(&badge(self.l, "fail")?);
            out.push(&SafeHtml::text(&format!(
                " {} · {} · {}",
                self.t(ReportKey::AttemptN)
                    .replace("{n}", &r["attempt"].as_u64().unwrap_or(0).to_string()),
                r["failure"].as_str().unwrap_or(""),
                json_text(&r["error"])
            )));
            if let Some(path) = r["report"].as_str() {
                out.push(&SafeHtml::text(" · "));
                out.push(&self.report_link(path)?);
            }
            out.push(&SafeHtml::trusted("</p>"));
        }
        Ok(out)
    }

    pub(super) fn report_link(&self, path: &str) -> Result<SafeHtml, CommandError> {
        match relative_link(path) {
            Some(href) => fill(
                "anchor",
                &[
                    ("href", text(href)),
                    ("label", text(self.t(ReportKey::OpenReport))),
                ],
            ),
            None => Ok(SafeHtml::join([
                SafeHtml::trusted("<span class=\"mono detail\">"),
                SafeHtml::text(path),
                SafeHtml::trusted("</span>"),
            ])),
        }
    }
}
