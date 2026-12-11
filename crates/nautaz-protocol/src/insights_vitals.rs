//! Spec 051 (I01–I03): attribution of the Core Web Vitals from what the `metrics` probe
//! observed (Navigation Timing, Resource Timing, the LCP entry, `layout-shift` sources and
//! Event Timing). Pure functions over [`InsightsInput`].

use super::*;

use serde::Serialize;
use std::collections::BTreeMap;

/// CLS session windows (web.dev): a window closes after 1 s without shifts or 5 s long.
pub const CLS_WINDOW_GAP_MS: f64 = 1_000.0;
pub const CLS_WINDOW_MAX_MS: f64 = 5_000.0;
/// INP ignores one of the worst interactions per 50 (the p98 of web-vitals).
pub const INP_INTERACTIONS_PER_OUTLIER: usize = 50;

/// What the LCP element is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum LcpKind {
    /// An image (or poster/background) with a URL.
    Image,
    /// Text: no resource to load.
    Text,
}

/// The four LCP phases (web.dev "Optimize LCP"). They always add up to the LCP time.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LcpPhases {
    /// Navigation start → first byte of the document.
    pub ttfb_ms: f64,
    /// First byte → the LCP resource starts loading.
    pub load_delay_ms: f64,
    /// The LCP resource loads.
    pub load_time_ms: f64,
    /// Resource loaded (or first byte, for text) → LCP painted.
    pub render_delay_ms: f64,
}

/// I01: the LCP element and where its time goes.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LcpAttribution {
    pub lcp_ms: f64,
    pub kind: LcpKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub element: Option<ElementRef>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Served from the HTTP cache (no bytes transferred).
    pub cached: bool,
    pub phases: LcpPhases,
    pub dominant_phase: &'static str,
    /// `notInResourceTiming` when the image has no Resource Timing entry (memory cache).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}
impl LcpAttribution {
    pub fn dominant_phase(&self) -> &'static str {
        self.dominant_phase
    }
}

fn dominant(phases: &[(&'static str, f64)]) -> &'static str {
    phases
        .iter()
        .fold(("", f64::MIN), |best, &(name, value)| {
            if value > best.1 { (name, value) } else { best }
        })
        .0
}

fn same_url(a: &str, b: &str) -> bool {
    let strip = |u: &str| u.split('#').next().unwrap_or_default().to_string();
    strip(a) == strip(b)
}

/// The resource entry of a URL (the last one, as a reload re-requests it).
pub fn resource_for<'a>(input: &'a InsightsInput, url: &str) -> Option<&'a ResourceTiming> {
    input
        .resources
        .iter()
        .rev()
        .find(|r| same_url(&r.name, url))
}

/// I01: LCP phases from Navigation Timing (TTFB), the LCP resource's Resource Timing
/// entry and the LCP entry. Boundaries are clamped into `0..=LCP` in order, so the four
/// phases add up to the LCP exactly (never a negative phase).
pub fn lcp_attribution(input: &InsightsInput) -> Result<LcpAttribution, &'static str> {
    let entry = input.lcp.as_ref().ok_or("no LCP entry")?;
    let lcp = entry.start_time.max(0.0);
    let ttfb = input
        .navigation
        .as_ref()
        .map_or(0.0, |nav| nav.response_start.max(0.0));
    let url = entry.url.clone().filter(|u| !u.is_empty());
    let resource = url.as_deref().and_then(|u| resource_for(input, u));
    let t1 = ttfb.min(lcp);
    let (t2, t3) = match resource {
        Some(r) => {
            let start = r
                .request_start
                .filter(|v| *v > 0.0)
                .unwrap_or(r.start_time)
                .clamp(t1, lcp);
            let end = r.response_end.clamp(start, lcp);
            (start, end)
        }
        None => (t1, t1),
    };
    let phases = LcpPhases {
        ttfb_ms: round_ms(t1),
        load_delay_ms: round_ms(t2 - t1),
        load_time_ms: round_ms(t3 - t2),
        render_delay_ms: round_ms(lcp - t3),
    };
    let cached = resource.is_some_and(|r| {
        r.transfer_size == Some(0) && r.decoded_body_size.is_some_and(|size| size > 0)
    });
    Ok(LcpAttribution {
        lcp_ms: round_ms(lcp),
        kind: if url.is_some() {
            LcpKind::Image
        } else {
            LcpKind::Text
        },
        element: entry.element.clone(),
        note: (url.is_some() && resource.is_none()).then(|| "notInResourceTiming".to_string()),
        url: url.map(|u| redact_display_url(&u)),
        cached,
        dominant_phase: dominant(&[
            ("ttfb", phases.ttfb_ms),
            ("loadDelay", phases.load_delay_ms),
            ("loadTime", phases.load_time_ms),
            ("renderDelay", phases.render_delay_ms),
        ]),
        phases,
    })
}

/// Milliseconds rounded to 0.1 ms (enough for display, stable in tests).
pub(crate) fn round_ms(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

/// One element that moved, with its share of the layout shifts.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClsCulprit {
    pub element: ElementRef,
    /// Sum of its share of every shift (without recent input).
    pub score: f64,
    pub shifts: u32,
}

/// I02: CLS and the elements behind it.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClsAttribution {
    /// The largest session window (the CLS of web.dev).
    pub value: f64,
    /// Shifts counted (without recent input).
    pub shift_count: u32,
    /// Largest score first.
    pub elements: Vec<ClsCulprit>,
    /// Score of shifts without sources.
    pub unattributed: f64,
}

