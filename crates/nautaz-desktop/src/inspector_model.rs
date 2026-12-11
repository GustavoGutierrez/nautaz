//! Spec 012 §10: pure model of the shared inspector (no egui, no engine locks).
//!
//! Console, network and activity rows are copies of the engine's own bounded buffers
//! (F28 console, F26 resources, navigation/dialog/popup/download/file-chooser events) and
//! of the commands this window answered. Nothing here invents a record: filters, counts,
//! local clears and clock formatting only.

use crate::i18n::Locale;

/// Inspector tabs, in display order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InspectorTab {
    #[default]
    Console,
    Network,
    Activity,
    /// Spec 014: `meta` summary and heuristic issues.
    Seo,
    /// Spec 014: lab Core Web Vitals (`metrics`), optional CrUX field data.
    Performance,
    Details,
    /// Spec 043-B: on-demand `audit` findings of the space and its simulations.
    Accessibility,
    /// Spec 043-B: `canopy compare` across the space's group (or the open spaces).
    Compare,
}

impl InspectorTab {
    pub const ALL: [InspectorTab; 8] = [
        InspectorTab::Console,
        InspectorTab::Network,
        InspectorTab::Activity,
        InspectorTab::Seo,
        InspectorTab::Performance,
        InspectorTab::Details,
        InspectorTab::Accessibility,
        InspectorTab::Compare,
    ];
    pub fn as_str(self) -> &'static str {
        match self {
            InspectorTab::Console => "console",
            InspectorTab::Network => "network",
            InspectorTab::Activity => "activity",
            InspectorTab::Seo => "seo",
            InspectorTab::Performance => "performance",
            InspectorTab::Details => "details",
            InspectorTab::Accessibility => "accessibility",
            InspectorTab::Compare => "compare",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.as_str() == value)
    }
}

/// Level chips of the console: all, errors only, warnings only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LevelFilter {
    #[default]
    All,
    Errors,
    Warnings,
}

impl LevelFilter {
    pub const ALL: [LevelFilter; 3] =
        [LevelFilter::All, LevelFilter::Errors, LevelFilter::Warnings];
    pub fn as_str(self) -> &'static str {
        match self {
            LevelFilter::All => "all",
            LevelFilter::Errors => "errors",
            LevelFilter::Warnings => "warnings",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.as_str() == value)
    }
    pub fn accepts(self, level: ConsoleLevel) -> bool {
        match self {
            LevelFilter::All => true,
            LevelFilter::Errors => level == ConsoleLevel::Error,
            LevelFilter::Warnings => level == ConsoleLevel::Warning,
        }
    }
}

/// Console severity as the engine reports it (`error`, `warning`, `info`, `log`,
/// `verbose`, `fatal`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConsoleLevel {
    Error,
    Warning,
    Info,
    Log,
    Debug,
}

impl ConsoleLevel {
    pub fn from_engine(level: &str) -> Self {
        match level {
            "error" | "fatal" => ConsoleLevel::Error,
            "warning" | "warn" => ConsoleLevel::Warning,
            "info" => ConsoleLevel::Info,
            "verbose" | "debug" => ConsoleLevel::Debug,
            _ => ConsoleLevel::Log,
        }
    }
}

/// One console message copied from the engine buffer. `seq` is its position in the
/// space's whole capture (`dropped + index`), stable while the buffer rotates.
#[derive(Debug, Clone, PartialEq)]
pub struct ConsoleRow {
    pub seq: u64,
    pub level: ConsoleLevel,
    pub message: String,
    pub source: Option<String>,
    pub line: Option<i32>,
    /// Unix milliseconds (converted from the engine's monotonic clock).
    pub at_ms: u64,
    pub truncated: bool,
}

/// Counts shown on the level chips, over the rows still in view (after a local clear).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ConsoleCounts {
    pub all: usize,
    pub errors: usize,
    pub warnings: usize,
}

pub fn console_counts(rows: &[ConsoleRow], cleared_through: u64) -> ConsoleCounts {
    let mut counts = ConsoleCounts::default();
    for row in rows.iter().filter(|r| r.seq >= cleared_through) {
        counts.all += 1;
        match row.level {
            ConsoleLevel::Error => counts.errors += 1,
            ConsoleLevel::Warning => counts.warnings += 1,
            _ => {}
        }
    }
    counts
}

