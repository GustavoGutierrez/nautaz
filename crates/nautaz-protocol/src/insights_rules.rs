//! Spec 051 (I04): the insight rules. Each one reads only measured data from
//! [`InsightsInput`] and reports `noData` in the coverage when it has none. Thresholds are
//! the constants below (and [`INSIGHT_RULES`] says them in words).

use super::*;

use serde_json::json;
use std::collections::BTreeMap;

/// `lcpBreakdown`: LCP above the web.dev "good" bound.
pub const LCP_GOOD_MS: f64 = 2500.0;
/// `renderBlocking`: a blocking resource that took at least this long to load.
pub const RENDER_BLOCKING_MIN_MS: f64 = 50.0;
/// `documentLatency`: server response slower than this (Lighthouse "server responded
/// slowly" bound).
pub const DOCUMENT_TTFB_MAX_MS: f64 = 600.0;
/// `documentLatency`: a document smaller than this is not worth compressing.
pub const DOCUMENT_COMPRESSION_MIN_BYTES: u64 = 1400;
/// `imageDelivery`: natural pixels above this times the displayed pixels (at the DPR).
pub const IMAGE_OVERSIZE_FACTOR: f64 = 1.5;
/// `imageDelivery`: wasted bytes below this are ignored when the size is known.
pub const IMAGE_MIN_WASTED_BYTES: u64 = 4096;
/// `clsCulprits`: an element's share of layout shifts at least this.
pub const CLS_CULPRIT_MIN_SCORE: f64 = 0.05;
/// `longTaskAttribution`: a task this long is a long task; what exceeds it blocks (TBT).
pub const LONG_TASK_BLOCKING_MS: f64 = 50.0;
/// `thirdParties`: another registrable domain with at least these bytes…
pub const THIRD_PARTY_MIN_BYTES: u64 = 50 * 1024;
/// …or at least this much long-task time.
pub const THIRD_PARTY_MIN_MAIN_THREAD_MS: f64 = 50.0;
/// `cacheHeaders`: static resources should be cacheable at least this long.
pub const CACHE_MIN_TTL_SECONDS: u64 = 30 * 24 * 3600;
/// Initiator types of static resources (`cacheHeaders`).
const STATIC_INITIATORS: [&str; 5] = ["script", "link", "css", "img", "font"];

/// Two-label public suffixes common enough to matter for third-party grouping; a full
/// Public Suffix List is not shipped (documented approximation).
const TWO_LABEL_SUFFIXES: [&str; 16] = [
    "co.uk", "org.uk", "ac.uk", "gov.uk", "com.au", "net.au", "org.au", "co.jp", "ne.jp", "com.br",
    "com.mx", "com.ar", "co.nz", "co.in", "com.cn", "com.tr",
];

/// The registrable domain of a host (eTLD+1, approximated).
pub fn registrable_domain(host: &str) -> String {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host.parse::<std::net::IpAddr>().is_ok() || !host.contains('.') {
        return host;
    }
    let labels: Vec<&str> = host.split('.').collect();
    let keep = if labels.len() >= 3
        && TWO_LABEL_SUFFIXES.contains(&labels[labels.len() - 2..].join(".").as_str())
    {
        3
    } else {
        2
    };
    labels[labels.len().saturating_sub(keep)..].join(".")
}

/// Cache lifetime in seconds from `Cache-Control` (`max-age`; `no-store`/`no-cache` = 0;
/// `None` when the header says nothing about it).
pub fn cache_ttl_seconds(cache_control: &str) -> Option<u64> {
    let mut ttl = None;
    for directive in cache_control.split(',').map(str::trim) {
        let lower = directive.to_ascii_lowercase();
        if lower == "no-store" || lower == "no-cache" {
            return Some(0);
        }
        if let Some(value) = lower.strip_prefix("max-age=") {
            ttl = value.trim_matches('"').parse::<u64>().ok();
        }
    }
    ttl
}

/// A URL without query and fragment (identity and display of third-party URLs).
fn bare_url(url: &str) -> String {
    match url::Url::parse(url) {
        Ok(mut parsed) => {
            parsed.set_query(None);
            parsed.set_fragment(None);
            let _ = parsed.set_password(None);
            let _ = parsed.set_username("");
            parsed.to_string()
        }
        Err(_) => url.split(['?', '#']).next().unwrap_or_default().to_string(),
    }
}

fn host_of(url: &str) -> Option<String> {
    url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string))
}

