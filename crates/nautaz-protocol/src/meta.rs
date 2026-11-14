//! `meta`: structured page metadata for SEO and `<head>` analysis. The probe only reads the
//! DOM (it never runs page scripts or fetches anything); normalization, URL/secret redaction,
//! robots parsing, hreflang validation, JSON-LD parsing and the issue rules are pure.
//! Every issue threshold is a documented heuristic, not a search-engine rule.

use super::*;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub const DEFAULT_META_LIMIT: u32 = 50;
pub const MAX_META_LIMIT: u32 = 500;
pub const DEFAULT_META_MAX_CHARS: u32 = 1_000;
pub const MAX_META_MAX_CHARS: u32 = 20_000;
/// Heuristic: titles longer than this are often cut in result pages.
pub const META_TITLE_MAX_CHARS: usize = 60;
/// Heuristic: descriptions longer than this are often cut in result pages.
pub const META_DESCRIPTION_MAX_CHARS: usize = 160;
pub const META_HEADING_TEXT_CHARS: usize = 200;
/// A parsed JSON-LD block larger than this is reported without its `data`.
pub const MAX_JSONLD_DATA_BYTES: usize = 20_000;
pub const META_ISSUES_NOTE: &str = "Issue thresholds (title > 60 chars, description > 160 chars, …) are heuristics, not search-engine rules.";

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum MetaSection {
    Basic,
    Meta,
    Links,
    Og,
    Twitter,
    Jsonld,
    Headings,
    Images,
    Hreflang,
    Robots,
    Head,
}
impl MetaSection {
    pub const DEFAULT: [MetaSection; 10] = [
        Self::Basic,
        Self::Meta,
        Self::Links,
        Self::Og,
        Self::Twitter,
        Self::Jsonld,
        Self::Headings,
        Self::Images,
        Self::Hreflang,
        Self::Robots,
    ];
}

