//! `text`: the full visible text of a scope, rendered as plain text or Markdown and paged by
//! character offset. The in-page probe walks the DOM once and returns structural blocks;
//! assembly, secret scrubbing and pagination are pure host-side functions (tested here).

use super::*;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Characters per page (default/max). The page is also cut to `MAX_CONTENT_PAGE_BYTES` of
/// serialized JSON so the response stays inside the snapshot output budget.
pub const DEFAULT_CONTENT_MAX_CHARS: u32 = 20_000;
pub const MAX_CONTENT_MAX_CHARS: u32 = 100_000;
/// JSON bytes the paged `text`/`html` string may take (the rest of the reply is small).
pub const MAX_CONTENT_PAGE_BYTES: usize = MAX_SNAPSHOT_BYTES - 8_192;
/// Characters the probe collects before it stops and reports `sourceTruncated`.
pub const MAX_CONTENT_SOURCE_CHARS: usize = 4_000_000;
pub const MAX_CONTENT_EXCLUDES: usize = 32;
pub const MAX_CONTENT_SELECTOR_BYTES: usize = 2_000;

pub(crate) fn default_content_max_chars() -> u32 {
    DEFAULT_CONTENT_MAX_CHARS
}
pub(crate) fn default_true_flag() -> bool {
    true
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum TextFormat {
    #[default]
    Plain,
    Markdown,
}
impl TextFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Plain => "plain",
            Self::Markdown => "markdown",
        }
    }
}

/// `text` parameters. Shared by the command and the plan step: a command needs `space`
/// and never `as`; a plan step never names `space` (the plan's space is used).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TextQuery {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub space: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    #[serde(rename = "ref", default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<u64>,
    #[serde(default)]
    pub cursor: u32,
    #[serde(default = "default_content_max_chars")]
    pub max_chars: u32,
    #[serde(default)]
    pub format: TextFormat,
    #[serde(default)]
    pub links: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude: Vec<String>,
    #[serde(default)]
    pub include_hidden: bool,
    #[serde(default = "default_true_flag")]
    pub frames: bool,
    #[serde(rename = "as", default, skip_serializing_if = "Option::is_none")]
    pub as_var: Option<String>,
}
impl Default for TextQuery {
    fn default() -> Self {
        Self {
            space: String::new(),
            scope: None,
            reference: None,
            revision: None,
            cursor: 0,
            max_chars: DEFAULT_CONTENT_MAX_CHARS,
            format: TextFormat::Plain,
            links: false,
            exclude: Vec::new(),
            include_hidden: false,
            frames: true,
            as_var: None,
        }
    }
}
impl TextQuery {
    pub fn validate(&self) -> Result<(), CommandError> {
        validate_content_target("text", "scope", &self.scope, &self.reference, self.revision)?;
        validate_max_chars("text", self.max_chars)?;
        if self.links && self.format != TextFormat::Markdown {
            return Err(CommandError::invalid_argument(
                "text links requires format \"markdown\"",
            ));
        }
        if self.exclude.len() > MAX_CONTENT_EXCLUDES {
            return Err(CommandError::invalid_argument(format!(
                "text exclude accepts at most {MAX_CONTENT_EXCLUDES} selectors"
            )));
        }
        for selector in &self.exclude {
            validate_selector("text exclude", selector)?;
        }
        Ok(())
    }
    /// The label echoed as `scope` in the result.
    pub fn scope_label(&self) -> String {
        match (&self.reference, &self.scope) {
            (Some(reference), _) => format!("ref:{reference}"),
            (None, Some(scope)) => scope.clone(),
            (None, None) => "body".to_string(),
        }
    }
}

pub(crate) fn validate_selector(what: &str, selector: &str) -> Result<(), CommandError> {
    if selector.trim().is_empty() {
        return Err(CommandError::invalid_argument(format!(
            "{what} selector cannot be empty"
        )));
    }
    if selector.len() > MAX_CONTENT_SELECTOR_BYTES {
        return Err(CommandError::invalid_argument(format!(
            "{what} selector exceeds {MAX_CONTENT_SELECTOR_BYTES} bytes"
        )));
    }
    Ok(())
}