/// Spec 051: what a finding tells the reader to do. The protocol carries the English
/// text (stable for agents); presentation layers translate by this key (report, window).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InsightHint {
    LcpTtfb,
    LcpLoadDelay,
    LcpLoadTime,
    LcpRenderDelay,
    RenderBlocking,
    DocumentLatency,
    ImageDelivery,
    ClsCulprits,
    LongTask,
    ThirdParties,
    CacheHeaders,
}

impl InsightHint {
    pub const ALL: [InsightHint; 11] = [
        InsightHint::LcpTtfb,
        InsightHint::LcpLoadDelay,
        InsightHint::LcpLoadTime,
        InsightHint::LcpRenderDelay,
        InsightHint::RenderBlocking,
        InsightHint::DocumentLatency,
        InsightHint::ImageDelivery,
        InsightHint::ClsCulprits,
        InsightHint::LongTask,
        InsightHint::ThirdParties,
        InsightHint::CacheHeaders,
    ];

    /// The English hint the engine puts in `hint`.
    pub const fn en(self) -> &'static str {
        match self {
            InsightHint::LcpTtfb => {
                "Most of the LCP is waiting for the document: speed up the server response, cache the HTML or remove redirects."
            }
            InsightHint::LcpLoadDelay => {
                "The LCP resource starts late: make it discoverable in the HTML, preload it or give it fetchpriority=\"high\", and do not lazy-load it."
            }
            InsightHint::LcpLoadTime => {
                "The LCP resource takes long to download: serve a smaller or better compressed image (responsive sizes, AVIF/WebP) from a closer origin."
            }
            InsightHint::LcpRenderDelay => {
                "The LCP element renders late after its resource: reduce render-blocking CSS and scripts and long main-thread tasks."
            }
            InsightHint::RenderBlocking => {
                "This resource blocks the first paint: inline the critical CSS and load the rest with media/preload, or add async/defer to the script."
            }
            InsightHint::DocumentLatency => {
                "The document arrives late: avoid redirects, cache or speed up the server response and compress the HTML (gzip/br)."
            }
            InsightHint::ImageDelivery => {
                "The image is larger than its box: serve a size close to the displayed one (srcset/sizes) in a modern format."
            }
            InsightHint::ClsCulprits => {
                "This element moves after it is shown: reserve its space (width/height, aspect-ratio, min-height) and do not insert content above it."
            }
            InsightHint::LongTask => {
                "This script keeps the main thread busy: split the work (yield with scheduler.yield/setTimeout), defer it or move it to a worker."
            }
            InsightHint::ThirdParties => {
                "A third party costs bytes and main-thread time: load it after the page is interactive, use a facade, or remove it."
            }
            InsightHint::CacheHeaders => {
                "This static file is downloaded again on the next visit: serve it with a long Cache-Control max-age (and a versioned file name)."
            }
        }
    }
}

/// The hint of a finding by its rule id and, for `lcpBreakdown`, its `dominantPhase`
/// evidence; `None` for an unknown rule (shown as the engine sent it).
pub fn insight_hint(rule: &str, dominant_phase: Option<&str>) -> Option<InsightHint> {
    Some(match rule {
        "lcpBreakdown" => match dominant_phase {
            Some("ttfb") => InsightHint::LcpTtfb,
            Some("loadDelay") => InsightHint::LcpLoadDelay,
            Some("loadTime") => InsightHint::LcpLoadTime,
            _ => InsightHint::LcpRenderDelay,
        },
        "renderBlocking" => InsightHint::RenderBlocking,
        "documentLatency" => InsightHint::DocumentLatency,
        "imageDelivery" => InsightHint::ImageDelivery,
        "clsCulprits" => InsightHint::ClsCulprits,
        "longTaskAttribution" => InsightHint::LongTask,
        "thirdParties" => InsightHint::ThirdParties,
        "cacheHeaders" => InsightHint::CacheHeaders,
        _ => return None,
    })
}

fn rule_metric(rule: &str) -> &'static str {
    insight_rule(rule).map_or("", |r| r.metric)
}

#[allow(clippy::too_many_arguments)]
fn finding(
    rule: &'static str,
    key: &str,
    evidence: serde_json::Value,
    savings_ms: Option<f64>,
    savings_bytes: Option<u64>,
    hint: String,
    element: Option<ElementRef>,
    magnitude: f64,
) -> InsightFinding {
    InsightFinding {
        id: insight_finding_id(rule, key),
        rule: rule.to_string(),
        metric: rule_metric(rule).to_string(),
        evidence,
        estimated_savings_ms: savings_ms.map(round_ms),
        estimated_savings_bytes: savings_bytes,
        hint,
        element,
        magnitude,
    }
}