/// Case-insensitive: every whitespace-separated term appears in one of `fields`.
fn text_matches(query: &str, fields: &[&str]) -> bool {
    if query.trim().is_empty() {
        return true;
    }
    let fields: Vec<String> = fields.iter().map(|f| f.to_lowercase()).collect();
    query
        .split_whitespace()
        .map(str::to_lowercase)
        .all(|term| fields.iter().any(|f| f.contains(&term)))
}

/// Indices of the console rows to show: after the local clear, matching level and text.
pub fn console_visible(
    rows: &[ConsoleRow],
    cleared_through: u64,
    level: LevelFilter,
    text: &str,
) -> Vec<usize> {
    rows.iter()
        .enumerate()
        .filter(|(_, r)| {
            r.seq >= cleared_through
                && level.accepts(r.level)
                && text_matches(text, &[&r.message, r.source.as_deref().unwrap_or("")])
        })
        .map(|(i, _)| i)
        .collect()
}

/// `source:line` of a console message, when the engine reported a source.
pub fn console_origin(source: Option<&str>, line: Option<i32>) -> Option<String> {
    let source = source.filter(|s| !s.is_empty())?;
    Some(match line {
        Some(line) if line > 0 => format!("{source}:{line}"),
        _ => source.to_owned(),
    })
}

/// One line for "Copiar registro": time, level, origin and message.
pub fn console_copy_line(row: &ConsoleRow, clock: &str, level: &str) -> String {
    match console_origin(row.source.as_deref(), row.line) {
        Some(origin) => format!("{clock} [{level}] {} ({origin})", row.message),
        None => format!("{clock} [{level}] {}", row.message),
    }
}

/// Engine monotonic milliseconds to Unix milliseconds, given both clocks read "now".
pub fn mono_to_unix(mono_ms: u64, mono_now: u64, unix_now: u64) -> u64 {
    unix_now.saturating_sub(mono_now.saturating_sub(mono_ms))
}

/// `HH:MM:SS.mmm` in local time (`offset_s` east of UTC).
pub fn format_clock(unix_ms: u64, offset_s: i64) -> String {
    let local = unix_ms as i64 + offset_s * 1000;
    let day_ms = local.rem_euclid(86_400_000);
    let (h, rest) = (day_ms / 3_600_000, day_ms % 3_600_000);
    let (m, rest) = (rest / 60_000, rest % 60_000);
    let (s, ms) = (rest / 1000, rest % 1000);
    format!("{h:02}:{m:02}:{s:02}.{ms:03}")
}

/// `+0100` / `-0530` (output of `date +%z`) to seconds east of UTC.
pub fn parse_utc_offset(text: &str) -> Option<i64> {
    let (sign, digits) = match text.as_bytes().first()? {
        b'+' => (1, &text[1..]),
        b'-' => (-1, &text[1..]),
        _ => return None,
    };
    if digits.len() != 4 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let hours: i64 = digits[..2].parse().ok()?;
    let minutes: i64 = digits[2..].parse().ok()?;
    (hours <= 14 && minutes < 60).then_some(sign * (hours * 3600 + minutes * 60))
}

/// Decimal sizes with the locale's separator: `512 B`, `1,5 kB`, `2.3 MB`.
pub fn format_size(locale: Locale, bytes: i64) -> String {
    let value = bytes.max(0) as f64;
    let text = if value < 1000.0 {
        format!("{} B", value as u64)
    } else if value < 1_000_000.0 {
        format!("{:.1} kB", value / 1000.0)
    } else {
        format!("{:.1} MB", value / 1_000_000.0)
    };
    match locale {
        Locale::Es => text.replace('.', ","),
        Locale::En => text,
    }
}

/// `85 ms`, `1,2 s` / `1.2 s`.
pub fn format_duration(locale: Locale, ms: u64) -> String {
    let text = if ms < 1000 {
        format!("{ms} ms")
    } else {
        format!("{:.1} s", ms as f64 / 1000.0)
    };
    match locale {
        Locale::Es => text.replace('.', ","),
        Locale::En => text,
    }
}