pub(crate) fn validate_max_chars(what: &str, max_chars: u32) -> Result<(), CommandError> {
    if !(1..=MAX_CONTENT_MAX_CHARS).contains(&max_chars) {
        return Err(CommandError::invalid_argument(format!(
            "{what} maxChars must be 1..={MAX_CONTENT_MAX_CHARS}"
        )));
    }
    Ok(())
}

/// A selector or a ref (never both); `revision` only with a ref.
pub(crate) fn validate_content_target(
    what: &str,
    selector_name: &str,
    selector: &Option<String>,
    reference: &Option<String>,
    revision: Option<u64>,
) -> Result<(), CommandError> {
    if selector.is_some() && reference.is_some() {
        return Err(CommandError::invalid_argument(format!(
            "{what} accepts either {selector_name} or ref, not both"
        )));
    }
    match reference {
        Some(reference) => validate_reference(reference)?,
        None if revision.is_some() => {
            return Err(CommandError::invalid_argument("revision requires a ref"));
        }
        None => {}
    }
    if let Some(selector) = selector {
        validate_selector(what, selector)?;
    }
    Ok(())
}

/// A piece of inline text; `href` marks link text (absolute URL from the page).
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct TextRun {
    pub text: String,
    #[serde(default)]
    pub href: Option<String>,
}

/// Structural block produced by the text probe, in document order.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum TextBlock {
    Heading {
        level: u8,
        runs: Vec<TextRun>,
    },
    Paragraph {
        runs: Vec<TextRun>,
    },
    ListItem {
        depth: u32,
        #[serde(default)]
        ordered: bool,
        runs: Vec<TextRun>,
    },
    Row {
        cells: Vec<Vec<TextRun>>,
        #[serde(default)]
        header: bool,
    },
    Pre {
        text: String,
    },
}

/// Collapse whitespace like `innerText` for `white-space: normal` (keeping explicit `\n`
/// from `<br>`/preserved text), trimming spaces around line breaks.
fn push_inline(out: &mut String, text: &str) {
    for character in text.chars() {
        if character == '\n' {
            while out.ends_with(' ') {
                out.pop();
            }
            out.push('\n');
        } else if character.is_whitespace() {
            if !out.is_empty() && !out.ends_with(' ') && !out.ends_with('\n') {
                out.push(' ');
            }
        } else {
            out.push(character);
        }
    }
}