fn coverage(rule: &'static str, checked: usize) -> RuleCoverage {
    RuleCoverage {
        rule,
        status: "evaluated",
        checked,
        reason: None,
    }
}

fn no_data(rule: &'static str, reason: &'static str) -> RuleCoverage {
    RuleCoverage {
        rule,
        status: "noData",
        checked: 0,
        reason: Some(reason),
    }
}

/// Evaluate one rule, pushing its findings; returns its coverage.
pub(crate) fn evaluate_rule(
    rule: &'static str,
    input: &InsightsInput,
    lcp: &Result<LcpAttribution, &'static str>,
    cls: &ClsAttribution,
    out: &mut Vec<InsightFinding>,
) -> RuleCoverage {
    match rule {
        "lcpBreakdown" => lcp_breakdown(lcp, out),
        "renderBlocking" => render_blocking(input, out),
        "documentLatency" => document_latency(input, out),
        "imageDelivery" => image_delivery(input, out),
        "clsCulprits" => cls_culprits(cls, out),
        "longTaskAttribution" => long_tasks(input, out),
        "thirdParties" => third_parties(input, out),
        "cacheHeaders" => cache_headers(input, out),
        _ => no_data(rule, "unknown rule"),
    }
}

fn lcp_breakdown(
    lcp: &Result<LcpAttribution, &'static str>,
    out: &mut Vec<InsightFinding>,
) -> RuleCoverage {
    let lcp = match lcp {
        Ok(lcp) => lcp,
        Err(_) => return no_data("lcpBreakdown", "no LCP entry"),
    };
    if lcp.lcp_ms > LCP_GOOD_MS {
        let hint =
            insight_hint("lcpBreakdown", Some(lcp.dominant_phase)).map_or("", InsightHint::en);
        out.push(finding(
            "lcpBreakdown",
            "page",
            json!({
                "lcpMs": lcp.lcp_ms, "kind": lcp.kind, "url": lcp.url,
                "cached": lcp.cached, "phases": lcp.phases,
                "dominantPhase": lcp.dominant_phase, "thresholdMs": LCP_GOOD_MS,
            }),
            None,
            None,
            hint.to_string(),
            lcp.element.clone(),
            lcp.lcp_ms,
        ));
    }
    coverage("lcpBreakdown", 1)
}

fn render_blocking(input: &InsightsInput, out: &mut Vec<InsightFinding>) -> RuleCoverage {
    if input.resources.is_empty() {
        return no_data("renderBlocking", "no Resource Timing entries");
    }
    let ttfb = input.navigation.as_ref().map_or(0.0, |n| n.response_start);
    for resource in &input.resources {
        if resource.render_blocking_status.as_deref() != Some("blocking") {
            continue;
        }
        let load_ms = resource.response_end - resource.start_time;
        if load_ms < RENDER_BLOCKING_MIN_MS {
            continue;
        }
        // Upper bound of what deferring it could give the first paint: the part of its
        // load that happened between the first byte and FCP.
        let savings = input
            .fcp
            .map(|fcp| (resource.response_end.min(fcp) - resource.start_time.max(ttfb)).max(0.0));
        let url = bare_url(&resource.name);
        out.push(finding(
            "renderBlocking",
            &url,
            json!({
                "url": url, "initiatorType": resource.initiator_type,
                "loadMs": round_ms(load_ms), "startMs": round_ms(resource.start_time),
                "endMs": round_ms(resource.response_end), "fcpMs": input.fcp,
                "transferBytes": resource.transfer_size,
            }),
            savings,
            None,
            InsightHint::RenderBlocking.en().to_string(),
            None,
            savings.unwrap_or(load_ms),
        ));
    }
    coverage("renderBlocking", input.resources.len())
}

