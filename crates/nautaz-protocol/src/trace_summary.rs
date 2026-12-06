//! Spec 026 `trace`: the command, its limits and a summary of a Chromium trace (Trace
//! Event Format) computed in pure Rust: long tasks, main-thread time per kind and layout
//! shifts of the space's renderer(s).

use super::*;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// Longest trace; the engine ends it on its own after this.
pub const MAX_TRACE_DURATION_MS: u64 = 60_000;
/// Largest trace file kept; the rest of the stream is dropped (`truncated:true`).
pub const MAX_TRACE_BYTES: u64 = 200 * 1024 * 1024;
/// A main-thread task at least this long is a long task.
pub const LONG_TASK_MS: f64 = 50.0;
/// Long tasks listed in the summary (the count covers all of them).
pub const MAX_TRACE_LONG_TASKS: usize = 50;
pub const MAX_TRACE_CATEGORIES: usize = 64;
/// `categories:"default"`: what the Chrome DevTools performance panel records.
pub const TRACE_DEFAULT_CATEGORIES: [&str; 9] = [
    "devtools.timeline",
    "disabled-by-default-devtools.timeline",
    "disabled-by-default-devtools.timeline.frame",
    "v8.execute",
    "blink.user_timing",
    "loading",
    "latencyInfo",
    "toplevel",
    "disabled-by-default-v8.cpu_profiler",
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum TraceCategories {
    Preset(String),
    List(Vec<String>),
}

/// The `trace` command.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TraceQuery {
    pub space: String,
    /// `start`, `stop` or `status`.
    pub action: String,
    #[serde(default)]
    pub categories: Option<TraceCategories>,
    #[serde(default)]
    pub lease: Option<String>,
}
impl TraceQuery {
    pub fn validate(&self) -> Result<(), CommandError> {
        match self.action.as_str() {
            "start" => {}
            "stop" | "status" => {
                if self.categories.is_some() {
                    return Err(CommandError::invalid_argument(
                        "categories is only valid with trace start",
                    ));
                }
                return Ok(());
            }
            other => {
                return Err(CommandError::invalid_argument(format!(
                    "trace action must be start, stop or status, got {other:?}"
                )));
            }
        }
        match &self.categories {
            None => Ok(()),
            Some(TraceCategories::Preset(name)) if name == "default" => Ok(()),
            Some(TraceCategories::Preset(name)) => Err(CommandError::invalid_argument(format!(
                "categories must be \"default\" or a list of category names, got {name:?}"
            ))),
            Some(TraceCategories::List(list)) => {
                if list.is_empty() || list.len() > MAX_TRACE_CATEGORIES {
                    return Err(CommandError::invalid_argument(format!(
                        "categories must list 1..={MAX_TRACE_CATEGORIES} names"
                    )));
                }
                let valid = |name: &str| {
                    !name.is_empty()
                        && name.len() <= 128
                        && name
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"._-*:,".contains(&b))
                };
                match list.iter().find(|name| !valid(name)) {
                    Some(bad) => Err(CommandError::invalid_argument(format!(
                        "invalid trace category {bad:?}"
                    ))),
                    None => Ok(()),
                }
            }
        }
    }
    pub fn requires_lease(&self) -> bool {
        self.action != "status"
    }
    /// Category list to record (`default` when absent).
    pub fn category_list(&self) -> Vec<String> {
        match &self.categories {
            Some(TraceCategories::List(list)) => list.clone(),
            _ => TRACE_DEFAULT_CATEGORIES
                .iter()
                .map(|c| c.to_string())
                .collect(),
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LongTask {
    /// Milliseconds since the first event of the trace.
    pub start_ms: f64,
    pub duration_ms: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct MainThreadMs {
    pub scripting: f64,
    pub rendering: f64,
    pub painting: f64,
    pub other: f64,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TraceSummary {
    pub long_tasks: Vec<LongTask>,
    pub long_task_count: usize,
    pub total_blocking_time_ms: f64,
    pub main_thread_ms: MainThreadMs,
    pub layout_shifts: usize,
    /// Renderer processes the summary covers (those of this space's frames when the
    /// trace says which; every renderer otherwise).
    pub renderer_processes: usize,
    pub events: usize,
}

/// The events of a trace document (`{"traceEvents":[...]}` or a bare array).
pub fn trace_events(document: &Value) -> &[Value] {
    match document {
        Value::Array(events) => events,
        Value::Object(map) => map
            .get("traceEvents")
            .and_then(Value::as_array)
            .map_or(&[], Vec::as_slice),
        _ => &[],
    }
}

const TASK_NAMES: [&str; 3] = [
    "RunTask",
    "ThreadControllerImpl::RunTask",
    "ThreadPool_RunTask",
];
const SCRIPTING: [&str; 16] = [
    "EvaluateScript",
    "FunctionCall",
    "TimerFire",
    "EventDispatch",
    "v8.compile",
    "v8.compileModule",
    "v8.evaluateModule",
    "v8.run",
    "v8.callFunction",
    "V8.Execute",
    "CompileScript",
    "FireAnimationFrame",
    "FireIdleCallback",
    "RunMicrotasks",
    "XHRReadyStateChange",
    "XHRLoad",
];
const RENDERING: [&str; 8] = [
    "Layout",
    "UpdateLayoutTree",
    "RecalculateStyles",
    "UpdateLayerTree",
    "HitTest",
    "PrePaint",
    "ScheduleStyleRecalculation",
    "IntersectionObserverController::computeIntersections",
];
const PAINTING: [&str; 7] = [
    "Paint",
    "PaintImage",
    "CompositeLayers",
    "Layerize",
    "Commit",
    "Decode Image",
    "ImageDecodeTask",
];

/// A complete event (`X`, or a matched `B`/`E` pair) in microseconds.
struct Span<'a> {
    pid: u64,
    tid: u64,
    name: &'a str,
    ts: u64,
    dur: u64,
    args: Option<&'a Value>,
}

fn round_ms(micros: f64) -> f64 {
    (micros / 100.0).round() / 10.0
}

/// Summarize a trace.
pub fn summarize_trace(events: &[Value]) -> TraceSummary {
    if events.is_empty() {
        return TraceSummary::default();
    }
    let field = |event: &Value, key: &str| event[key].as_u64().unwrap_or(0);
    // Renderer main threads, optionally restricted to the space's frame processes.
    let mut main_threads: BTreeSet<(u64, u64)> = BTreeSet::new();
    let mut page_pids: BTreeSet<u64> = BTreeSet::new();
    let mut first_ts = u64::MAX;
    for event in events {
        if let Some(ts) = event["ts"].as_u64()
            && event["ph"] != "M"
        {
            first_ts = first_ts.min(ts);
        }
        match event["name"].as_str() {
            Some("thread_name") if event["args"]["name"] == "CrRendererMain" => {
                main_threads.insert((field(event, "pid"), field(event, "tid")));
            }
            Some("TracingStartedInBrowser") => {
                for frame in event["args"]["data"]["frames"]
                    .as_array()
                    .into_iter()
                    .flatten()
                {
                    if let Some(pid) = frame["processId"].as_u64() {
                        page_pids.insert(pid);
                    }
                }
            }
            Some("FrameCommittedInBrowser") => {
                if let Some(pid) = event["args"]["data"]["processId"].as_u64() {
                    page_pids.insert(pid);
                }
            }
            _ => {}
        }
    }
    if !page_pids.is_empty() {
        main_threads.retain(|(pid, _)| page_pids.contains(pid));
    }
    if first_ts == u64::MAX {
        first_ts = 0;
    }
    let on_main =
        |event: &Value| main_threads.contains(&(field(event, "pid"), field(event, "tid")));
    // Complete spans on the main threads (B/E paired per thread and name).
    let mut spans: Vec<Span<'_>> = Vec::new();
    let mut open: BTreeMap<(u64, u64), Vec<&Value>> = BTreeMap::new();
    let mut layout_shifts = 0;
    for event in events {
        if !on_main(event) {
            continue;
        }
        let name = event["name"].as_str().unwrap_or_default();
        if name == "LayoutShift" {
            layout_shifts += 1;
            continue;
        }
        let key = (field(event, "pid"), field(event, "tid"));
        match event["ph"].as_str() {
            Some("X") => spans.push(Span {
                pid: key.0,
                tid: key.1,
                name,
                ts: field(event, "ts"),
                dur: field(event, "dur"),
                args: event.get("args"),
            }),
            Some("B") => open.entry(key).or_default().push(event),
            Some("E") => {
                let stack = open.entry(key).or_default();
                if let Some(index) = stack
                    .iter()
                    .rposition(|begin| begin["name"] == event["name"])
                {
                    let begin = stack.remove(index);
                    let ts = field(begin, "ts");
                    spans.push(Span {
                        pid: key.0,
                        tid: key.1,
                        name,
                        ts,
                        dur: field(event, "ts").saturating_sub(ts),
                        args: begin.get("args"),
                    });
                }
            }
            _ => {}
        }
    }
    spans.sort_by(|a, b| a.ts.cmp(&b.ts).then(b.dur.cmp(&a.dur)));
    let long_threshold = (LONG_TASK_MS * 1000.0) as u64;
    let mut long_tasks = Vec::new();
    let mut task_total = 0u64;
    let mut blocking = 0u64;
    // Outermost task spans only: Chromium nests task wrappers (`RunTask` inside
    // `ThreadControllerImpl::RunTask`, nested message loops).
    let mut task_until: BTreeMap<(u64, u64), u64> = BTreeMap::new();
    let tasks: Vec<&Span<'_>> = spans
        .iter()
        .filter(|span| TASK_NAMES.contains(&span.name))
        .filter(|span| {
            let until = task_until.entry((span.pid, span.tid)).or_insert(0);
            let outermost = span.ts >= *until;
            if outermost {
                *until = span.ts + span.dur;
            }
            outermost
        })
        .collect();
    for task in tasks {
        task_total += task.dur;
        if task.dur < long_threshold {
            continue;
        }
        blocking += task.dur - long_threshold;
        let url = spans
            .iter()
            .filter(|inner| {
                inner.pid == task.pid
                    && inner.tid == task.tid
                    && inner.ts >= task.ts
                    && inner.ts < task.ts + task.dur
                    && !TASK_NAMES.contains(&inner.name)
            })
            .find_map(|inner| {
                inner
                    .args
                    .and_then(|args| args["data"]["url"].as_str())
                    .filter(|url| !url.is_empty())
            })
            .map(redact_url);
        long_tasks.push(LongTask {
            start_ms: round_ms(task.ts.saturating_sub(first_ts) as f64),
            duration_ms: round_ms(task.dur as f64),
            url,
        });
    }
    // Outermost categorized spans per thread: nested work is not counted twice.
    let mut totals = [0u64; 3];
    let mut covered: BTreeMap<(u64, u64), u64> = BTreeMap::new();
    for span in &spans {
        let kind = if SCRIPTING.contains(&span.name) {
            0
        } else if RENDERING.contains(&span.name) {
            1
        } else if PAINTING.contains(&span.name) {
            2
        } else {
            continue;
        };
        let until = covered.entry((span.pid, span.tid)).or_insert(0);
        if span.ts < *until {
            continue;
        }
        *until = span.ts + span.dur;
        totals[kind] += span.dur;
    }
    let categorized: u64 = totals.iter().sum();
    let long_task_count = long_tasks.len();
    long_tasks.truncate(MAX_TRACE_LONG_TASKS);
    TraceSummary {
        long_tasks,
        long_task_count,
        total_blocking_time_ms: round_ms(blocking as f64),
        main_thread_ms: MainThreadMs {
            scripting: round_ms(totals[0] as f64),
            rendering: round_ms(totals[1] as f64),
            painting: round_ms(totals[2] as f64),
            other: round_ms(task_total.saturating_sub(categorized) as f64),
        },
        layout_shifts,
        renderer_processes: main_threads
            .iter()
            .map(|(pid, _)| pid)
            .collect::<BTreeSet<_>>()
            .len(),
        events: events.len(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn x(pid: u64, name: &str, ts: u64, dur_ms: u64, args: Value) -> Value {
        json!({"ph":"X","pid":pid,"tid":1,"name":name,"cat":"devtools.timeline","ts":ts,"dur":dur_ms*1000,"args":args})
    }

    fn fixture() -> Vec<Value> {
        let start = 5_000_000u64;
        vec![
            json!({"ph":"M","pid":10,"tid":1,"name":"thread_name","args":{"name":"CrRendererMain"}}),
            json!({"ph":"M","pid":10,"tid":2,"name":"thread_name","args":{"name":"Compositor"}}),
            json!({"ph":"M","pid":20,"tid":1,"name":"thread_name","args":{"name":"CrRendererMain"}}),
            json!({"ph":"I","pid":1,"tid":1,"name":"TracingStartedInBrowser","ts":start,"args":{"data":{"frames":[{"processId":10,"url":"https://a.test/"}]}}}),
            // Long task: 200 ms with a script (150 ms, nested call) and a layout (30 ms).
            x(10, "RunTask", start + 1_000_000, 200, json!({})),
            x(
                10,
                "FunctionCall",
                start + 1_010_000,
                150,
                json!({"data":{"url":"https://a.test/app.js?token=abc123"}}),
            ),
            x(
                10,
                "EvaluateScript",
                start + 1_020_000,
                100,
                json!({"data":{"url":"https://a.test/inner.js"}}),
            ),
            x(10, "Layout", start + 1_165_000, 30, json!({})),
            // Chromium nests task wrappers: counted once (outermost).
            x(
                10,
                "ThreadControllerImpl::RunTask",
                start + 1_000_000,
                200,
                json!({}),
            ),
            // Short task with paint.
            x(10, "RunTask", start + 2_000_000, 20, json!({})),
            x(10, "Paint", start + 2_001_000, 10, json!({})),
            // Long task as B/E (60 ms).
            json!({"ph":"B","pid":10,"tid":1,"name":"RunTask","ts":start + 3_000_000}),
            json!({"ph":"E","pid":10,"tid":1,"name":"RunTask","ts":start + 3_060_000}),
            // Off the main thread: ignored.
            x(10, "RunTask", start + 4_000_000, 500, json!({}))
                .as_object()
                .cloned()
                .map(|mut o| {
                    o.insert("tid".into(), json!(2));
                    Value::Object(o)
                })
                .unwrap(),
            // Another space's renderer: ignored.
            x(20, "RunTask", start + 1_000_000, 300, json!({})),
            json!({"ph":"I","pid":10,"tid":1,"name":"LayoutShift","ts":start + 1_500_000}),
            json!({"ph":"I","pid":10,"tid":1,"name":"LayoutShift","ts":start + 1_600_000}),
            json!({"ph":"I","pid":20,"tid":1,"name":"LayoutShift","ts":start + 1_600_000}),
        ]
    }

    #[test]
    fn s026_r11_trace_summary_long_tasks_and_categories() {
        let events = fixture();
        let summary = summarize_trace(&events);
        assert_eq!(summary.long_task_count, 2);
        assert_eq!(summary.long_tasks.len(), 2);
        let first = &summary.long_tasks[0];
        assert_eq!(first.duration_ms, 200.0);
        assert_eq!(first.start_ms, 1000.0);
        let url = first.url.as_deref().unwrap();
        assert!(
            url.starts_with("https://a.test/app.js") && !url.contains("abc123"),
            "{url}"
        );
        assert_eq!(summary.long_tasks[1].duration_ms, 60.0);
        assert_eq!(summary.long_tasks[1].url, None);
        assert_eq!(summary.total_blocking_time_ms, 160.0);
        // Outermost categorized events only: the nested EvaluateScript is not counted twice.
        assert_eq!(summary.main_thread_ms.scripting, 150.0);
        assert_eq!(summary.main_thread_ms.rendering, 30.0);
        assert_eq!(summary.main_thread_ms.painting, 10.0);
        assert_eq!(summary.main_thread_ms.other, 90.0);
        assert_eq!(summary.layout_shifts, 2);
        assert_eq!(summary.renderer_processes, 1);
        assert_eq!(summary.events, events.len());

        // Without TracingStartedInBrowser every renderer main thread counts.
        let all: Vec<Value> = events
            .iter()
            .filter(|e| e["name"] != "TracingStartedInBrowser")
            .cloned()
            .collect();
        let summary = summarize_trace(&all);
        assert_eq!(summary.renderer_processes, 2);
        assert_eq!(summary.long_task_count, 3);
        assert_eq!(summary.layout_shifts, 3);

        // Both document shapes.
        let doc = json!({"traceEvents": fixture(), "metadata": {}});
        assert_eq!(trace_events(&doc).len(), fixture().len());
        assert_eq!(trace_events(&json!(fixture())).len(), fixture().len());
        assert!(trace_events(&json!({"x":1})).is_empty());
        assert_eq!(summarize_trace(&[]), TraceSummary::default());

        // Command validation.
        let query = |value: Value| serde_json::from_value::<TraceQuery>(value).unwrap();
        let start = query(json!({"space":"s","action":"start"}));
        assert!(start.validate().is_ok() && start.requires_lease());
        assert_eq!(start.category_list().len(), TRACE_DEFAULT_CATEGORIES.len());
        let status = query(json!({"space":"s","action":"status"}));
        assert!(status.validate().is_ok() && !status.requires_lease());
        assert!(query(json!({"space":"s","action":"stop"})).requires_lease());
        let custom =
            query(json!({"space":"s","action":"start","categories":["v8","devtools.timeline"]}));
        assert!(custom.validate().is_ok());
        assert_eq!(custom.category_list(), vec!["v8", "devtools.timeline"]);
        for bad in [
            json!({"space":"s","action":"go"}),
            json!({"space":"s","action":"start","categories":"everything"}),
            json!({"space":"s","action":"start","categories":[]}),
            json!({"space":"s","action":"start","categories":["bad category"]}),
            json!({"space":"s","action":"stop","categories":"default"}),
        ] {
            assert_eq!(
                query(bad.clone()).validate().unwrap_err().code,
                "INVALID_ARGUMENT",
                "{bad}"
            );
        }
        let many: Vec<String> = (0..=MAX_TRACE_CATEGORIES)
            .map(|i| format!("c{i}"))
            .collect();
        assert!(
            query(json!({"space":"s","action":"start","categories":many}))
                .validate()
                .is_err()
        );
    }
}