fn inline_text(runs: &[TextRun], links: bool) -> String {
    let mut out = String::new();
    for run in runs {
        match (&run.href, links) {
            (Some(href), true) => {
                let mut label = String::new();
                push_inline(&mut label, &run.text);
                let label = label.trim();
                if run.text.starts_with(char::is_whitespace) {
                    push_inline(&mut out, " ");
                }
                if label.is_empty() {
                    continue;
                }
                out.push('[');
                out.push_str(&label.replace(['[', ']'], ""));
                out.push_str("](");
                out.push_str(
                    &redact_display_url(href)
                        .replace(' ', "%20")
                        .replace(')', "%29"),
                );
                out.push(')');
                if run.text.ends_with(char::is_whitespace) {
                    push_inline(&mut out, " ");
                }
            }
            _ => push_inline(&mut out, &run.text),
        }
    }
    out.lines()
        .map(str::trim)
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

/// Assemble probe blocks into the final text. Deterministic: the same blocks always give
/// the same string. Blocks are separated by a blank line, except consecutive list items
/// and consecutive table rows (one line each). Empty blocks are dropped.
pub fn render_text_blocks(blocks: &[TextBlock], format: TextFormat, links: bool) -> String {
    let markdown = format == TextFormat::Markdown;
    let links = markdown && links;
    let mut out = String::new();
    let mut previous: Option<&TextBlock> = None;
    for block in blocks {
        let rendered = match block {
            TextBlock::Heading { level, runs } => {
                let text = inline_text(runs, links).replace('\n', " ");
                if text.is_empty() {
                    continue;
                }
                if markdown {
                    format!("{} {text}", "#".repeat((*level).clamp(1, 6) as usize))
                } else {
                    text
                }
            }
            TextBlock::Paragraph { runs } => {
                let text = inline_text(runs, links);
                if text.is_empty() {
                    continue;
                }
                text
            }
            TextBlock::ListItem { depth, runs, .. } => {
                let text = inline_text(runs, links);
                if text.is_empty() {
                    continue;
                }
                let indent = "  ".repeat(depth.saturating_sub(1).min(16) as usize);
                if markdown {
                    format!("{indent}- {}", text.replace('\n', &format!("\n{indent}  ")))
                } else {
                    format!("{indent}{text}")
                }
            }
            TextBlock::Row { cells, header } => {
                let cells: Vec<String> = cells
                    .iter()
                    .map(|cell| inline_text(cell, links).replace('\n', " "))
                    .collect();
                if cells.iter().all(String::is_empty) {
                    continue;
                }
                if markdown {
                    let escaped: Vec<String> =
                        cells.iter().map(|cell| cell.replace('|', "\\|")).collect();
                    let mut row = format!("| {} |", escaped.join(" | "));
                    let first_row = !matches!(previous, Some(TextBlock::Row { .. }));
                    if *header && first_row {
                        row.push_str(&format!("\n|{}", " --- |".repeat(cells.len())));
                    }
                    row
                } else {
                    cells.join("\t")
                }
            }
            TextBlock::Pre { text } => {
                let text = text.trim_matches('\n').trim_end();
                if text.trim().is_empty() {
                    continue;
                }
                if markdown {
                    format!("```\n{text}\n```")
                } else {
                    text.to_string()
                }
            }
        };
        if !out.is_empty() {
            let tight = matches!(
                (previous, block),
                (Some(TextBlock::ListItem { .. }), TextBlock::ListItem { .. })
                    | (Some(TextBlock::Row { .. }), TextBlock::Row { .. })
            );
            out.push_str(if tight { "\n" } else { "\n\n" });
        }
        out.push_str(&rendered);
        previous = Some(block);
    }
    out
}

/// One page of a character-indexed string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentPage {
    pub text: String,
    pub cursor: u32,
    pub next_cursor: Option<u32>,
    pub total_chars: u32,
}

fn json_cost(character: char) -> usize {
    match character {
        '"' | '\\' | '\n' | '\r' | '\t' | '\u{8}' | '\u{c}' => 2,
        c if (c as u32) < 0x20 => 6,
        c => c.len_utf8(),
    }
}

/// Cut `[cursor, cursor + maxChars)` (Unicode scalar values) out of `full`, also bounded by
/// `budget` bytes of JSON-escaped output. A cut that does not reach the end backs off to the
/// last line break (or space) in the final fifth of the window, so pages end on a boundary;
/// `nextCursor` is always exactly where the page ended, so concatenating pages gives `full`.
pub fn page_content(
    full: &str,
    cursor: u32,
    max_chars: u32,
    budget: usize,
) -> Result<ContentPage, CommandError> {
    let chars: Vec<char> = full.chars().collect();
    let total = chars.len();
    let start = cursor as usize;
    if start > total {
        return Err(CommandError::invalid_argument(format!(
            "cursor {cursor} is past totalChars {total}"
        ))
        .with_details(json!({"cursor": cursor, "totalChars": total})));
    }
    let limit = (max_chars.max(1) as usize).min(total - start);
    let mut end = start;
    let mut bytes = 0usize;
    while end < start + limit {
        let cost = json_cost(chars[end]);
        if bytes + cost > budget {
            break;
        }
        bytes += cost;
        end += 1;
    }
    if end < total && end > start {
        let window = end - start;
        let floor = start + window - window / 5;
        let boundary = (floor..end)
            .rev()
            .find(|&index| chars[index] == '\n')
            .or_else(|| (floor..end).rev().find(|&index| chars[index] == ' '));
        if let Some(index) = boundary {
            end = index + 1;
        }
    }
    Ok(ContentPage {
        text: chars[start..end].iter().collect(),
        cursor,
        next_cursor: (end < total).then_some(end as u32),
        total_chars: total as u32,
    })
}