fn document_latency(input: &InsightsInput, out: &mut Vec<InsightFinding>) -> RuleCoverage {
    let Some(nav) = &input.navigation else {
        return no_data("documentLatency", "no Navigation Timing entry");
    };
    let redirect_ms = match (nav.redirect_start, nav.redirect_end) {
        (Some(start), Some(end)) if end > start => Some(end - start),
        _ => None,
    };
    let redirected = nav.redirect_count > 0 || redirect_ms.is_some();
    let compressed = nav.content_encoding.as_deref().map(|encoding| {
        let encoding = encoding.trim().to_ascii_lowercase();
        !(encoding.is_empty() || encoding == "identity")
    });
    let compressible = nav
        .decoded_body_size
        .is_some_and(|size| size >= DOCUMENT_COMPRESSION_MIN_BYTES);
    let mut failed = Vec::new();
    if redirected {
        failed.push("redirects");
    }
    if nav.response_start > DOCUMENT_TTFB_MAX_MS {
        failed.push("serverResponse");
    }
    if compressed == Some(false) && compressible {
        failed.push("compression");
    }
    if !failed.is_empty() {
        out.push(finding(
            "documentLatency",
            "page",
            json!({
                "ttfbMs": round_ms(nav.response_start), "redirectMs": redirect_ms.map(round_ms),
                "redirectCount": nav.redirect_count, "compressed": compressed,
                "encodedBodySize": nav.encoded_body_size, "decodedBodySize": nav.decoded_body_size,
                "failed": failed, "ttfbThresholdMs": DOCUMENT_TTFB_MAX_MS,
            }),
            // Only the redirect time is measured; a faster server is not a number we have.
            redirect_ms,
            None,
            InsightHint::DocumentLatency.en().to_string(),
            None,
            nav.response_start,
        ));
    }
    coverage("documentLatency", 1)
}

fn image_delivery(input: &InsightsInput, out: &mut Vec<InsightFinding>) -> RuleCoverage {
    if input.images.is_empty() {
        return no_data("imageDelivery", "no image observations");
    }
    let dpr = if input.dpr.is_finite() && input.dpr > 0.0 {
        input.dpr
    } else {
        1.0
    };
    for image in &input.images {
        let natural = image.natural_width as f64 * image.natural_height as f64;
        let needed = (image.display_width * dpr).max(0.0) * (image.display_height * dpr).max(0.0);
        if natural <= 0.0 || needed <= 0.0 || natural <= needed * IMAGE_OVERSIZE_FACTOR {
            continue;
        }
        let wasted = image
            .transfer_size
            .filter(|size| *size > 0)
            .map(|size| (size as f64 * (1.0 - needed / natural)).round() as u64);
        if wasted.is_some_and(|bytes| bytes < IMAGE_MIN_WASTED_BYTES) {
            continue;
        }
        let url = bare_url(&image.url);
        out.push(finding(
            "imageDelivery",
            &url,
            json!({
                "url": url, "naturalWidth": image.natural_width, "naturalHeight": image.natural_height,
                "displayWidth": image.display_width, "displayHeight": image.display_height,
                "dpr": dpr, "transferBytes": image.transfer_size,
                "wastedRatio": round_score(1.0 - needed / natural),
            }),
            None,
            wasted,
            InsightHint::ImageDelivery.en().to_string(),
            image.element.clone(),
            wasted.map_or(natural / needed, |bytes| bytes as f64),
        ));
    }
    coverage("imageDelivery", input.images.len())
}

fn cls_culprits(cls: &ClsAttribution, out: &mut Vec<InsightFinding>) -> RuleCoverage {
    for culprit in &cls.elements {
        if culprit.score < CLS_CULPRIT_MIN_SCORE {
            continue;
        }
        out.push(finding(
            "clsCulprits",
            &culprit.element.canonical(),
            json!({
                "score": round_score(culprit.score), "shifts": culprit.shifts,
                "cls": round_score(cls.value), "thresholdScore": CLS_CULPRIT_MIN_SCORE,
            }),
            None,
            None,
            InsightHint::ClsCulprits.en().to_string(),
            Some(culprit.element.clone()),
            culprit.score,
        ));
    }
    coverage("clsCulprits", cls.shift_count as usize)
}