/// A request counts as failed when the engine reported an error or an HTTP 4xx/5xx.
pub fn request_failed(status: Option<i32>, error: Option<&str>) -> bool {
    error.is_some_and(|e| !e.is_empty()) || status.is_some_and(|s| s >= 400)
}

/// One network record copied from the F26 resource buffer (URL already redacted).
#[derive(Debug, Clone, PartialEq)]
pub struct NetworkRow {
    pub method: String,
    pub status: Option<i32>,
    pub error: Option<String>,
    pub kind: String,
    pub url: String,
    pub bytes: Option<i64>,
    pub duration_ms: Option<u64>,
    pub at_ms: u64,
    pub completed: bool,
}

impl NetworkRow {
    pub fn failed(&self) -> bool {
        request_failed(self.status, self.error.as_deref())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct NetworkCounts {
    pub total: usize,
    pub failed: usize,
    pub pending: usize,
}

pub fn network_counts(rows: &[NetworkRow]) -> NetworkCounts {
    NetworkCounts {
        total: rows.len(),
        failed: rows.iter().filter(|r| r.failed()).count(),
        pending: rows.iter().filter(|r| !r.completed && !r.failed()).count(),
    }
}

pub fn network_visible(rows: &[NetworkRow], failed_only: bool, text: &str) -> Vec<usize> {
    rows.iter()
        .enumerate()
        .filter(|(_, r)| {
            (!failed_only || r.failed())
                && text_matches(
                    text,
                    &[&r.url, &r.method, &r.kind, r.error.as_deref().unwrap_or("")],
                )
        })
        .map(|(i, _)| i)
        .collect()
}

/// Where an activity row comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivityKind {
    /// A command this window answered (socket or stdin), or a layout action of the user.
    Command,
    Navigation,
    Dialog,
    Popup,
    Download,
    FileChooser,
    Consent,
    /// Spec 052 (C13): a `login` with a stored credential (name, origin, result).
    Login,
    /// Spec 053: a handoff transition (requested, taken, returned, cancelled, withdrawn).
    Handoff,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Ok,
    Error,
    Info,
}

/// One real event of the selected space.
#[derive(Debug, Clone, PartialEq)]
pub struct ActivityItem {
    pub at_ms: u64,
    pub kind: ActivityKind,
    /// Untrusted text (methods, URLs, dialog messages): rendered as text only.
    pub summary: String,
    pub detail: Option<String>,
    pub outcome: Outcome,
    /// Spec 042-B: provenance label of a command (`user`, `local` or the client name);
    /// `None` for page events.
    pub from: Option<String>,
}

/// Spec 042-B: how a provenance label reads in the window. `user` = the window itself,
/// `local` = a client without an identity («Cliente local»); known hosts read as their
/// product («Claude Code», «Codex»); other labels are the self-reported client name
/// (untrusted text, shown as text only).
pub fn client_label(locale: Locale, label: &str) -> String {
    crate::agent_identity::agent_name(locale, label)
}

/// Spec 042-B: distinct provenance labels of the rows, in order of first appearance
/// (the Activity filter's choices).
pub fn activity_sources(items: &[ActivityItem]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for label in items.iter().filter_map(|i| i.from.as_ref()) {
        if !out.contains(label) {
            out.push(label.clone());
        }
    }
    out
}

/// Oldest first; equal times keep their source order (stable sort).
pub fn merge_activity(mut items: Vec<ActivityItem>) -> Vec<ActivityItem> {
    items.sort_by_key(|item| item.at_ms);
    items
}

/// The latest `limit` rows, newest first, as the Activity tab draws them (test hook).
pub fn recent_activity(items: &[ActivityItem], limit: usize) -> serde_json::Value {
    serde_json::Value::Array(
        items
            .iter()
            .rev()
            .take(limit)
            .map(|item| {
                serde_json::json!({
                    "kind": format!("{:?}", item.kind),
                    "summary": item.summary,
                    "detail": item.detail,
                    "outcome": format!("{:?}", item.outcome),
                })
            })
            .collect(),
    )
}

/// Rows matching `text`; with `from`, only commands with that provenance label
/// (spec 042-B; page events have none and are hidden by it).
pub fn activity_visible(items: &[ActivityItem], text: &str, from: Option<&str>) -> Vec<usize> {
    items
        .iter()
        .enumerate()
        .filter(|(_, i)| from.is_none_or(|from| i.from.as_deref() == Some(from)))
        .filter(|(_, i)| text_matches(text, &[&i.summary, i.detail.as_deref().unwrap_or("")]))
        .map(|(i, _)| i)
        .collect()
}

/// Smallest and largest inspector heights, in points (spec §5.3: ~180–240 initially).
pub const INSPECTOR_MIN_HEIGHT: f32 = 120.0;
pub const INSPECTOR_MAX_HEIGHT: f32 = 640.0;
pub const INSPECTOR_DEFAULT_HEIGHT: f32 = 220.0;
/// Share of the workspace height the inspector may take at most (spec §13).
pub const INSPECTOR_MAX_SHARE: f32 = 0.6;

/// Height the inspector gets in a workspace of `available` points: the wanted height,
/// limited so the observation area keeps at least 40 % (and never below the minimum).
pub fn inspector_height(wanted: f32, available: f32) -> f32 {
    let wanted = if wanted.is_finite() {
        wanted
    } else {
        INSPECTOR_DEFAULT_HEIGHT
    };
    let max = (available * INSPECTOR_MAX_SHARE).clamp(INSPECTOR_MIN_HEIGHT, INSPECTOR_MAX_HEIGHT);
    wanted.clamp(INSPECTOR_MIN_HEIGHT, max)
}

/// Whether a list scrolled to `offset` (top of the view) shows its last row.
pub fn at_bottom(offset: f32, view_height: f32, content_height: f32, row_height: f32) -> bool {
    offset + view_height >= content_height - row_height * 0.5
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(seq: u64, level: &str, message: &str) -> ConsoleRow {
        ConsoleRow {
            seq,
            level: ConsoleLevel::from_engine(level),
            message: message.into(),
            source: Some("https://example.com/app.js".into()),
            line: Some(12),
            at_ms: 1_000 + seq,
            truncated: false,
        }
    }

    #[test]
    fn spec012_inspector_enums_round_trip() {
        for tab in InspectorTab::ALL {
            assert_eq!(InspectorTab::parse(tab.as_str()), Some(tab));
        }
        for level in LevelFilter::ALL {
            assert_eq!(LevelFilter::parse(level.as_str()), Some(level));
        }
        assert_eq!(InspectorTab::parse("elements"), None);
        assert_eq!(LevelFilter::parse("info"), None);
        assert_eq!(InspectorTab::default(), InspectorTab::Console);
    }

    #[test]
    fn spec012_console_levels_map_engine_severities() {
        assert_eq!(ConsoleLevel::from_engine("error"), ConsoleLevel::Error);
        assert_eq!(ConsoleLevel::from_engine("fatal"), ConsoleLevel::Error);
        assert_eq!(ConsoleLevel::from_engine("warning"), ConsoleLevel::Warning);
        assert_eq!(ConsoleLevel::from_engine("info"), ConsoleLevel::Info);
        assert_eq!(ConsoleLevel::from_engine("verbose"), ConsoleLevel::Debug);
        assert_eq!(ConsoleLevel::from_engine("log"), ConsoleLevel::Log);
        assert_eq!(ConsoleLevel::from_engine("other"), ConsoleLevel::Log);
    }

    #[test]
    fn spec012_console_counts_and_filters_respect_the_local_clear() {
        let rows = vec![
            row(0, "error", "old failure"),
            row(1, "log", "hello"),
            row(2, "warning", "deprecated API"),
            row(3, "error", "TypeError: x is undefined"),
            row(4, "info", "ready"),
        ];
        assert_eq!(
            console_counts(&rows, 0),
            ConsoleCounts {
                all: 5,
                errors: 2,
                warnings: 1
            }
        );
        // Clearing the view hides earlier rows only from this view.
        assert_eq!(
            console_counts(&rows, 2),
            ConsoleCounts {
                all: 3,
                errors: 1,
                warnings: 1
            }
        );
        assert_eq!(
            console_visible(&rows, 0, LevelFilter::All, ""),
            vec![0, 1, 2, 3, 4]
        );
        assert_eq!(
            console_visible(&rows, 0, LevelFilter::Errors, ""),
            vec![0, 3]
        );
        assert_eq!(console_visible(&rows, 2, LevelFilter::Errors, ""), vec![3]);
        assert_eq!(
            console_visible(&rows, 0, LevelFilter::Warnings, ""),
            vec![2]
        );
        // Text matches message or source, case-insensitive, every term.
        assert_eq!(
            console_visible(&rows, 0, LevelFilter::All, "TYPEERROR"),
            vec![3]
        );
        assert_eq!(
            console_visible(&rows, 0, LevelFilter::All, "app.js ready"),
            vec![4]
        );
        assert!(console_visible(&rows, 0, LevelFilter::All, "nothing").is_empty());
    }

    #[test]
    fn spec012_console_origin_and_copy_line() {
        assert_eq!(
            console_origin(Some("https://a.test/x.js"), Some(7)).as_deref(),
            Some("https://a.test/x.js:7")
        );
        assert_eq!(
            console_origin(Some("x.js"), Some(0)).as_deref(),
            Some("x.js")
        );
        assert_eq!(console_origin(Some(""), Some(3)), None);
        assert_eq!(console_origin(None, Some(3)), None);
        let r = row(3, "error", "boom");
        assert_eq!(
            console_copy_line(&r, "10:00:00.000", "Error"),
            "10:00:00.000 [Error] boom (https://example.com/app.js:12)"
        );
    }

    #[test]
    fn spec012_clock_converts_monotonic_and_formats_local_time() {
        assert_eq!(
            mono_to_unix(4_000, 10_000, 1_700_000_000_000),
            1_699_999_994_000
        );
        assert_eq!(mono_to_unix(20_000, 10_000, 5_000), 5_000);
        // 2023-11-14T22:13:20.123Z
        let t = 1_700_000_000_123;
        assert_eq!(format_clock(t, 0), "22:13:20.123");
        assert_eq!(format_clock(t, 3600), "23:13:20.123");
        assert_eq!(format_clock(t, -5 * 3600), "17:13:20.123");
        assert_eq!(format_clock(t, 2 * 3600), "00:13:20.123");
    }

    #[test]
    fn spec012_utc_offset_parses_date_output() {
        assert_eq!(parse_utc_offset("+0100"), Some(3600));
        assert_eq!(parse_utc_offset("-0530"), Some(-(5 * 3600 + 30 * 60)));
        assert_eq!(parse_utc_offset("+0000"), Some(0));
        assert_eq!(parse_utc_offset("0100"), None);
        assert_eq!(parse_utc_offset("+1"), None);
        assert_eq!(parse_utc_offset("+2500"), None);
        assert_eq!(parse_utc_offset(""), None);
    }

    #[test]
    fn spec012_sizes_and_durations_use_the_locale_separator() {
        assert_eq!(format_size(Locale::En, 512), "512 B");
        assert_eq!(format_size(Locale::Es, 1_500), "1,5 kB");
        assert_eq!(format_size(Locale::En, 2_300_000), "2.3 MB");
        assert_eq!(format_size(Locale::En, -1), "0 B");
        assert_eq!(format_duration(Locale::Es, 85), "85 ms");
        assert_eq!(format_duration(Locale::Es, 1_234), "1,2 s");
        assert_eq!(format_duration(Locale::En, 1_234), "1.2 s");
    }

    #[test]
    fn spec012_network_failures_counts_and_filters() {
        let net =
            |status: Option<i32>, error: Option<&str>, completed: bool, url: &str| NetworkRow {
                method: "GET".into(),
                status,
                error: error.map(str::to_owned),
                kind: "xhr".into(),
                url: url.into(),
                bytes: Some(10),
                duration_ms: Some(5),
                at_ms: 0,
                completed,
            };
        let rows = vec![
            net(Some(200), None, true, "https://a.test/ok"),
            net(Some(404), None, true, "https://a.test/missing"),
            net(
                None,
                Some("ERR_CONNECTION_REFUSED"),
                true,
                "http://127.0.0.1:9/x",
            ),
            net(None, None, false, "https://a.test/slow"),
            net(Some(302), None, true, "https://a.test/redirect"),
        ];
        assert!(!rows[0].failed() && rows[1].failed() && rows[2].failed());
        assert!(!rows[3].failed() && !rows[4].failed());
        assert!(!request_failed(Some(200), Some("")));
        assert_eq!(
            network_counts(&rows),
            NetworkCounts {
                total: 5,
                failed: 2,
                pending: 1
            }
        );
        assert_eq!(network_visible(&rows, true, ""), vec![1, 2]);
        assert_eq!(network_visible(&rows, false, "missing"), vec![1]);
        assert_eq!(network_visible(&rows, false, "refused"), vec![2]);
        assert_eq!(network_visible(&rows, true, "slow"), Vec::<usize>::new());
    }

    #[test]
    fn spec012_activity_merges_by_time_and_filters() {
        let item = |at_ms: u64, kind: ActivityKind, summary: &str| ActivityItem {
            at_ms,
            kind,
            summary: summary.into(),
            detail: None,
            outcome: Outcome::Info,
            from: None,
        };
        let merged = merge_activity(vec![
            item(30, ActivityKind::Dialog, "alert"),
            item(10, ActivityKind::Command, "navigate"),
            item(20, ActivityKind::Navigation, "start https://a.test"),
            item(10, ActivityKind::Navigation, "same time keeps order"),
        ]);
        let order: Vec<&str> = merged.iter().map(|i| i.summary.as_str()).collect();
        assert_eq!(
            order,
            [
                "navigate",
                "same time keeps order",
                "start https://a.test",
                "alert"
            ]
        );
        assert_eq!(activity_visible(&merged, "A.TEST", None), vec![2]);
        assert_eq!(activity_visible(&merged, "", None).len(), 4);
    }

    #[test]
    fn s042b_c04_activity_filters_by_provenance_and_names_local_clients() {
        let item = |summary: &str, from: Option<&str>| ActivityItem {
            at_ms: 1,
            kind: ActivityKind::Command,
            summary: summary.into(),
            detail: None,
            outcome: Outcome::Ok,
            from: from.map(str::to_owned),
        };
        let items = vec![
            item("navigate", Some("claude-code")),
            item("click", Some("local")),
            item("start https://a.test", None),
            item("press", Some("claude-code")),
            item("layout", Some("user")),
        ];
        assert_eq!(activity_sources(&items), ["claude-code", "local", "user"]);
        assert_eq!(
            activity_visible(&items, "", Some("claude-code")),
            vec![0, 3]
        );
        assert_eq!(
            activity_visible(&items, "PRESS", Some("claude-code")),
            vec![3]
        );
        assert_eq!(
            activity_visible(&items, "", Some("codex")),
            Vec::<usize>::new()
        );
        assert_eq!(activity_visible(&items, "", None).len(), 5);
        assert_eq!(client_label(Locale::Es, "local"), "Cliente local");
        assert_eq!(client_label(Locale::En, "local"), "Local client");
        assert_eq!(client_label(Locale::Es, "user"), "Tú (ventana)");
        assert_eq!(client_label(Locale::Es, "group"), "Grupo (sincronización)");
        assert_eq!(client_label(Locale::En, "group"), "Group (sync)");
        assert_eq!(client_label(Locale::En, "codex-mcp-client"), "Codex");
        assert_eq!(client_label(Locale::En, "some-host"), "some-host");
    }

    #[test]
    fn spec012_inspector_height_keeps_the_workspace_usable() {
        assert_eq!(inspector_height(220.0, 900.0), 220.0);
        // Never above 60 % of the workspace, never above the max, never below the min.
        assert_eq!(inspector_height(700.0, 900.0), 540.0);
        assert_eq!(inspector_height(900.0, 2000.0), INSPECTOR_MAX_HEIGHT);
        assert_eq!(inspector_height(10.0, 900.0), INSPECTOR_MIN_HEIGHT);
        assert_eq!(inspector_height(300.0, 100.0), INSPECTOR_MIN_HEIGHT);
        assert_eq!(inspector_height(f32::NAN, 900.0), INSPECTOR_DEFAULT_HEIGHT);
    }

    #[test]
    fn spec012_bottom_detection_for_autoscroll() {
        assert!(at_bottom(800.0, 200.0, 1000.0, 20.0));
        assert!(at_bottom(795.0, 200.0, 1000.0, 20.0));
        assert!(!at_bottom(700.0, 200.0, 1000.0, 20.0));
        assert!(at_bottom(0.0, 200.0, 100.0, 20.0));
    }
}
