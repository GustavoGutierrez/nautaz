//! Spec 050 (V03): the step tabs of the «Replay» section — «Page» (visible text and the
//! compact accessibility rows kept with `captureSnapshots`), «Network» (requests the
//! 044-C correlation ties to the step) and «Console» (errors after the step).
//!
//! Each piece of content is rendered once, as a hidden block with a key; every replay
//! event names the keys it shows (`data-page`, `data-net`, `data-con`), so a step without
//! its own snapshot points at the last page kept before it instead of copying it. Empty
//! tabs have their own blocks that say why. Everything is escaped text: page content is
//! never markup and never runs.

use super::*;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// The blocks an event shows, and the note over a page that an earlier step left.
pub(super) struct ViewerKeys {
    pub page: String,
    pub page_note: String,
    pub net: String,
    pub con: String,
}

pub(super) struct StepViewer<'a, 'p> {
    page: &'p Page<'a>,
    steps: &'p [&'a Value],
    requests: BTreeMap<u64, Vec<&'a Value>>,
    errors: BTreeMap<u64, Vec<&'a Value>>,
    capture_snapshots: bool,
    network_off: bool,
    console_off: bool,
    added: BTreeSet<(u8, String)>,
    pub pages: SafeHtml,
    pub networks: SafeHtml,
    pub consoles: SafeHtml,
}

fn kept(step: &Value) -> bool {
    step["snapshot"].is_object() && step["snapshot"]["dropped"].is_null()
}