fn long_tasks(input: &InsightsInput, out: &mut Vec<InsightFinding>) -> RuleCoverage {
    let Some(tasks) = &input.long_tasks else {
        return no_data(
            "longTaskAttribution",
            "no trace for this space: run trace start/stop first",
        );
    };
    // (url, function) → (count, total ms, blocking ms, longest ms)
    let mut groups: BTreeMap<(String, String), (u32, f64, f64, f64)> = BTreeMap::new();
    for task in tasks
        .iter()
        .filter(|t| t.duration_ms >= LONG_TASK_BLOCKING_MS)
    {
        let url = task.url.as_deref().map(bare_url).unwrap_or_default();
        let function = task.function.clone().unwrap_or_default();
        let entry = groups.entry((url, function)).or_default();
        entry.0 += 1;
        entry.1 += task.duration_ms;
        entry.2 += task.duration_ms - LONG_TASK_BLOCKING_MS;
        entry.3 = entry.3.max(task.duration_ms);
    }
    for ((url, function), (count, total, blocking, longest)) in groups {
        let key = format!("{url}\n{function}");
        out.push(finding(
            "longTaskAttribution",
            &key,
            json!({
                "url": (!url.is_empty()).then_some(&url),
                "function": (!function.is_empty()).then_some(&function),
                "count": count, "totalMs": round_ms(total), "longestMs": round_ms(longest),
                "blockingMs": round_ms(blocking),
            }),
            Some(blocking),
            None,
            InsightHint::LongTask.en().to_string(),
            None,
            blocking,
        ));
    }
    coverage("longTaskAttribution", tasks.len())
}

fn third_parties(input: &InsightsInput, out: &mut Vec<InsightFinding>) -> RuleCoverage {
    if input.resources.is_empty() {
        return no_data("thirdParties", "no Resource Timing entries");
    }
    let Some(page) = host_of(&input.url).map(|h| registrable_domain(&h)) else {
        return no_data("thirdParties", "the page URL has no host");
    };
    // domain → (requests, bytes, long-task ms, blocking ms)
    let mut domains: BTreeMap<String, (u32, u64, f64, f64)> = BTreeMap::new();
    for resource in &input.resources {
        let Some(domain) = host_of(&resource.name).map(|h| registrable_domain(&h)) else {
            continue;
        };
        if domain != page {
            let entry = domains.entry(domain).or_default();
            entry.0 += 1;
            entry.1 += resource.transfer_size.unwrap_or(0);
        }
    }
    for task in input.long_tasks.iter().flatten() {
        let Some(domain) = task
            .url
            .as_deref()
            .and_then(host_of)
            .map(|h| registrable_domain(&h))
        else {
            continue;
        };
        if domain != page {
            let entry = domains.entry(domain).or_default();
            entry.2 += task.duration_ms;
            entry.3 += (task.duration_ms - LONG_TASK_BLOCKING_MS).max(0.0);
        }
    }
    let checked = domains.len();
    for (domain, (requests, bytes, main_ms, blocking)) in domains {
        if bytes < THIRD_PARTY_MIN_BYTES && main_ms < THIRD_PARTY_MIN_MAIN_THREAD_MS {
            continue;
        }
        out.push(finding(
            "thirdParties",
            &domain,
            json!({
                "domain": domain, "requests": requests, "transferBytes": bytes,
                "mainThreadMs": round_ms(main_ms), "blockingMs": round_ms(blocking),
                "traced": input.long_tasks.is_some(),
            }),
            (blocking > 0.0).then_some(blocking),
            None,
            InsightHint::ThirdParties.en().to_string(),
            None,
            bytes as f64 + main_ms,
        ));
    }
    coverage("thirdParties", checked)
}

fn cache_headers(input: &InsightsInput, out: &mut Vec<InsightFinding>) -> RuleCoverage {
    let known: Vec<&ResourceTiming> = input
        .resources
        .iter()
        .filter(|r| r.headers_known && STATIC_INITIATORS.contains(&r.initiator_type.as_str()))
        .collect();
    if known.is_empty() {
        return no_data(
            "cacheHeaders",
            "no static resource with known response headers",
        );
    }
    for resource in &known {
        let bytes = resource.transfer_size.unwrap_or(0);
        if bytes == 0 {
            continue; // served from the cache already
        }
        let ttl = resource
            .cache_control
            .as_deref()
            .and_then(cache_ttl_seconds);
        if ttl.is_some_and(|ttl| ttl >= CACHE_MIN_TTL_SECONDS) {
            continue;
        }
        let url = bare_url(&resource.name);
        out.push(finding(
            "cacheHeaders",
            &url,
            json!({
                "url": url, "initiatorType": resource.initiator_type,
                "cacheControl": resource.cache_control, "ttlSeconds": ttl,
                "transferBytes": bytes, "minTtlSeconds": CACHE_MIN_TTL_SECONDS,
            }),
            None,
            Some(bytes),
            InsightHint::CacheHeaders.en().to_string(),
            None,
            bytes as f64,
        ));
    }
    coverage("cacheHeaders", known.len())
}