fn rect_area(rect: &Option<ShiftRect>) -> f64 {
    rect.as_ref()
        .map_or(0.0, |r| r.width.max(0.0) * r.height.max(0.0))
}

/// I02: per-element sum of `layout-shift` entries without recent input. A shift with
/// several sources is split between them in proportion to the area each one covers
/// (the larger of its previous and current box), equally when no box is known.
pub fn cls_attribution(input: &InsightsInput) -> ClsAttribution {
    let mut out = ClsAttribution::default();
    let mut by_element: BTreeMap<String, ClsCulprit> = BTreeMap::new();
    let mut shifts: Vec<&LayoutShiftEntry> = input
        .layout_shifts
        .iter()
        .filter(|s| !s.had_recent_input && s.value.is_finite() && s.value > 0.0)
        .collect();
    shifts.sort_by(|a, b| a.start_time.total_cmp(&b.start_time));
    let (mut window, mut window_start, mut last) = (0.0f64, f64::MIN, f64::MIN);
    for shift in &shifts {
        out.shift_count += 1;
        if shift.start_time - last > CLS_WINDOW_GAP_MS
            || shift.start_time - window_start > CLS_WINDOW_MAX_MS
        {
            window = 0.0;
            window_start = shift.start_time;
        }
        window += shift.value;
        last = shift.start_time;
        out.value = out.value.max(window);
        let sources: Vec<&ShiftSource> = shift
            .sources
            .iter()
            .filter(|s| s.element.is_some())
            .collect();
        if sources.is_empty() {
            out.unattributed += shift.value;
            continue;
        }
        let areas: Vec<f64> = sources
            .iter()
            .map(|s| rect_area(&s.previous_rect).max(rect_area(&s.current_rect)))
            .collect();
        let total: f64 = areas.iter().sum();
        for (source, area) in sources.iter().zip(areas) {
            let share = if total > 0.0 {
                area / total
            } else {
                1.0 / sources.len() as f64
            };
            let element = source.element.clone().unwrap_or_default();
            let entry = by_element
                .entry(element.canonical())
                .or_insert_with(|| ClsCulprit {
                    element,
                    score: 0.0,
                    shifts: 0,
                });
            entry.score += shift.value * share;
            entry.shifts += 1;
        }
    }
    out.elements = by_element.into_values().collect();
    out.elements.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| a.element.canonical().cmp(&b.element.canonical()))
    });
    out
}

/// I03: the INP interaction and its phases.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InpAttribution {
    pub value_ms: f64,
    /// Event type of the slowest entry of the interaction (`click`, `keydown`…).
    pub event: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<ElementRef>,
    pub input_delay_ms: f64,
    pub processing_ms: f64,
    pub presentation_ms: f64,
    pub dominant_phase: &'static str,
    /// Interactions observed in the session.
    pub interactions: u32,
}
impl InpAttribution {
    pub fn dominant_phase(&self) -> &'static str {
        self.dominant_phase
    }
}

/// I03: Event Timing entries grouped by `interactionId` (0 = not an interaction). Each
/// interaction spans from its earliest `startTime` to its latest paint; input delay ends at
/// the first `processingStart`, processing at the last `processingEnd`. INP is the worst
/// interaction, ignoring one per [`INP_INTERACTIONS_PER_OUTLIER`].
pub fn inp_attribution(input: &InsightsInput) -> Result<InpAttribution, &'static str> {
    let mut groups: BTreeMap<u64, Vec<&EventTimingEntry>> = BTreeMap::new();
    for entry in &input.event_timings {
        if entry.interaction_id > 0 {
            groups.entry(entry.interaction_id).or_default().push(entry);
        }
    }
    if groups.is_empty() {
        return Err("no interaction");
    }
    let mut interactions: Vec<InpAttribution> = groups
        .values()
        .map(|entries| {
            let start = entries
                .iter()
                .map(|e| e.start_time)
                .fold(f64::MAX, f64::min);
            let processing_start = entries
                .iter()
                .map(|e| e.processing_start)
                .fold(f64::MAX, f64::min)
                .max(start);
            let processing_end = entries
                .iter()
                .map(|e| e.processing_end)
                .fold(f64::MIN, f64::max)
                .max(processing_start);
            let end = entries
                .iter()
                .map(|e| e.start_time + e.duration)
                .fold(f64::MIN, f64::max)
                .max(processing_end);
            let slowest = entries
                .iter()
                .max_by(|a, b| a.duration.total_cmp(&b.duration))
                .copied()
                .expect("non-empty group");
            let (delay, processing, presentation) = (
                round_ms(processing_start - start),
                round_ms(processing_end - processing_start),
                round_ms(end - processing_end),
            );
            InpAttribution {
                value_ms: round_ms(end - start),
                event: slowest.name.clone(),
                target: entries.iter().find_map(|e| e.target.clone()),
                input_delay_ms: delay,
                processing_ms: processing,
                presentation_ms: presentation,
                dominant_phase: dominant(&[
                    ("inputDelay", delay),
                    ("processing", processing),
                    ("presentation", presentation),
                ]),
                interactions: 0,
            }
        })
        .collect();
    let count = interactions.len();
    interactions.sort_by(|a, b| b.value_ms.total_cmp(&a.value_ms));
    let index = (count / INP_INTERACTIONS_PER_OUTLIER).min(count - 1);
    let mut inp = interactions.swap_remove(index);
    inp.interactions = count as u32;
    Ok(inp)
}
