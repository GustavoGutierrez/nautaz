//! `html`: serialize one DOM block (by selector or ref) for analysis. The probe returns a
//! JSON tree of the live DOM; serialization, stripping, the attribute allowlist, value and
//! URL redaction, pretty printing and pagination are pure host-side functions.

use super::*;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The probe tree costs two JSON nesting levels per DOM level and `serde_json` stops at 128,
/// so deeper subtrees are cut (marked) at this depth.
pub const MAX_HTML_DEPTH: u32 = 60;
/// Nodes the probe serializes before it stops and reports `sourceTruncated`.
pub const MAX_HTML_SOURCE_NODES: usize = 100_000;
pub const MAX_HTML_MATCHES: u32 = 10_000;

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum HtmlMode {
    #[default]
    Outer,
    Inner,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum HtmlStrip {
    Scripts,
    Styles,
    Comments,
    Svg,
    Attributes,
}

/// Attributes kept by `strip:["attributes"]` (plus every `aria-*`).
pub const HTML_KEPT_ATTRIBUTES: [&str; 10] = [
    "id", "class", "href", "src", "name", "type", "role", "alt", "title", "for",
];
const URL_ATTRIBUTES: [&str; 9] = [
    "href",
    "src",
    "action",
    "formaction",
    "poster",
    "cite",
    "data",
    "background",
    "longdesc",
];
const VOID_ELEMENTS: [&str; 14] = [
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track",
    "wbr", "param",
];
const RAW_TEXT_ELEMENTS: [&str; 6] = ["script", "style", "xmp", "iframe", "noembed", "noframes"];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HtmlQuery {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub space: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selector: Option<String>,
    #[serde(rename = "ref", default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<u64>,
    #[serde(default)]
    pub all: bool,
    /// With `all`: which match to return (0-based); see `matchCount`/`nextIndex`.
    #[serde(default)]
    pub index: u32,
    #[serde(default)]
    pub mode: HtmlMode,
    #[serde(default)]
    pub cursor: u32,
    #[serde(default = "default_content_max_chars")]
    pub max_chars: u32,
    #[serde(default)]
    pub pretty: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub strip: Vec<HtmlStrip>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_depth: Option<u32>,
    #[serde(default = "default_true_flag")]
    pub frames: bool,
    #[serde(rename = "as", default, skip_serializing_if = "Option::is_none")]
    pub as_var: Option<String>,
}
impl Default for HtmlQuery {
    fn default() -> Self {
        Self {
            space: String::new(),
            selector: None,
            reference: None,
            revision: None,
            all: false,
            index: 0,
            mode: HtmlMode::Outer,
            cursor: 0,
            max_chars: DEFAULT_CONTENT_MAX_CHARS,
            pretty: false,
            strip: Vec::new(),
            max_depth: None,
            frames: true,
            as_var: None,
        }
    }
}
impl HtmlQuery {
    pub fn validate(&self) -> Result<(), CommandError> {
        validate_content_target(
            "html",
            "selector",
            &self.selector,
            &self.reference,
            self.revision,
        )?;
        if self.selector.is_none() && self.reference.is_none() {
            return Err(CommandError::invalid_argument(
                "html requires selector or ref",
            ));
        }
        validate_max_chars("html", self.max_chars)?;
        if self.index > 0 && !self.all {
            return Err(CommandError::invalid_argument(
                "html index requires all:true",
            ));
        }
        if self.all && self.reference.is_some() {
            return Err(CommandError::invalid_argument(
                "html all applies to a selector, not a ref",
            ));
        }
        if self.index >= MAX_HTML_MATCHES {
            return Err(CommandError::invalid_argument(format!(
                "html index must be < {MAX_HTML_MATCHES}"
            )));
        }
        if let Some(depth) = self.max_depth
            && !(1..=MAX_HTML_DEPTH).contains(&depth)
        {
            return Err(CommandError::invalid_argument(format!(
                "html maxDepth must be 1..={MAX_HTML_DEPTH}"
            )));
        }
        Ok(())
    }
    pub fn strips(&self, what: HtmlStrip) -> bool {
        self.strip.contains(&what)
    }
    pub fn selector_label(&self) -> String {
        match (&self.reference, &self.selector) {
            (Some(reference), _) => format!("ref:{reference}"),
            (None, Some(selector)) => selector.clone(),
            (None, None) => String::new(),
        }
    }
}

/// DOM node as the probe sends it: `t` = `e` (element), `x` (text) or `c` (comment).
/// Elements carry `n` (local name), `a` (attributes), `c` (children), optional `s` (open
/// shadow root children), `f` (same-origin frame `<html>` element), `r` (sensitive form
/// field) and `d` (children cut by the probe's own depth limit).
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct HtmlNode {
    pub t: String,
    #[serde(default)]
    pub n: String,
    #[serde(default)]
    pub v: String,
    #[serde(default)]
    pub a: Vec<(String, String)>,
    #[serde(default)]
    pub c: Vec<HtmlNode>,
    #[serde(default)]
    pub s: Option<Vec<HtmlNode>>,
    #[serde(default)]
    pub f: Option<Box<HtmlNode>>,
    #[serde(default)]
    pub r: bool,
    #[serde(default)]
    pub d: Option<u32>,
}

/// Meta/attribute names whose values are secrets by the shared key rules (`csrf-token`,
/// `api-key`, …). SEO names that merely contain a needle (`author`, `keywords`) are not.
pub fn sensitive_meta_name(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    if lower.is_empty()
        || lower.ends_with("author")
        || lower.contains("keywords")
        || lower.starts_with("og:")
        || lower.starts_with("twitter:")
        || lower == "description"
    {
        return false;
    }
    sensitive_query_key(&lower) || lower.contains("csrf") || lower.contains("xsrf")
}

fn escape_text(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
fn escape_attribute(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
}

fn redact_srcset(value: &str) -> String {
    value
        .split(',')
        .map(|candidate| {
            let candidate = candidate.trim();
            match candidate.split_once(char::is_whitespace) {
                Some((url, descriptor)) => {
                    format!("{} {}", redact_display_url(url), descriptor.trim())
                }
                None => redact_display_url(candidate),
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct HtmlStats {
    pub redacted_fields: u32,
    pub depth_truncated: bool,
}

struct Serializer<'a> {
    query: &'a HtmlQuery,
    out: String,
    stats: HtmlStats,
}

impl Serializer<'_> {
    fn skip(&self, node: &HtmlNode) -> bool {
        match node.t.as_str() {
            "c" => self.query.strips(HtmlStrip::Comments),
            "e" => {
                let name = node.n.as_str();
                (self.query.strips(HtmlStrip::Scripts) && name == "script")
                    || (self.query.strips(HtmlStrip::Styles)
                        && (name == "style"
                            || (name == "link"
                                && node.a.iter().any(|(k, v)| {
                                    k == "rel" && v.to_ascii_lowercase().contains("stylesheet")
                                }))))
                    || (self.query.strips(HtmlStrip::Svg) && name == "svg")
            }
            "x" => false,
            _ => true,
        }
    }

    /// Attributes after the allowlist and redaction rules, in document order.
    fn attributes(&mut self, node: &HtmlNode) -> Vec<(String, String)> {
        let name = node.n.as_str();
        let input_type = node
            .a
            .iter()
            .find(|(k, _)| k == "type")
            .map(|(_, v)| v.to_ascii_lowercase())
            .unwrap_or_default();
        let secret_field =
            node.r || (name == "input" && matches!(input_type.as_str(), "password" | "hidden"));
        let meta_secret = name == "meta"
            && node.a.iter().any(|(k, v)| {
                matches!(k.as_str(), "name" | "property" | "itemprop" | "http-equiv")
                    && sensitive_meta_name(v)
            });
        let mut kept = Vec::new();
        for (key, value) in &node.a {
            let key_lower = key.to_ascii_lowercase();
            if self.query.strips(HtmlStrip::Attributes)
                && !HTML_KEPT_ATTRIBUTES.contains(&key_lower.as_str())
                && !key_lower.starts_with("aria-")
            {
                continue;
            }
            if self.query.strips(HtmlStrip::Styles) && key_lower == "style" {
                continue;
            }
            if self.query.strips(HtmlStrip::Scripts) && key_lower.starts_with("on") {
                continue;
            }
            if key_lower == "value" && secret_field {
                self.stats.redacted_fields += 1;
                continue;
            }
            let value = if meta_secret && key_lower == "content" {
                self.stats.redacted_fields += 1;
                "[redacted]".to_string()
            } else if URL_ATTRIBUTES.contains(&key_lower.as_str()) {
                redact_display_url(value)
            } else if key_lower == "srcset" || key_lower == "imagesrcset" {
                redact_srcset(value)
            } else if sensitive_meta_name(&key_lower)
                && key_lower.starts_with("data-")
                && !value.is_empty()
            {
                "[redacted]".to_string()
            } else {
                value.clone()
            };
            kept.push((key.clone(), value));
        }
        kept
    }

    fn newline(&mut self, depth: usize) {
        if self.query.pretty {
            if !self.out.is_empty() {
                self.out.push('\n');
            }
            self.out.push_str(&"  ".repeat(depth.min(64)));
        }
    }

    fn children(&mut self, node: &HtmlNode, depth: usize, raw: bool) {
        if let Some(shadow) = &node.s {
            self.newline(depth);
            self.out.push_str("<template shadowrootmode=\"open\">");
            for child in shadow {
                self.node(child, depth + 1, false);
            }
            self.newline(depth);
            self.out.push_str("</template>");
        }
        if let Some(frame) = &node.f {
            self.node(frame, depth, false);
        }
        for child in &node.c {
            self.node(child, depth, raw);
        }
    }

    fn node(&mut self, node: &HtmlNode, depth: usize, raw: bool) {
        if self.skip(node) {
            return;
        }
        match node.t.as_str() {
            "x" => {
                if raw {
                    self.out.push_str(&node.v);
                } else if self.query.pretty {
                    let text = node.v.split_whitespace().collect::<Vec<_>>().join(" ");
                    if !text.is_empty() {
                        self.newline(depth);
                        self.out.push_str(&escape_text(&text));
                    }
                } else {
                    self.out.push_str(&escape_text(&node.v));
                }
            }
            "c" => {
                if !raw {
                    self.newline(depth);
                }
                self.out.push_str("<!--");
                self.out.push_str(&node.v.replace("-->", "--&gt;"));
                self.out.push_str("-->");
            }
            _ => self.element(node, depth, raw),
        }
    }

    fn element(&mut self, node: &HtmlNode, depth: usize, raw: bool) {
        let name = node.n.as_str();
        if !raw {
            self.newline(depth);
        }
        self.out.push('<');
        self.out.push_str(name);
        for (key, value) in self.attributes(node) {
            self.out.push(' ');
            self.out.push_str(&key);
            self.out.push_str("=\"");
            self.out.push_str(&escape_attribute(&value));
            self.out.push('"');
        }
        self.out.push('>');
        if VOID_ELEMENTS.contains(&name) {
            return;
        }
        let keep_raw =
            raw || RAW_TEXT_ELEMENTS.contains(&name) || matches!(name, "pre" | "textarea");
        let limit = self.query.max_depth.map(|d| d as usize);
        let has_content = !node.c.is_empty() || node.s.is_some() || node.f.is_some();
        let opened = self.out.len();
        if limit.is_some_and(|limit| depth + 1 > limit) && has_content {
            self.stats.depth_truncated = true;
            let count =
                node.c.len() + usize::from(node.s.is_some()) + usize::from(node.f.is_some());
            if !keep_raw {
                self.newline(depth + 1);
            }
            self.out.push_str(&format!(
                "<!-- nautaz: {count} child nodes cut at maxDepth -->"
            ));
        } else if node.r && name == "textarea" {
            self.stats.redacted_fields += 1;
            self.out.push_str("[redacted]");
        } else {
            self.children(node, depth + 1, keep_raw);
        }
        if let Some(cut) = node.d.filter(|count| *count > 0) {
            self.stats.depth_truncated = true;
            if !keep_raw {
                self.newline(depth + 1);
            }
            self.out.push_str(&format!(
                "<!-- nautaz: {cut} child nodes cut at depth limit -->"
            ));
        }
        if !keep_raw && self.out.len() > opened {
            self.newline(depth);
        }
        self.out.push_str("</");
        self.out.push_str(name);
        self.out.push('>');
    }
}

/// Serialize the probe tree: `outer` includes the element itself, `inner` only its content.
pub fn serialize_html(root: &HtmlNode, query: &HtmlQuery) -> (String, HtmlStats) {
    let mut serializer = Serializer {
        query,
        out: String::new(),
        stats: HtmlStats::default(),
    };
    match query.mode {
        HtmlMode::Outer => serializer.node(root, 0, false),
        HtmlMode::Inner => {
            if root.r && root.n == "textarea" {
                serializer.stats.redacted_fields += 1;
                serializer.out.push_str("[redacted]");
            } else {
                let raw = RAW_TEXT_ELEMENTS.contains(&root.n.as_str())
                    || matches!(root.n.as_str(), "pre" | "textarea");
                serializer.children(root, 0, raw);
            }
        }
    }
    let mut out = serializer.out;
    if query.pretty {
        out = out.trim_start_matches('\n').to_string();
    }
    (out, serializer.stats)
}

/// Build the `html` result: serialize, scrub tracked secrets from the whole block, page.
pub fn build_html_result(
    root: &HtmlNode,
    query: &HtmlQuery,
    match_count: u32,
    secrets: &SecretValues,
    source_truncated: bool,
) -> Result<Value, CommandError> {
    let (html, stats) = serialize_html(root, query);
    let html = if secrets.is_empty() {
        html
    } else {
        secrets.scrub(&html)
    };
    let page = page_content(&html, query.cursor, query.max_chars, MAX_CONTENT_PAGE_BYTES)?;
    let mut value = json!({
        "html": page.text,
        "matchCount": match_count,
        "cursor": page.cursor,
        "nextCursor": page.next_cursor,
        "totalChars": page.total_chars,
        "truncated": page.next_cursor.is_some() || source_truncated || stats.depth_truncated,
        "sourceTruncated": source_truncated,
        "depthTruncated": stats.depth_truncated,
        "redactedFields": stats.redacted_fields,
        "selector": query.selector_label(),
        "mode": match query.mode { HtmlMode::Outer => "outer", HtmlMode::Inner => "inner" },
        "untrusted": true,
    });
    if query.all {
        value["index"] = json!(query.index);
        value["nextIndex"] = json!((query.index + 1 < match_count).then_some(query.index + 1));
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(value: Value) -> HtmlNode {
        serde_json::from_value(value).unwrap()
    }
    fn q(value: Value) -> HtmlQuery {
        serde_json::from_value(value).unwrap()
    }
    fn sample() -> HtmlNode {
        tree(
            json!({"t":"e","n":"div","a":[["id","box"],["class","c"],["data-x","1"],["style","color:red"],["onclick","go()"]],"c":[
                {"t":"c","v":" note "},
                {"t":"e","n":"script","a":[],"c":[{"t":"x","v":"if (a < b) run();"}]},
                {"t":"e","n":"style","a":[],"c":[{"t":"x","v":"p > a {}"}]},
                {"t":"e","n":"p","a":[],"c":[{"t":"x","v":"A & B "},{"t":"e","n":"a","a":[["href","https://x.test/p?session=s3cr3t&q=1"],["rel","nofollow"]],"c":[{"t":"x","v":"link"}]}]},
                {"t":"e","n":"svg","a":[["viewBox","0 0 1 1"]],"c":[{"t":"e","n":"path","a":[["d","M0"]],"c":[]}]},
                {"t":"e","n":"input","a":[["type","password"],["name","pw"],["value","hunter2!"]],"c":[],"r":true},
                {"t":"e","n":"input","a":[["type","text"],["name","q"],["value","visible"]],"c":[]},
                {"t":"e","n":"meta","a":[["name","csrf-token"],["content","tok-123"]],"c":[]}
            ]}),
        )
    }

    #[test]
    fn html_query_validation() {
        q(json!({"space":"s","selector":"main"}))
            .validate()
            .unwrap();
        q(json!({"space":"s","ref":"r2","revision":1,"mode":"inner","strip":["scripts","attributes"],"maxDepth":3})).validate().unwrap();
        q(json!({"space":"s","selector":"p","all":true,"index":4}))
            .validate()
            .unwrap();
        for bad in [
            json!({"space":"s"}),
            json!({"space":"s","selector":"p","ref":"r1"}),
            json!({"space":"s","selector":"p","index":1}),
            json!({"space":"s","ref":"r1","all":true}),
            json!({"space":"s","selector":"p","maxDepth":0}),
            json!({"space":"s","selector":"p","maxChars":200000}),
            json!({"space":"s","selector":"p","revision":1}),
        ] {
            assert!(q(bad.clone()).validate().is_err(), "{bad}");
        }
        assert!(
            serde_json::from_value::<HtmlQuery>(
                json!({"space":"s","selector":"p","strip":["images"]})
            )
            .is_err()
        );
        assert!(
            serde_json::from_value::<HtmlQuery>(json!({"space":"s","selector":"p","mode":"text"}))
                .is_err()
        );
    }

    #[test]
    fn outer_and_inner_serialization_escape_and_redact() {
        let root = sample();
        let (outer, stats) = serialize_html(&root, &q(json!({"selector":"#box"})));
        assert!(outer.starts_with("<div id=\"box\" class=\"c\" data-x=\"1\" style=\"color:red\" onclick=\"go()\"><!-- note --><script>if (a < b) run();</script>"), "{outer}");
        assert!(outer.contains("<p>A &amp; B <a href=\"https://x.test/p?session=%5Bredacted%5D&amp;q=1\" rel=\"nofollow\">link</a></p>"), "{outer}");
        assert!(
            !outer.contains("s3cr3t") && !outer.contains("hunter2") && !outer.contains("tok-123")
        );
        assert!(outer.contains("<input type=\"password\" name=\"pw\">"));
        assert!(outer.contains("<input type=\"text\" name=\"q\" value=\"visible\">"));
        assert!(outer.contains("<meta name=\"csrf-token\" content=\"[redacted]\">"));
        assert!(outer.ends_with("</div>"));
        assert_eq!(stats.redacted_fields, 2);
        let (inner, _) = serialize_html(&root, &q(json!({"selector":"#box","mode":"inner"})));
        assert!(inner.starts_with("<!-- note --><script>"));
        assert!(!inner.contains("id=\"box\""));
    }

    #[test]
    fn strip_options_and_attribute_allowlist() {
        let root = sample();
        let (html, _) = serialize_html(
            &root,
            &q(
                json!({"selector":"#box","strip":["scripts","styles","comments","svg","attributes"]}),
            ),
        );
        assert!(
            !html.contains("<script")
                && !html.contains("<style")
                && !html.contains("<!--")
                && !html.contains("<svg")
        );
        assert!(
            html.starts_with("<div id=\"box\" class=\"c\"><p>"),
            "{html}"
        );
        assert!(!html.contains("rel=") && !html.contains("data-x") && !html.contains("onclick"));
        let aria = tree(
            json!({"t":"e","n":"button","a":[["aria-label","Close"],["data-k","v"],["for","x"],["tabindex","0"]],"c":[]}),
        );
        let (html, _) = serialize_html(&aria, &q(json!({"selector":"b","strip":["attributes"]})));
        assert_eq!(html, "<button aria-label=\"Close\" for=\"x\"></button>");
    }

    #[test]
    fn pretty_and_max_depth_are_deterministic() {
        let root = tree(json!({"t":"e","n":"ul","a":[],"c":[
            {"t":"x","v":"\n  "},
            {"t":"e","n":"li","a":[],"c":[{"t":"x","v":" one "},{"t":"e","n":"b","a":[],"c":[{"t":"x","v":"deep"}]}]},
            {"t":"e","n":"li","a":[],"c":[]},
            {"t":"e","n":"pre","a":[],"c":[{"t":"x","v":"  keep\n  me"}]}
        ]}));
        let (pretty, _) = serialize_html(&root, &q(json!({"selector":"ul","pretty":true})));
        assert_eq!(
            pretty,
            "<ul>\n  <li>\n    one\n    <b>\n      deep\n    </b>\n  </li>\n  <li></li>\n  <pre>  keep\n  me</pre>\n</ul>"
        );
        let (cut, stats) = serialize_html(&root, &q(json!({"selector":"ul","maxDepth":2})));
        assert!(stats.depth_truncated);
        assert!(
            cut.contains("<b><!-- nautaz: 1 child nodes cut at maxDepth --></b>"),
            "{cut}"
        );
        assert_eq!(
            cut,
            serialize_html(&root, &q(json!({"selector":"ul","maxDepth":2}))).0
        );
    }

    #[test]
    fn shadow_roots_and_frames_serialize_inline() {
        let root = tree(
            json!({"t":"e","n":"x-card","a":[],"s":[{"t":"e","n":"slot","a":[],"c":[]}],"c":[
                {"t":"e","n":"iframe","a":[["src","/f"]],"c":[],"f":{"t":"e","n":"html","a":[],"c":[{"t":"e","n":"body","a":[],"c":[{"t":"x","v":"inside"}]}]}}
            ]}),
        );
        let (html, _) = serialize_html(&root, &q(json!({"selector":"x-card"})));
        assert_eq!(
            html,
            "<x-card><template shadowrootmode=\"open\"><slot></slot></template><iframe src=\"/f\"><html><body>inside</body></html></iframe></x-card>"
        );
    }

    #[test]
    fn html_result_pages_and_scrubs_secrets() {
        let long: String = (0..2000).map(|i| format!("<i>{i}</i>")).collect();
        let root = tree(
            json!({"t":"e","n":"div","a":[],"c":[{"t":"x","v":format!("value-secret-42 {long}")}]}),
        );
        let mut secrets = SecretValues::default();
        secrets.remember("value-secret-42");
        let mut query = q(json!({"selector":"div","maxChars":5000,"all":true,"index":1}));
        let mut joined = String::new();
        loop {
            let value = build_html_result(&root, &query, 3, &secrets, false).unwrap();
            assert_eq!(value["matchCount"], json!(3));
            assert_eq!(value["index"], json!(1));
            assert_eq!(value["nextIndex"], json!(2));
            joined.push_str(value["html"].as_str().unwrap());
            match value["nextCursor"].as_u64() {
                Some(next) => query.cursor = next as u32,
                None => break,
            }
        }
        assert!(joined.starts_with("<div>[redacted] &lt;i&gt;0"));
        assert!(!joined.contains("value-secret-42"));
        assert_eq!(
            joined,
            serialize_html(&root, &query)
                .0
                .replace("value-secret-42", "[redacted]")
        );
        let single = build_html_result(
            &root,
            &q(json!({"selector":"div"})),
            1,
            &SecretValues::default(),
            false,
        )
        .unwrap();
        assert!(single.get("index").is_none());
    }

    #[test]
    fn sensitive_meta_names() {
        for name in ["csrf-token", "api-key", "x-session", "XSRF"] {
            assert!(sensitive_meta_name(name), "{name}");
        }
        for name in [
            "author",
            "keywords",
            "description",
            "og:title",
            "viewport",
            "robots",
            "twitter:site",
        ] {
            assert!(!sensitive_meta_name(name), "{name}");
        }
    }
}