fn default_meta_limit() -> u32 {
    DEFAULT_META_LIMIT
}
fn default_meta_max_chars() -> u32 {
    DEFAULT_META_MAX_CHARS
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MetaQuery {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub space: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sections: Option<Vec<MetaSection>>,
    #[serde(default = "default_meta_limit")]
    pub limit: u32,
    #[serde(default = "default_meta_max_chars")]
    pub max_chars: u32,
    #[serde(rename = "as", default, skip_serializing_if = "Option::is_none")]
    pub as_var: Option<String>,
}
impl Default for MetaQuery {
    fn default() -> Self {
        Self {
            space: String::new(),
            sections: None,
            limit: DEFAULT_META_LIMIT,
            max_chars: DEFAULT_META_MAX_CHARS,
            as_var: None,
        }
    }
}
impl MetaQuery {
    pub fn validate(&self) -> Result<(), CommandError> {
        if !(1..=MAX_META_LIMIT).contains(&self.limit) {
            return Err(CommandError::invalid_argument(format!(
                "meta limit must be 1..={MAX_META_LIMIT}"
            )));
        }
        if !(1..=MAX_META_MAX_CHARS).contains(&self.max_chars) {
            return Err(CommandError::invalid_argument(format!(
                "meta maxChars must be 1..={MAX_META_MAX_CHARS}"
            )));
        }
        if self.sections.as_ref().is_some_and(Vec::is_empty) {
            return Err(CommandError::invalid_argument(
                "meta sections cannot be empty; omit it for the default set",
            ));
        }
        Ok(())
    }
    pub fn selected(&self) -> BTreeSet<MetaSection> {
        match &self.sections {
            Some(sections) => sections.iter().copied().collect(),
            None => MetaSection::DEFAULT.into_iter().collect(),
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct MetaTag {
    pub name: Option<String>,
    pub property: Option<String>,
    pub http_equiv: Option<String>,
    pub charset: Option<String>,
    pub itemprop: Option<String>,
    pub content: Option<String>,
}
impl MetaTag {
    fn key(&self) -> Option<&str> {
        self.name
            .as_deref()
            .or(self.property.as_deref())
            .or(self.http_equiv.as_deref())
            .or(self.itemprop.as_deref())
    }
    fn named(&self, wanted: &str) -> bool {
        self.name
            .as_deref()
            .is_some_and(|name| name.trim().eq_ignore_ascii_case(wanted))
    }
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct LinkTag {
    pub rel: Option<String>,
    pub href: Option<String>,
    pub hreflang: Option<String>,
    #[serde(rename = "type")]
    pub link_type: Option<String>,
    pub media: Option<String>,
    pub sizes: Option<String>,
    #[serde(rename = "as")]
    pub as_type: Option<String>,
    pub crossorigin: Option<String>,
}
impl LinkTag {
    fn has_rel(&self, wanted: &str) -> bool {
        self.rel.as_deref().is_some_and(|rel| {
            rel.split_ascii_whitespace()
                .any(|token| token.eq_ignore_ascii_case(wanted))
        })
    }
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct RawHeading {
    pub level: u8,
    pub text: String,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct RawImage {
    pub src: Option<String>,
    /// `None` when the `alt` attribute is missing (`""` is a decorative image).
    pub alt: Option<String>,
    pub loading: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct HeadElement {
    pub tag: String,
    pub attrs: BTreeMap<String, String>,
    pub text: Option<String>,
}

/// What the meta probe reads from the live document.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct MetaRaw {
    pub title: String,
    pub lang: Option<String>,
    pub dir: Option<String>,
    pub charset: Option<String>,
    pub doctype: Option<String>,
    pub content_type: Option<String>,
    #[serde(rename = "documentURL")]
    pub document_url: String,
    pub base_href: Option<String>,
    pub metas: Vec<MetaTag>,
    pub links: Vec<LinkTag>,
    pub jsonld: Vec<String>,
    pub headings: Vec<RawHeading>,
    pub images: Vec<RawImage>,
    pub images_total: u32,
    pub head: Vec<HeadElement>,
    pub microdata: u32,
    pub rdfa: u32,
}

/// Host-side facts the probe cannot see.
#[derive(Debug, Clone, Default)]
pub struct MetaContext {
    pub final_url: String,
    pub navigation_id: u64,
    /// `X-Robots-Tag` of the main document response, when the engine saw it.
    pub x_robots_tag: Option<String>,
}

fn cut(value: &str, max: usize) -> (String, bool) {
    if value.chars().count() <= max {
        (value.to_string(), false)
    } else {
        (value.chars().take(max).collect(), true)
    }
}
fn looks_like_url(value: &str) -> bool {
    let lower = value.trim_start().to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("//")
}
fn redact_maybe_url(value: &str) -> String {
    if looks_like_url(value) {
        redact_display_url(value.trim())
    } else {
        value.to_string()
    }
}
fn optional(value: &Option<String>) -> Value {
    match value.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
        Some(value) => json!(value),
        None => Value::Null,
    }
}

/// Parsed robots directives (`<meta name="robots">`, `googlebot`, `X-Robots-Tag`).
#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RobotsDirectives {
    #[serde(skip_serializing_if = "is_false")]
    pub noindex: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub nofollow: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub noarchive: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub nosnippet: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub noimageindex: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub notranslate: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_snippet: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_image_preview: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_video_preview: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unavailable_after: Option<String>,
    /// User agents named by `X-Robots-Tag` prefixes (`googlebot: noindex`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub agents: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unknown: Vec<String>,
}
fn is_false(value: &bool) -> bool {
    !*value
}
impl RobotsDirectives {
    fn merge(&mut self, other: &Self) {
        self.noindex |= other.noindex;
        self.nofollow |= other.nofollow;
        self.noarchive |= other.noarchive;
        self.nosnippet |= other.nosnippet;
        self.noimageindex |= other.noimageindex;
        self.notranslate |= other.notranslate;
        self.max_snippet = self.max_snippet.or(other.max_snippet);
        self.max_image_preview = self
            .max_image_preview
            .clone()
            .or(other.max_image_preview.clone());
        self.max_video_preview = self.max_video_preview.or(other.max_video_preview);
        self.unavailable_after = self
            .unavailable_after
            .clone()
            .or(other.unavailable_after.clone());
    }
}

/// Parse a comma-separated robots directive list. `none` = `noindex, nofollow`; `all`,
/// `index` and `follow` are the defaults. Valued directives (`max-snippet:0`) keep their
/// value; any other `name: directive` (as in `X-Robots-Tag: googlebot: noindex`) is read
/// as a user-agent prefix.
pub fn parse_robots_directives(raw: &str) -> RobotsDirectives {
    let mut parsed = RobotsDirectives::default();
    for part in raw.split(',') {
        let mut token = part.trim().to_ascii_lowercase();
        if token.is_empty() {
            continue;
        }
        if let Some((name, value)) = token.clone().split_once(':') {
            let (name, value) = (name.trim().to_string(), value.trim().to_string());
            match name.as_str() {
                "max-snippet" => {
                    parsed.max_snippet = value.parse().ok();
                    continue;
                }
                "max-video-preview" => {
                    parsed.max_video_preview = value.parse().ok();
                    continue;
                }
                "max-image-preview" => {
                    parsed.max_image_preview = Some(value);
                    continue;
                }
                "unavailable_after" => {
                    parsed.unavailable_after =
                        Some(part.trim()[name.len() + 1..].trim().to_string());
                    continue;
                }
                _ => {
                    if !parsed.agents.contains(&name) {
                        parsed.agents.push(name);
                    }
                    token = value;
                }
            }
        }
        match token.as_str() {
            "noindex" => parsed.noindex = true,
            "nofollow" => parsed.nofollow = true,
            "none" => {
                parsed.noindex = true;
                parsed.nofollow = true;
            }
            "noarchive" | "nocache" => parsed.noarchive = true,
            "nosnippet" => parsed.nosnippet = true,
            "noimageindex" => parsed.noimageindex = true,
            "notranslate" => parsed.notranslate = true,
            "all" | "index" | "follow" | "" => {}
            other => parsed.unknown.push(other.to_string()),
        }
    }
    parsed
}

fn is_robots_meta(name: &str) -> bool {
    let name = name.trim().to_ascii_lowercase();
    name == "robots" || name.ends_with("bot") || name.starts_with("googlebot")
}

/// `hreflang` alternates with validation hints.
pub fn hreflang_report(links: &[LinkTag], self_urls: &[String]) -> Value {
    let mut alternates = Vec::new();
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    let mut invalid = BTreeSet::new();
    let mut self_reference = false;
    for link in links.iter().filter(|link| link.has_rel("alternate")) {
        let Some(code) = link
            .hreflang
            .as_deref()
            .map(str::trim)
            .filter(|c| !c.is_empty())
        else {
            continue;
        };
        let href = link.href.clone().unwrap_or_default();
        let normalized = code.to_ascii_lowercase();
        *seen.entry(normalized.clone()).or_default() += 1;
        if !valid_hreflang(code) {
            invalid.insert(code.to_string());
        }
        if self_urls.iter().any(|url| same_url(url, &href)) {
            self_reference = true;
        }
        alternates.push(json!({"hreflang": code, "href": redact_display_url(&href)}));
    }
    let duplicates: Vec<&String> = seen
        .iter()
        .filter(|(_, n)| **n > 1)
        .map(|(code, _)| code)
        .collect();
    json!({
        "alternates": alternates,
        "total": alternates.len(),
        "duplicates": duplicates,
        "missingXDefault": !alternates.is_empty() && !seen.contains_key("x-default"),
        "selfReference": self_reference,
        "invalid": invalid,
    })
}

/// BCP 47-ish check used for hints only: `x-default`, `ll`, `lll`, `ll-RR`, `ll-Script`,
/// `ll-Script-RR` and `ll-419`.
pub fn valid_hreflang(code: &str) -> bool {
    if code.eq_ignore_ascii_case("x-default") {
        return true;
    }
    let mut parts = code.split('-');
    let Some(language) = parts.next() else {
        return false;
    };
    if !(2..=3).contains(&language.len()) || !language.chars().all(|c| c.is_ascii_alphabetic()) {
        return false;
    }
    let rest: Vec<&str> = parts.collect();
    if rest.len() > 2 {
        return false;
    }
    rest.iter().all(|part| {
        (part.len() == 2 && part.chars().all(|c| c.is_ascii_alphabetic()))
            || (part.len() == 3 && part.chars().all(|c| c.is_ascii_digit()))
            || (part.len() == 4 && part.chars().all(|c| c.is_ascii_alphabetic()))
    })
}

fn same_url(a: &str, b: &str) -> bool {
    match (url::Url::parse(a), url::Url::parse(b)) {
        (Ok(mut a), Ok(mut b)) => {
            a.set_fragment(None);
            b.set_fragment(None);
            a.as_str().trim_end_matches('/') == b.as_str().trim_end_matches('/')
        }
        _ => a == b,
    }
}

fn collect_types(value: &Value, types: &mut Vec<String>, depth: usize) {
    if depth > 3 {
        return;
    }
    match value {
        Value::Object(map) => {
            match map.get("@type") {
                Some(Value::String(kind)) => types.push(kind.clone()),
                Some(Value::Array(kinds)) => {
                    types.extend(kinds.iter().filter_map(Value::as_str).map(str::to_string))
                }
                _ => {}
            }
            if let Some(graph) = map.get("@graph") {
                collect_types(graph, types, depth + 1);
            }
        }
        Value::Array(items) => items
            .iter()
            .for_each(|item| collect_types(item, types, depth + 1)),
        _ => {}
    }
}

fn redact_json_strings(value: &mut Value, max_chars: usize) {
    match value {
        Value::String(text) => {
            let redacted = redact_maybe_url(text);
            *text = cut(&redacted, max_chars).0;
        }
        Value::Array(items) => items
            .iter_mut()
            .for_each(|item| redact_json_strings(item, max_chars)),
        Value::Object(map) => map
            .values_mut()
            .for_each(|item| redact_json_strings(item, max_chars)),
        _ => {}
    }
}

/// Parse every `application/ld+json` block on its own: a parse error is reported for that
/// block (`ok:false`) and never fails the command.
pub fn parse_jsonld_blocks(blocks: &[String], max_chars: usize) -> Vec<Value> {
    blocks
        .iter()
        .enumerate()
        .map(|(index, raw)| {
            let trimmed = raw.trim();
            let trimmed = trimmed
                .strip_prefix("<!--")
                .and_then(|inner| inner.strip_suffix("-->"))
                .unwrap_or(trimmed);
            match serde_json::from_str::<Value>(trimmed) {
                Ok(mut data) => {
                    let mut types = Vec::new();
                    collect_types(&data, &mut types, 0);
                    types.dedup();
                    redact_json_strings(&mut data, max_chars);
                    let bytes = serde_json::to_vec(&data).map(|b| b.len()).unwrap_or(0);
                    let mut entry = json!({"index": index, "ok": true, "types": types});
                    if bytes > MAX_JSONLD_DATA_BYTES {
                        entry["dataOmitted"] = json!(true);
                        entry["bytes"] = json!(bytes);
                    } else {
                        entry["data"] = data;
                    }
                    entry
                }
                Err(error) => json!({
                    "index": index,
                    "ok": false,
                    "error": error.to_string(),
                    "bytes": raw.len(),
                }),
            }
        })
        .collect()
}

fn issue(code: &str, severity: &str, message: String) -> Value {
    json!({"code": code, "severity": severity, "message": message})
}

/// Normalized facts the issue rules read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MetaFacts {
    pub title: String,
    pub description: Option<String>,
    pub canonicals: Vec<String>,
    pub final_url: String,
    pub lang: Option<String>,
    pub viewport: bool,
    pub h1_count: usize,
    pub empty_headings: usize,
    pub skipped_levels: usize,
    pub images_without_alt: usize,
    pub invalid_jsonld: usize,
    pub robots: RobotsDirectives,
    pub hreflang_total: usize,
    pub hreflang_missing_x_default: bool,
    pub hreflang_duplicates: usize,
    pub hreflang_invalid: usize,
}

/// Deterministic, factual SEO checks in a fixed rule order.
pub fn meta_issues(facts: &MetaFacts) -> Vec<Value> {
    let mut issues = Vec::new();
    let title_chars = facts.title.trim().chars().count();
    if title_chars == 0 {
        issues.push(issue(
            "MISSING_TITLE",
            "error",
            "the document has no <title> text".into(),
        ));
    } else if title_chars > META_TITLE_MAX_CHARS {
        issues.push(issue(
            "TITLE_TOO_LONG",
            "warning",
            format!("title has {title_chars} chars (heuristic limit {META_TITLE_MAX_CHARS})"),
        ));
    }
    match facts
        .description
        .as_deref()
        .map(str::trim)
        .filter(|d| !d.is_empty())
    {
        None => issues.push(issue(
            "MISSING_DESCRIPTION",
            "warning",
            "no non-empty <meta name=\"description\">".into(),
        )),
        Some(description) => {
            let chars = description.chars().count();
            if chars > META_DESCRIPTION_MAX_CHARS {
                issues.push(issue(
                    "DESCRIPTION_TOO_LONG",
                    "warning",
                    format!("description has {chars} chars (heuristic limit {META_DESCRIPTION_MAX_CHARS})"),
                ));
            }
        }
    }
    match facts.h1_count {
        0 => issues.push(issue("NO_H1", "warning", "no visible <h1> heading".into())),
        1 => {}
        n => issues.push(issue(
            "MULTIPLE_H1",
            "warning",
            format!("{n} <h1> headings"),
        )),
    }
    if facts.empty_headings > 0 {
        issues.push(issue(
            "EMPTY_HEADING",
            "info",
            format!("{} heading(s) without text", facts.empty_headings),
        ));
    }
    if facts.skipped_levels > 0 {
        issues.push(issue(
            "SKIPPED_HEADING_LEVEL",
            "info",
            format!(
                "{} heading level jump(s) of more than one",
                facts.skipped_levels
            ),
        ));
    }
    match facts.canonicals.as_slice() {
        [] => issues.push(issue(
            "MISSING_CANONICAL",
            "warning",
            "no <link rel=\"canonical\">".into(),
        )),
        [canonical, rest @ ..] => {
            if !rest.is_empty() {
                issues.push(issue(
                    "MULTIPLE_CANONICAL",
                    "warning",
                    format!("{} canonical links", facts.canonicals.len()),
                ));
            }
            let base = url::Url::parse(&facts.final_url).ok();
            let resolved = match &base {
                Some(base) => base.join(canonical).ok(),
                None => url::Url::parse(canonical).ok(),
            };
            if let (Some(base), Some(resolved)) = (&base, &resolved)
                && base.origin() != resolved.origin()
            {
                issues.push(issue(
                    "CANONICAL_CROSS_ORIGIN",
                    "warning",
                    format!(
                        "canonical origin {} differs from the page origin {}",
                        resolved.origin().ascii_serialization(),
                        base.origin().ascii_serialization()
                    ),
                ));
            }
        }
    }
    if facts.robots.noindex {
        issues.push(issue(
            "NOINDEX",
            "warning",
            "robots directives include noindex".into(),
        ));
    }
    if facts.robots.nofollow {
        issues.push(issue(
            "NOFOLLOW",
            "info",
            "robots directives include nofollow".into(),
        ));
    }
    if facts
        .lang
        .as_deref()
        .map(str::trim)
        .is_none_or(str::is_empty)
    {
        issues.push(issue(
            "MISSING_LANG",
            "warning",
            "<html> has no lang attribute".into(),
        ));
    }
    if !facts.viewport {
        issues.push(issue(
            "MISSING_VIEWPORT",
            "warning",
            "no <meta name=\"viewport\">".into(),
        ));
    }
    if facts.images_without_alt > 0 {
        issues.push(issue(
            "IMAGES_WITHOUT_ALT",
            "warning",
            format!(
                "{} image(s) without an alt attribute",
                facts.images_without_alt
            ),
        ));
    }
    if facts.invalid_jsonld > 0 {
        issues.push(issue(
            "INVALID_JSONLD",
            "error",
            format!("{} JSON-LD block(s) do not parse", facts.invalid_jsonld),
        ));
    }
    if facts.hreflang_total > 0 && facts.hreflang_missing_x_default {
        issues.push(issue(
            "HREFLANG_NO_X_DEFAULT",
            "warning",
            "hreflang alternates without x-default".into(),
        ));
    }
    if facts.hreflang_duplicates > 0 {
        issues.push(issue(
            "HREFLANG_DUPLICATE",
            "warning",
            format!("{} hreflang code(s) repeated", facts.hreflang_duplicates),
        ));
    }
    if facts.hreflang_invalid > 0 {
        issues.push(issue(
            "HREFLANG_INVALID_CODE",
            "warning",
            format!("{} hreflang code(s) look invalid", facts.hreflang_invalid),
        ));
    }
    issues
}

fn list(items: Vec<Value>, limit: usize) -> Value {
    let total = items.len();
    let items: Vec<Value> = items.into_iter().take(limit).collect();
    json!({"items": items, "total": total, "truncated": total > limit})
}

fn key_values(metas: &[MetaTag], prefix: &str, max_chars: usize, limit: usize) -> Value {
    let mut map: Map<String, Value> = Map::new();
    for meta in metas {
        let Some(key) = meta.property.as_deref().or(meta.name.as_deref()) else {
            continue;
        };
        let key = key.trim().to_ascii_lowercase();
        if !key.starts_with(prefix) {
            continue;
        }
        let content = meta.content.clone().unwrap_or_default();
        let value = json!(cut(&redact_maybe_url(content.trim()), max_chars).0);
        let full = map.len() >= limit;
        match map.get_mut(&key) {
            Some(Value::Array(values)) => values.push(value),
            Some(existing) => {
                let first = existing.take();
                *existing = json!([first, value]);
            }
            None if !full => {
                map.insert(key, value);
            }
            None => {}
        }
    }
    Value::Object(map)
}

/// Build the `meta` result. `issues` is always present; the rest follows `sections`.
pub fn build_meta_result(raw: &MetaRaw, query: &MetaQuery, context: &MetaContext) -> Value {
    let sections = query.selected();
    let limit = query.limit as usize;
    let max_chars = query.max_chars as usize;
    let content_of = |wanted: &str| {
        raw.metas
            .iter()
            .find(|meta| meta.named(wanted))
            .and_then(|meta| meta.content.clone())
    };
    let canonicals: Vec<String> = raw
        .links
        .iter()
        .filter(|link| link.has_rel("canonical"))
        .filter_map(|link| link.href.clone())
        .collect();
    let description = content_of("description");
    let viewport = content_of("viewport");

    // Robots: meta directives (robots + crawler-specific) and the response header.
    let mut effective = RobotsDirectives::default();
    let mut directives = Vec::new();
    for meta in &raw.metas {
        let Some(name) = meta.name.as_deref().filter(|name| is_robots_meta(name)) else {
            continue;
        };
        let content = meta.content.clone().unwrap_or_default();
        let parsed = parse_robots_directives(&content);
        effective.merge(&parsed);
        directives.push(json!({"source": format!("meta:{}", name.trim().to_ascii_lowercase()), "raw": cut(&content, max_chars).0, "flags": parsed}));
    }
    let header = context.x_robots_tag.as_deref().map(|raw| {
        let parsed = parse_robots_directives(raw);
        effective.merge(&parsed);
        json!({"raw": cut(raw, max_chars).0, "flags": parsed})
    });

    // Headings outline and counters.
    let mut outline = Vec::new();
    let mut h1_count = 0;
    let mut empty = 0;
    let mut skipped = Vec::new();
    let mut previous: Option<u8> = None;
    for (index, heading) in raw.headings.iter().enumerate() {
        let text = heading
            .text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if heading.level == 1 {
            h1_count += 1;
        }
        if text.is_empty() {
            empty += 1;
        }
        if let Some(previous) = previous
            && heading.level > previous + 1
        {
            skipped.push(json!({"index": index, "from": previous, "to": heading.level}));
        }
        previous = Some(heading.level);
        let (text, truncated) = cut(&text, META_HEADING_TEXT_CHARS);
        let mut entry = json!({"level": heading.level, "text": text});
        if truncated {
            entry["textTruncated"] = json!(true);
        }
        outline.push(entry);
    }

    // Images.
    let without_alt: Vec<&RawImage> = raw
        .images
        .iter()
        .filter(|image| image.alt.is_none())
        .collect();
    let images_total = (raw.images_total as usize).max(raw.images.len());
    let mut loading = BTreeMap::from([("lazy", 0u32), ("eager", 0), ("auto", 0)]);
    for image in &raw.images {
        match image
            .loading
            .as_deref()
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("lazy") => *loading.get_mut("lazy").unwrap() += 1,
            Some("eager") => *loading.get_mut("eager").unwrap() += 1,
            _ => *loading.get_mut("auto").unwrap() += 1,
        }
    }

    let jsonld = parse_jsonld_blocks(&raw.jsonld, max_chars);
    let invalid_jsonld = jsonld
        .iter()
        .filter(|block| block["ok"] == json!(false))
        .count();
    let mut self_urls = vec![context.final_url.clone()];
    self_urls.extend(canonicals.iter().cloned());
    let hreflang = hreflang_report(&raw.links, &self_urls);

    let facts = MetaFacts {
        title: raw.title.clone(),
        description: description.clone(),
        canonicals: canonicals.clone(),
        final_url: context.final_url.clone(),
        lang: raw.lang.clone(),
        viewport: viewport.as_deref().is_some_and(|v| !v.trim().is_empty()),
        h1_count,
        empty_headings: empty,
        skipped_levels: skipped.len(),
        images_without_alt: without_alt.len(),
        invalid_jsonld,
        robots: effective.clone(),
        hreflang_total: hreflang["total"].as_u64().unwrap_or(0) as usize,
        hreflang_missing_x_default: hreflang["missingXDefault"] == json!(true),
        hreflang_duplicates: hreflang["duplicates"].as_array().map_or(0, Vec::len),
        hreflang_invalid: hreflang["invalid"].as_array().map_or(0, Vec::len),
    };
    let mut result = json!({
        "issues": meta_issues(&facts),
        "issuesNote": META_ISSUES_NOTE,
        "untrusted": true,
    });
    let text =
        |value: &Option<String>| match value.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
            Some(value) => json!(cut(value, max_chars).0),
            None => Value::Null,
        };
    for section in sections {
        let (name, value) = match section {
            MetaSection::Basic => (
                "basic",
                json!({
                    "title": cut(raw.title.trim(), max_chars).0,
                    "titleLength": raw.title.trim().chars().count(),
                    "lang": optional(&raw.lang),
                    "dir": optional(&raw.dir),
                    "charset": optional(&raw.charset),
                    "viewport": text(&viewport),
                    "description": text(&description),
                    "descriptionLength": description.as_deref().map(|d| d.trim().chars().count()),
                    "canonical": canonicals.first().map(|c| redact_display_url(c)),
                    "baseHref": raw.base_href.as_deref().map(redact_display_url),
                    "documentURL": redact_display_url(&raw.document_url),
                    "finalURL": redact_display_url(&context.final_url),
                    "doctype": optional(&raw.doctype),
                    "contentType": optional(&raw.content_type),
                    "navigationId": context.navigation_id,
                    "microdataItems": raw.microdata,
                    "rdfaItems": raw.rdfa,
                }),
            ),
            MetaSection::Meta => (
                "meta",
                list(
                    raw.metas
                        .iter()
                        .map(|meta| {
                            let mut entry = Map::new();
                            for (key, value) in [
                                ("name", &meta.name),
                                ("property", &meta.property),
                                ("httpEquiv", &meta.http_equiv),
                                ("charset", &meta.charset),
                                ("itemprop", &meta.itemprop),
                            ] {
                                if let Some(value) = value {
                                    entry.insert(key.into(), json!(cut(value, max_chars).0));
                                }
                            }
                            if let Some(content) = &meta.content {
                                let sensitive = meta.key().is_some_and(sensitive_meta_name);
                                if sensitive {
                                    entry.insert("content".into(), json!("[redacted]"));
                                    entry.insert("redacted".into(), json!(true));
                                } else {
                                    let (content, truncated) =
                                        cut(&redact_maybe_url(content), max_chars);
                                    entry.insert("content".into(), json!(content));
                                    if truncated {
                                        entry.insert("contentTruncated".into(), json!(true));
                                    }
                                }
                            }
                            Value::Object(entry)
                        })
                        .collect(),
                    limit,
                ),
            ),
            MetaSection::Links => (
                "links",
                list(
                    raw.links
                        .iter()
                        .map(|link| {
                            let mut entry = Map::new();
                            for (key, value) in [
                                ("rel", &link.rel),
                                ("hreflang", &link.hreflang),
                                ("type", &link.link_type),
                                ("media", &link.media),
                                ("sizes", &link.sizes),
                                ("as", &link.as_type),
                                ("crossorigin", &link.crossorigin),
                            ] {
                                if let Some(value) = value {
                                    entry.insert(key.into(), json!(cut(value, max_chars).0));
                                }
                            }
                            if let Some(href) = &link.href {
                                entry.insert("href".into(), json!(redact_display_url(href)));
                            }
                            Value::Object(entry)
                        })
                        .collect(),
                    limit,
                ),
            ),
            MetaSection::Og => ("og", key_values(&raw.metas, "og:", max_chars, limit)),
            MetaSection::Twitter => (
                "twitter",
                key_values(&raw.metas, "twitter:", max_chars, limit),
            ),
            MetaSection::Jsonld => (
                "jsonld",
                json!({
                    "blocks": jsonld.iter().take(limit).cloned().collect::<Vec<_>>(),
                    "count": jsonld.len(),
                    "invalid": invalid_jsonld,
                    "types": jsonld.iter().flat_map(|b| b["types"].as_array().cloned().unwrap_or_default()).collect::<Vec<_>>(),
                }),
            ),
            MetaSection::Headings => (
                "headings",
                json!({
                    "outline": outline.iter().take(limit).cloned().collect::<Vec<_>>(),
                    "total": outline.len(),
                    "truncated": outline.len() > limit,
                    "h1Count": h1_count,
                    "empty": empty,
                    "skippedLevels": skipped,
                }),
            ),
            MetaSection::Images => (
                "images",
                json!({
                    "count": images_total,
                    "withoutAlt": without_alt.len(),
                    "emptyAlt": raw.images.iter().filter(|i| i.alt.as_deref() == Some("")).count(),
                    "withoutAltList": without_alt.iter().take(limit).map(|image| json!({"src": image.src.as_deref().map(redact_display_url)})).collect::<Vec<_>>(),
                    "loading": loading,
                }),
            ),
            MetaSection::Hreflang => ("hreflang", hreflang.clone()),
            MetaSection::Robots => (
                "robots",
                json!({
                    "directives": directives,
                    "xRobotsTag": header,
                    "effective": effective,
                    "robotsTxt": "not fetched",
                }),
            ),
            MetaSection::Head => (
                "head",
                list(
                    raw.head
                        .iter()
                        .map(|element| {
                            let mut attrs = Map::new();
                            let secret = element.tag == "meta"
                                && element.attrs.iter().any(|(k, v)| {
                                    matches!(
                                        k.as_str(),
                                        "name" | "property" | "http-equiv" | "itemprop"
                                    ) && sensitive_meta_name(v)
                                });
                            for (key, value) in &element.attrs {
                                let value = if secret && key == "content" {
                                    "[redacted]".to_string()
                                } else if matches!(key.as_str(), "href" | "src") {
                                    redact_display_url(value)
                                } else {
                                    redact_maybe_url(value)
                                };
                                attrs.insert(key.clone(), json!(cut(&value, max_chars).0));
                            }
                            let mut entry = json!({"tag": element.tag, "attrs": attrs});
                            if let Some(text) = &element.text {
                                entry["text"] = json!(cut(text, max_chars).0);
                            }
                            entry
                        })
                        .collect(),
                    limit,
                ),
            ),
        };
        result[name] = value;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(name: &str, content: &str) -> MetaTag {
        MetaTag {
            name: Some(name.into()),
            content: Some(content.into()),
            ..Default::default()
        }
    }
    fn property(name: &str, content: &str) -> MetaTag {
        MetaTag {
            property: Some(name.into()),
            content: Some(content.into()),
            ..Default::default()
        }
    }
    fn link(rel: &str, href: &str, hreflang: Option<&str>) -> LinkTag {
        LinkTag {
            rel: Some(rel.into()),
            href: Some(href.into()),
            hreflang: hreflang.map(str::to_string),
            ..Default::default()
        }
    }
    fn codes(value: &Value) -> Vec<String> {
        value["issues"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["code"].as_str().unwrap().to_string())
            .collect()
    }

    #[test]
    fn meta_query_validation_and_sections() {
        let q: MetaQuery = serde_json::from_value(json!({"space":"s"})).unwrap();
        q.validate().unwrap();
        assert_eq!(q.limit, 50);
        assert!(!q.selected().contains(&MetaSection::Head));
        assert_eq!(q.selected().len(), 10);
        for bad in [
            json!({"space":"s","limit":0}),
            json!({"space":"s","limit":501}),
            json!({"space":"s","maxChars":0}),
            json!({"space":"s","sections":[]}),
        ] {
            assert!(
                serde_json::from_value::<MetaQuery>(bad.clone())
                    .unwrap()
                    .validate()
                    .is_err(),
                "{bad}"
            );
        }
        assert!(
            serde_json::from_value::<MetaQuery>(json!({"space":"s","sections":["body"]})).is_err()
        );
        let q: MetaQuery =
            serde_json::from_value(json!({"space":"s","sections":["head","og"]})).unwrap();
        assert_eq!(
            q.selected().into_iter().collect::<Vec<_>>(),
            vec![MetaSection::Og, MetaSection::Head]
        );
    }

    #[test]
    fn robots_directive_parsing() {
        let parsed = parse_robots_directives(
            "NoIndex, follow, max-snippet:0, max-image-preview:large, bogus",
        );
        assert!(parsed.noindex && !parsed.nofollow);
        assert_eq!(parsed.max_snippet, Some(0));
        assert_eq!(parsed.max_image_preview.as_deref(), Some("large"));
        assert_eq!(parsed.unknown, vec!["bogus"]);
        let none = parse_robots_directives("none");
        assert!(none.noindex && none.nofollow);
        let header = parse_robots_directives(
            "googlebot: noindex, nofollow, unavailable_after: 25 Jun 2030 15:00:00 PST",
        );
        assert!(header.noindex && header.nofollow);
        assert_eq!(header.agents, vec!["googlebot"]);
        assert_eq!(
            header.unavailable_after.as_deref(),
            Some("25 Jun 2030 15:00:00 PST")
        );
        assert_eq!(
            serde_json::to_value(parse_robots_directives("index, follow")).unwrap(),
            json!({})
        );
    }

    #[test]
    fn hreflang_validation_hints() {
        let links = vec![
            link("alternate", "https://x.test/es", Some("es")),
            link("alternate", "https://x.test/en", Some("en-GB")),
            link("alternate", "https://x.test/en2", Some("en-gb")),
            link("alternate", "https://x.test/bad", Some("english")),
            link("canonical", "https://x.test/es", None),
        ];
        let report = hreflang_report(&links, &["https://x.test/es".into()]);
        assert_eq!(report["total"], json!(4));
        assert_eq!(report["duplicates"], json!(["en-gb"]));
        assert_eq!(report["missingXDefault"], json!(true));
        assert_eq!(report["selfReference"], json!(true));
        assert_eq!(report["invalid"], json!(["english"]));
        for ok in ["x-default", "es", "es-419", "zh-Hant", "zh-Hant-TW", "ast"] {
            assert!(valid_hreflang(ok), "{ok}");
        }
        let empty = hreflang_report(&[], &[]);
        assert_eq!(empty["missingXDefault"], json!(false));
    }

    #[test]
    fn jsonld_blocks_parse_independently() {
        let blocks = vec![
            r#"{"@context":"https://schema.org","@type":"Article","url":"https://x.test/a?token=zzz"}"#.to_string(),
            "{ broken".to_string(),
            r#"<!-- {"@graph":[{"@type":"Person"},{"@type":["Thing","Place"]}]} -->"#.to_string(),
        ];
        let parsed = parse_jsonld_blocks(&blocks, 1_000);
        assert_eq!(parsed[0]["ok"], json!(true));
        assert_eq!(parsed[0]["types"], json!(["Article"]));
        assert!(!parsed[0]["data"]["url"].as_str().unwrap().contains("zzz"));
        assert_eq!(parsed[1]["ok"], json!(false));
        assert!(parsed[1]["error"].is_string());
        assert_eq!(parsed[2]["types"], json!(["Person", "Thing", "Place"]));
    }

    fn rich() -> MetaRaw {
        MetaRaw {
            title: "T".repeat(70),
            lang: None,
            document_url: "https://shop.test/p?id=1&session=abc".into(),
            metas: vec![
                meta("description", &"d".repeat(170)),
                meta("robots", "noindex"),
                meta("csrf-token", "tok-SECRET"),
                meta("author", "Ada"),
                property("og:title", "Title"),
                property("og:image", "https://cdn.test/a.png?signature=xyz&w=1"),
                property("og:image", "https://cdn.test/b.png"),
                meta("twitter:card", "summary"),
            ],
            links: vec![
                link("canonical", "https://other.test/p", None),
                link("alternate", "https://shop.test/es", Some("es")),
                link("icon", "/favicon.ico", None),
            ],
            jsonld: vec![r#"{"@type":"Product"}"#.into(), "{nope".into()],
            headings: vec![
                RawHeading {
                    level: 1,
                    text: "One".into(),
                },
                RawHeading {
                    level: 1,
                    text: "Two".into(),
                },
                RawHeading {
                    level: 3,
                    text: "  ".into(),
                },
            ],
            images: vec![
                RawImage {
                    src: Some("/a.png".into()),
                    alt: None,
                    loading: Some("lazy".into()),
                },
                RawImage {
                    src: Some("/b.png".into()),
                    alt: Some(String::new()),
                    loading: None,
                },
            ],
            images_total: 2,
            ..Default::default()
        }
    }

    #[test]
    fn issue_rules_and_sections() {
        let context = MetaContext {
            final_url: "https://shop.test/p?id=1&session=abc".into(),
            navigation_id: 7,
            x_robots_tag: Some("nofollow".into()),
        };
        let value = build_meta_result(&rich(), &MetaQuery::default(), &context);
        assert_eq!(
            codes(&value),
            vec![
                "TITLE_TOO_LONG",
                "DESCRIPTION_TOO_LONG",
                "MULTIPLE_H1",
                "EMPTY_HEADING",
                "SKIPPED_HEADING_LEVEL",
                "CANONICAL_CROSS_ORIGIN",
                "NOINDEX",
                "NOFOLLOW",
                "MISSING_LANG",
                "MISSING_VIEWPORT",
                "IMAGES_WITHOUT_ALT",
                "INVALID_JSONLD",
                "HREFLANG_NO_X_DEFAULT"
            ]
        );
        let text = value.to_string();
        assert!(
            !text.contains("tok-SECRET") && !text.contains("session=abc") && !text.contains("=xyz")
        );
        assert!(value.get("head").is_none());
        assert_eq!(value["basic"]["navigationId"], json!(7));
        assert_eq!(value["basic"]["canonical"], json!("https://other.test/p"));
        assert_eq!(value["og"]["og:title"], json!("Title"));
        assert_eq!(value["og"]["og:image"].as_array().unwrap().len(), 2);
        assert_eq!(value["twitter"]["twitter:card"], json!("summary"));
        assert_eq!(
            value["robots"]["effective"],
            json!({"noindex": true, "nofollow": true})
        );
        assert_eq!(
            value["robots"]["xRobotsTag"]["flags"],
            json!({"nofollow": true})
        );
        assert_eq!(value["headings"]["h1Count"], json!(2));
        assert_eq!(
            value["headings"]["skippedLevels"],
            json!([{"index":2,"from":1,"to":3}])
        );
        assert_eq!(value["images"]["withoutAlt"], json!(1));
        assert_eq!(value["images"]["emptyAlt"], json!(1));
        assert_eq!(value["images"]["loading"]["lazy"], json!(1));
        assert_eq!(value["jsonld"]["invalid"], json!(1));
        assert_eq!(value["meta"]["items"][3]["content"], json!("Ada"));
        assert_eq!(value["meta"]["items"][2]["redacted"], json!(true));
        let limited = build_meta_result(
            &rich(),
            &MetaQuery {
                limit: 2,
                sections: Some(vec![MetaSection::Meta, MetaSection::Head]),
                ..Default::default()
            },
            &context,
        );
        assert_eq!(limited["meta"]["items"].as_array().unwrap().len(), 2);
        assert_eq!(limited["meta"]["truncated"], json!(true));
        assert!(limited.get("basic").is_none() && limited.get("head").is_some());
    }

    #[test]
    fn clean_page_has_no_issues() {
        let raw = MetaRaw {
            title: "Alan Turing".into(),
            lang: Some("es".into()),
            document_url: "https://es.test/wiki/A".into(),
            metas: vec![
                meta("description", "x"),
                meta("viewport", "width=device-width"),
            ],
            links: vec![link("canonical", "/wiki/A", None)],
            headings: vec![
                RawHeading {
                    level: 1,
                    text: "Alan".into(),
                },
                RawHeading {
                    level: 2,
                    text: "Vida".into(),
                },
            ],
            ..Default::default()
        };
        let context = MetaContext {
            final_url: "https://es.test/wiki/A".into(),
            ..Default::default()
        };
        let value = build_meta_result(&raw, &MetaQuery::default(), &context);
        assert_eq!(codes(&value), Vec::<String>::new());
        let missing = build_meta_result(
            &MetaRaw::default(),
            &MetaQuery::default(),
            &MetaContext::default(),
        );
        assert_eq!(
            &codes(&missing)[..4],
            [
                "MISSING_TITLE",
                "MISSING_DESCRIPTION",
                "NO_H1",
                "MISSING_CANONICAL"
            ]
        );
    }
}