/// Build the `text` result from probe blocks: render, scrub tracked secrets from the whole
/// text (so a secret never straddles a page cut and `totalChars` is stable), then page.
pub fn build_text_result(
    blocks: &[TextBlock],
    query: &TextQuery,
    secrets: &SecretValues,
    source_truncated: bool,
) -> Result<Value, CommandError> {
    let full = render_text_blocks(blocks, query.format, query.links);
    let full = if secrets.is_empty() {
        full
    } else {
        secrets.scrub(&full)
    };
    let page = page_content(&full, query.cursor, query.max_chars, MAX_CONTENT_PAGE_BYTES)?;
    Ok(json!({
        "text": page.text,
        "cursor": page.cursor,
        "nextCursor": page.next_cursor,
        "totalChars": page.total_chars,
        "truncated": page.next_cursor.is_some() || source_truncated,
        "sourceTruncated": source_truncated,
        "scope": query.scope_label(),
        "format": query.format.as_str(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str) -> TextRun {
        TextRun {
            text: text.into(),
            href: None,
        }
    }
    fn link(text: &str, href: &str) -> TextRun {
        TextRun {
            text: text.into(),
            href: Some(href.into()),
        }
    }
    fn query(json: Value) -> Result<TextQuery, serde_json::Error> {
        serde_json::from_value(json)
    }

    #[test]
    fn text_query_defaults_and_validation() {
        let q = query(json!({"space":"s"})).unwrap();
        assert_eq!(q.max_chars, DEFAULT_CONTENT_MAX_CHARS);
        assert_eq!(q.format, TextFormat::Plain);
        assert!(q.frames && !q.include_hidden && !q.links);
        assert_eq!(q.scope_label(), "body");
        q.validate().unwrap();

        for bad in [
            json!({"space":"s","maxChars":0}),
            json!({"space":"s","maxChars":100_001}),
            json!({"space":"s","scope":"main","ref":"r1"}),
            json!({"space":"s","revision":3}),
            json!({"space":"s","ref":"x1"}),
            json!({"space":"s","links":true}),
            json!({"space":"s","scope":"  "}),
            json!({"space":"s","exclude":[""]}),
            json!({"space":"s","exclude":vec![".a"; 33]}),
        ] {
            assert!(query(bad.clone()).unwrap().validate().is_err(), "{bad}");
        }
        assert!(query(json!({"space":"s","format":"html"})).is_err());
        assert!(query(json!({"space":"s","bogus":1})).is_err());
        let ok = query(json!({"space":"s","ref":"r4","revision":2,"format":"markdown","links":true,"maxChars":100000})).unwrap();
        ok.validate().unwrap();
        assert_eq!(ok.scope_label(), "ref:r4");
    }

    #[test]
    fn markdown_assembly_covers_headings_lists_tables_links_and_pre() {
        let blocks = vec![
            TextBlock::Heading {
                level: 1,
                runs: vec![run("  Alan   Turing ")],
            },
            TextBlock::Paragraph {
                runs: vec![
                    run("Born in "),
                    link("London", "https://example.org/wiki/London"),
                    run(" ,\n in 1912."),
                ],
            },
            TextBlock::Heading {
                level: 2,
                runs: vec![run("Works")],
            },
            TextBlock::ListItem {
                depth: 1,
                ordered: false,
                runs: vec![run("Computability")],
            },
            TextBlock::ListItem {
                depth: 2,
                ordered: false,
                runs: vec![run("Turing machine")],
            },
            TextBlock::Paragraph {
                runs: vec![run("   ")],
            },
            TextBlock::Row {
                cells: vec![vec![run("Year")], vec![run("Event")]],
                header: true,
            },
            TextBlock::Row {
                cells: vec![vec![run("1936")], vec![run("a|b")]],
                header: false,
            },
            TextBlock::Pre {
                text: "\nfn main() {\n    x\n}\n".into(),
            },
        ];
        let md = render_text_blocks(&blocks, TextFormat::Markdown, false);
        assert_eq!(
            md,
            "# Alan Turing\n\nBorn in London ,\nin 1912.\n\n## Works\n\n- Computability\n  - Turing machine\n\n| Year | Event |\n| --- | --- |\n| 1936 | a\\|b |\n\n```\nfn main() {\n    x\n}\n```"
        );
        let linked = render_text_blocks(&blocks[1..2], TextFormat::Markdown, true);
        assert_eq!(
            linked,
            "Born in [London](https://example.org/wiki/London) ,\nin 1912."
        );
        let plain = render_text_blocks(&blocks, TextFormat::Plain, true);
        assert!(plain.starts_with("Alan Turing\n\nBorn in London ,\nin 1912.\n\nWorks\n\nComputability\n  Turing machine\n\nYear\tEvent\n1936\ta|b"));
        assert!(!plain.contains('#') && !plain.contains("```"));
        // Deterministic.
        assert_eq!(md, render_text_blocks(&blocks, TextFormat::Markdown, false));
    }

    #[test]
    fn markdown_links_redact_sensitive_query_values() {
        let blocks = vec![TextBlock::Paragraph {
            runs: vec![link("reset", "https://x.test/r?token=abc123&lang=es")],
        }];
        let md = render_text_blocks(&blocks, TextFormat::Markdown, true);
        assert!(!md.contains("abc123"), "{md}");
        assert!(md.contains("lang=es"));
    }

    #[test]
    fn pagination_math_reassembles_and_respects_limits() {
        let full: String = (0..500)
            .map(|i| format!("línea {i} ñ\n"))
            .collect::<String>();
        let total = full.chars().count() as u32;
        let mut cursor = 0;
        let mut joined = String::new();
        let mut pages = 0;
        loop {
            let page = page_content(&full, cursor, 700, MAX_CONTENT_PAGE_BYTES).unwrap();
            assert!(page.text.chars().count() <= 700);
            assert_eq!(page.total_chars, total);
            joined.push_str(&page.text);
            pages += 1;
            match page.next_cursor {
                Some(next) => {
                    assert!(next > cursor);
                    assert!(page.text.ends_with('\n'), "page cut on a line boundary");
                    cursor = next;
                }
                None => break,
            }
        }
        assert_eq!(joined, full);
        assert!(pages > 5);
        let end = page_content(&full, total, 10, MAX_CONTENT_PAGE_BYTES).unwrap();
        assert_eq!(end.text, "");
        assert_eq!(end.next_cursor, None);
        assert!(page_content(&full, total + 1, 10, MAX_CONTENT_PAGE_BYTES).is_err());
    }

    #[test]
    fn pagination_respects_the_json_byte_budget() {
        let full = "\"".repeat(1_000) + &"漢".repeat(1_000);
        let page = page_content(&full, 0, 100_000, 1_000).unwrap();
        assert_eq!(page.text.chars().count(), 500);
        assert_eq!(page.next_cursor, Some(500));
        let page = page_content(&full, 1_000, 100_000, 999).unwrap();
        assert_eq!(page.text.chars().count(), 333);
        // A full page of 100k chars stays within the response budget.
        let wide = "ñ".repeat(100_000);
        let page = page_content(&wide, 0, 100_000, MAX_CONTENT_PAGE_BYTES).unwrap();
        assert!(serde_json::to_vec(&page.text).unwrap().len() <= MAX_CONTENT_PAGE_BYTES + 2);
    }

    #[test]
    fn text_result_scrubs_secrets_before_paging() {
        let mut secrets = SecretValues::default();
        secrets.remember("hunter2-secret");
        let blocks = vec![TextBlock::Paragraph {
            runs: vec![run(&format!("{}hunter2-secret tail", "a".repeat(10)))],
        }];
        let query = TextQuery {
            max_chars: 12,
            ..TextQuery::default()
        };
        let mut all = String::new();
        let mut query = query;
        loop {
            let value = build_text_result(&blocks, &query, &secrets, false).unwrap();
            let text = value["text"].as_str().unwrap();
            assert!(!text.contains("hunter2"), "{text}");
            all.push_str(text);
            match value["nextCursor"].as_u64() {
                Some(next) => query.cursor = next as u32,
                None => break,
            }
        }
        assert_eq!(all, "aaaaaaaaaa[redacted] tail");
        let value = build_text_result(&blocks, &TextQuery::default(), &secrets, true).unwrap();
        assert_eq!(value["truncated"], json!(true));
        assert_eq!(value["format"], json!("plain"));
        assert_eq!(value["totalChars"], json!(25));
    }

    #[test]
    fn content_commands_parse_validate_and_are_read_only() {
        for (wire, method) in [
            (
                json!({"method":"text","params":{"space":"s","format":"markdown"}}),
                "text",
            ),
            (
                json!({"method":"html","params":{"space":"s","selector":"main","strip":["scripts"]}}),
                "html",
            ),
            (
                json!({"method":"meta","params":{"space":"s","sections":["basic"]}}),
                "meta",
            ),
        ] {
            let command: Command = serde_json::from_value(wire.clone()).unwrap();
            command.validate().unwrap();
            assert!(!command.requires_lease(), "{method} is read-only");
            assert_eq!(content_command_space(&command), Some("s"));
            assert_eq!(
                serde_json::to_value(&command).unwrap()["method"],
                json!(method)
            );
        }
        for bad in [
            json!({"method":"text","params":{}}),
            json!({"method":"text","params":{"space":"s","as":"x"}}),
            json!({"method":"html","params":{"space":"s"}}),
        ] {
            let command: Command = serde_json::from_value(bad.clone()).unwrap();
            assert!(command.validate().is_err(), "{bad}");
        }
        assert!(
            serde_json::from_value::<Command>(
                json!({"method":"text","params":{"space":"s","nope":1}})
            )
            .is_err()
        );
    }

    #[test]
    fn content_plan_steps_interpolate_and_map_to_commands() {
        let step: PlanStep = serde_json::from_value(
            json!({"op":"text","ref":"${target}","format":"markdown","as":"article"}),
        )
        .unwrap();
        step.validate().unwrap();
        assert_eq!(step.op_name(), "text");
        assert_eq!(step.as_var(), Some("article"));
        let vars = std::collections::BTreeMap::from([("target".to_string(), "r7".to_string())]);
        let command = step
            .interpolate(&vars)
            .unwrap()
            .to_command("sp", None, 1_000)
            .unwrap();
        command.validate().unwrap();
        let Command::Text(query) = command else {
            panic!("text command")
        };
        assert_eq!(
            (
                query.space.as_str(),
                query.reference.as_deref(),
                query.as_var
            ),
            ("sp", Some("r7"), None)
        );

        let html: PlanStep =
            serde_json::from_value(json!({"op":"html","selector":"${sel}","all":true})).unwrap();
        html.validate().unwrap();
        let meta: PlanStep = serde_json::from_value(json!({"op":"meta","limit":5})).unwrap();
        meta.validate().unwrap();
        let with_space: PlanStep =
            serde_json::from_value(json!({"op":"meta","space":"other"})).unwrap();
        assert!(with_space.validate().is_err());
        assert!(serde_json::from_value::<PlanStep>(json!({"op":"text","bogus":true})).is_err());
    }
}