/// One accessibility row as a line: `button "Pay" disabled [r12]`.
/// The visible text as one line per block: the blank lines between blocks only make the
/// tab taller.
fn compact_lines(body: &str) -> String {
    body.lines()
        .filter(|line| !line.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn ax_line(row: &Value) -> String {
    let mut line = format!(
        "{} \"{}\"",
        row["role"].as_str().unwrap_or(""),
        row["name"].as_str().unwrap_or("")
    );
    for (state, value) in row["states"].as_object().into_iter().flatten() {
        match value {
            Value::Bool(true) => line.push_str(&format!(" {state}")),
            Value::Bool(false) | Value::Null => {}
            Value::String(text) => line.push_str(&format!(" {state}={text}")),
            other => line.push_str(&format!(" {state}={other}")),
        }
    }
    if let Some(reference) = row["ref"].as_str() {
        line.push_str(&format!("  [{reference}]"));
    }
    line
}

impl<'a, 'p> StepViewer<'a, 'p> {
    pub(super) fn new(page: &'p Page<'a>, steps: &'p [&'a Value]) -> Result<Self, CommandError> {
        let report = page.r.report;
        let hidden = |name: &str| {
            report["hiddenSections"]
                .as_array()
                .is_some_and(|h| h.iter().any(|s| s == name))
        };
        let mut requests: BTreeMap<u64, Vec<&Value>> = BTreeMap::new();
        for request in report["diagnostics"]["waterfall"]["requests"]
            .as_array()
            .into_iter()
            .flatten()
        {
            if let Some(seq) = request["stepSeq"].as_u64() {
                requests.entry(seq).or_default().push(request);
            }
        }
        let mut errors: BTreeMap<u64, Vec<&Value>> = BTreeMap::new();
        for row in report["console"].as_array().into_iter().flatten() {
            if let Some(seq) = row["stepSeq"].as_u64() {
                errors.entry(seq).or_default().push(row);
            }
        }
        let mut viewer = Self {
            page,
            steps,
            requests,
            errors,
            capture_snapshots: report["capture"]["snapshots"] == true,
            network_off: hidden("network")
                || hidden("diagnostics")
                || report["diagnostics"]["available"] != true,
            console_off: hidden("console"),
            added: BTreeSet::new(),
            pages: SafeHtml::default(),
            networks: SafeHtml::default(),
            consoles: SafeHtml::default(),
        };
        // The page of every step that kept one, once.
        for step in steps.iter().filter(|s| kept(s)) {
            let seq = step["seq"].as_u64().unwrap_or(0);
            let body = viewer.page_body(&step["snapshot"])?;
            viewer.block(0, &seq.to_string(), body)?;
        }
        Ok(viewer)
    }

    fn t(&self, key: ReportKey) -> &'static str {
        self.page.t(key)
    }

    /// Add a block once (`region` 0 page, 1 network, 2 console).
    fn block(&mut self, region: u8, key: &str, body: SafeHtml) -> Result<(), CommandError> {
        if !self.added.insert((region, key.to_string())) {
            return Ok(());
        }
        let block = fill("rp_block", &[("key", text(key)), ("body", html(body))])?;
        match region {
            0 => self.pages.push(&block),
            1 => self.networks.push(&block),
            _ => self.consoles.push(&block),
        }
        Ok(())
    }

    fn reason(&mut self, region: u8, key: &str, message: String) -> Result<(), CommandError> {
        if self.added.contains(&(region, key.to_string())) {
            return Ok(());
        }
        let body = empty(&message)?;
        self.block(region, key, body)
    }

    fn page_body(&self, snapshot: &Value) -> Result<SafeHtml, CommandError> {
        let place: Vec<&str> = ["title", "url"]
            .iter()
            .filter_map(|k| snapshot[*k].as_str())
            .filter(|s| !s.is_empty())
            .collect();
        let mut notes = SafeHtml::default();
        if snapshot["textTruncated"] == true || snapshot["axTruncated"] == true {
            notes.push(&fill(
                "notice_info",
                &[("text", text(self.t(ReportKey::PageCut)))],
            )?);
        }
        let failed = |key: &str| -> Result<Option<SafeHtml>, CommandError> {
            snapshot[key]
                .as_str()
                .map(|code| empty(&format!("{} {code}", self.t(ReportKey::PageFailed))))
                .transpose()
        };
        let text_html = match (snapshot["text"].as_str(), failed("textError")?) {
            (_, Some(error)) => error,
            (Some(body), None) => fill(
                "rp_pre",
                &[
                    ("class", text("rp-text")),
                    ("body", text(compact_lines(body))),
                ],
            )?,
            (None, None) => empty(self.t(ReportKey::PageNoRows))?,
        };
        let rows: Vec<String> = snapshot["ax"]
            .as_array()
            .into_iter()
            .flatten()
            .map(ax_line)
            .collect();
        let ax_html = match failed("axError")? {
            Some(error) => error,
            None if rows.is_empty() => empty(self.t(ReportKey::PageNoRows))?,
            None => fill(
                "rp_pre",
                &[("class", text("rp-ax")), ("body", text(rows.join("\n")))],
            )?,
        };
        fill(
            "rp_page",
            &[
                ("where", text(place.join(" · "))),
                ("notes", html(notes)),
                ("text_label", text(self.t(ReportKey::PageText))),
                ("text", html(text_html)),
                ("ax_label", text(self.t(ReportKey::PageAx))),
                ("ax", html(ax_html)),
            ],
        )
    }

    fn network_body(&self, seq: u64) -> Result<SafeHtml, CommandError> {
        let l = self.page.l;
        let mut rows = SafeHtml::default();
        for r in self.requests.get(&seq).into_iter().flatten() {
            let result = match (r["status"].as_i64(), r["error"].as_str()) {
                (_, Some(e)) => e.to_string(),
                (Some(s), None) => s.to_string(),
                _ => String::new(),
            };
            let link = if r["link"] == "after" {
                self.t(ReportKey::LinkAfter)
            } else {
                self.t(ReportKey::LinkDuring)
            };
            let duration = r["durationMs"]
                .as_u64()
                .map(|d| l.ms(d))
                .unwrap_or_else(|| "–".into());
            let cells = SafeHtml::join([
                td("mono", SafeHtml::text(r["method"].as_str().unwrap_or("")))?,
                td(
                    "mono detail",
                    SafeHtml::text(r["url"].as_str().unwrap_or("")),
                )?,
                td("mono", SafeHtml::text(&result))?,
                td("", SafeHtml::text(r["type"].as_str().unwrap_or("")))?,
                td("num", SafeHtml::text(&duration))?,
                td("", SafeHtml::text(&format!("{link} #{seq}")))?,
            ]);
            let class = if r["failed"] == true { "fail" } else { "" };
            rows.push(&fill(
                "class_row",
                &[("class", text(class)), ("cells", html(cells))],
            )?);
        }
        table(
            &[
                (self.t(ReportKey::ColMethod), ""),
                (self.t(ReportKey::ColUrl), ""),
                (self.t(ReportKey::ColStatus), ""),
                (self.t(ReportKey::ColType), ""),
                (self.t(ReportKey::ColDuration), "num"),
                (self.t(ReportKey::ColStep), ""),
            ],
            rows,
        )
    }

    fn console_body(&self, seq: u64) -> Result<SafeHtml, CommandError> {
        let mut rows = SafeHtml::default();
        for c in self.errors.get(&seq).into_iter().flatten() {
            let source = match (c["source"].as_str(), c["line"].as_i64()) {
                (Some(s), Some(l)) => format!("{s}:{l}"),
                (Some(s), None) => s.to_string(),
                _ => String::new(),
            };
            let cells = SafeHtml::join([
                td("num", SafeHtml::text(&c["seq"].to_string()))?,
                td("", SafeHtml::text(c["level"].as_str().unwrap_or("")))?,
                td("mono detail", SafeHtml::text(&json_text(&c["message"])))?,
                td("mono detail", SafeHtml::text(&source))?,
            ]);
            rows.push(&fill("plain_row", &[("cells", html(cells))])?);
        }
        table(
            &[
                (self.t(ReportKey::ColSeq), "num"),
                (self.t(ReportKey::ColLevel), ""),
                (self.t(ReportKey::ColMessage), ""),
                (self.t(ReportKey::ColSource), ""),
            ],
            rows,
        )
    }

    /// The keys of the event `seq` (its step is the last one at or before it), adding the
    /// blocks they name.
    pub(super) fn keys(&mut self, seq: u64) -> Result<ViewerKeys, CommandError> {
        let Some(step) = self
            .steps
            .iter()
            .rev()
            .find(|s| s["seq"].as_u64().unwrap_or(0) <= seq)
            .copied()
        else {
            let reason = self.t(ReportKey::BeforeFirstStep).to_string();
            for region in 0..3 {
                self.reason(region, "nostep", reason.clone())?;
            }
            return Ok(ViewerKeys {
                page: "nostep".into(),
                page_note: String::new(),
                net: "nostep".into(),
                con: "nostep".into(),
            });
        };
        let step_seq = step["seq"].as_u64().unwrap_or(0);
        // Page: this step's own snapshot, why it was not kept, or the last page kept.
        let (page, page_note) = if kept(step) {
            let note = if step_seq == seq {
                String::new()
            } else {
                self.left_by_step(step_seq)
            };
            (step_seq.to_string(), note)
        } else if let Some(reason) = step["snapshot"]["dropped"].as_str() {
            let key = format!("drop-{reason}");
            let message = format!("{} {reason}", self.t(ReportKey::PageDropped));
            self.reason(0, &key, message)?;
            (key, String::new())
        } else if let Some(earlier) = self
            .steps
            .iter()
            .rev()
            .find(|s| s["seq"].as_u64().unwrap_or(0) <= seq && kept(s))
        {
            let earlier = earlier["seq"].as_u64().unwrap_or(0);
            (earlier.to_string(), self.left_by_step(earlier))
        } else if self.capture_snapshots {
            let message = self.t(ReportKey::PageNone).to_string();
            self.reason(0, "none", message)?;
            ("none".into(), String::new())
        } else {
            let message = self.t(ReportKey::PageOff).to_string();
            self.reason(0, "off", message)?;
            ("off".into(), String::new())
        };
        let net = if self.network_off {
            let message = self.t(ReportKey::NetOff).to_string();
            self.reason(1, "off", message)?;
            "off".to_string()
        } else if self.requests.contains_key(&step_seq) {
            let body = self.network_body(step_seq)?;
            self.block(1, &step_seq.to_string(), body)?;
            step_seq.to_string()
        } else {
            let message = self.t(ReportKey::NetNone).to_string();
            self.reason(1, "none", message)?;
            "none".to_string()
        };
        let con = if self.console_off {
            let message = self.t(ReportKey::ConsoleOff).to_string();
            self.reason(2, "off", message)?;
            "off".to_string()
        } else if self.errors.contains_key(&step_seq) {
            let body = self.console_body(step_seq)?;
            self.block(2, &step_seq.to_string(), body)?;
            step_seq.to_string()
        } else {
            let message = self.t(ReportKey::ConsoleNone).to_string();
            self.reason(2, "none", message)?;
            "none".to_string()
        };
        Ok(ViewerKeys {
            page,
            page_note,
            net,
            con,
        })
    }

    fn left_by_step(&self, seq: u64) -> String {
        self.t(ReportKey::PageFromStep)
            .replace("{n}", &self.page.l.int(seq))
    }
}
