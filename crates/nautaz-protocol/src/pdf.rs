//! Spec 008: `pdf` print-to-PDF parameters, validation and result shape.
//!
//! Pure logic only: the CEF adapter maps a validated [`PdfLayout`] to
//! `CefPdfPrintSettings` and calls `BrowserHost::PrintToPDF`.

use super::*;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Budget for the asynchronous print callback before `PDF_TIMEOUT`.
pub const PDF_TIMEOUT_MS: u64 = 30_000;
pub const MAX_PDF_PAGE_RANGES_BYTES: usize = 256;
/// Largest page number accepted in `pageRanges` (Chromium caps to the real count).
pub const MAX_PDF_PAGE_NUMBER: u32 = 100_000;
pub const MIN_PDF_SCALE: f64 = 0.1;
pub const MAX_PDF_SCALE: f64 = 2.0;
pub const MIN_PDF_PAPER_INCHES: f64 = 1.0;
pub const MAX_PDF_PAPER_INCHES: f64 = 100.0;
pub const MAX_PDF_MARGIN_INCHES: f64 = 10.0;
/// `margins:"minimum"`: CEF has no printer-minimum margin type, so it is a small custom box.
pub const PDF_MINIMUM_MARGIN_INCHES: f64 = 0.1;
/// Custom margins must leave at least this printable width and height.
pub const MIN_PDF_CONTENT_INCHES: f64 = 0.5;

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum PdfMedia {
    /// The page's `@media print` rules apply (Chromium's print pipeline default).
    #[default]
    Print,
    /// Screen styles are emulated for the duration of the print.
    Screen,
}
impl PdfMedia {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Print => "print",
            Self::Screen => "screen",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum PdfPaper {
    #[default]
    A4,
    Letter,
    Legal,
    A3,
    A5,
    Tabloid,
}
impl PdfPaper {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::A4 => "A4",
            Self::Letter => "Letter",
            Self::Legal => "Legal",
            Self::A3 => "A3",
            Self::A5 => "A5",
            Self::Tabloid => "Tabloid",
        }
    }
    /// Portrait width and height in inches.
    pub fn inches(self) -> (f64, f64) {
        match self {
            Self::A4 => (8.27, 11.69),
            Self::Letter => (8.5, 11.0),
            Self::Legal => (8.5, 14.0),
            Self::A3 => (11.69, 16.54),
            Self::A5 => (5.83, 8.27),
            Self::Tabloid => (11.0, 17.0),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum PdfMarginPreset {
    Default,
    None,
    Minimum,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PdfMarginBox {
    #[serde(default)]
    pub top: f64,
    #[serde(default)]
    pub right: f64,
    #[serde(default)]
    pub bottom: f64,
    #[serde(default)]
    pub left: f64,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum PdfMargins {
    Preset(PdfMarginPreset),
    Custom(PdfMarginBox),
}

/// Margin type handed to CEF (`PDF_PRINT_MARGIN_*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PdfMarginKind {
    Default,
    None,
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PdfMarginLayout {
    pub kind: PdfMarginKind,
    /// What the caller asked for: `default`, `none`, `minimum` or `custom`.
    pub label: &'static str,
    /// Inches; only meaningful for `PdfMarginKind::Custom`.
    pub inches: PdfMarginBox,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PdfQuery {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub space: String,
    #[serde(default)]
    pub media: PdfMedia,
    #[serde(default)]
    pub landscape: bool,
    #[serde(default = "default_true")]
    pub print_background: bool,
    #[serde(default = "default_pdf_scale")]
    pub scale: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paper: Option<PdfPaper>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paper_width: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paper_height: Option<f64>,
    #[serde(default)]
    pub prefer_css_page_size: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub margins: Option<PdfMargins>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_ranges: Option<String>,
    /// Chromium's default header/footer templates; arbitrary HTML is not accepted.
    #[serde(default)]
    pub header_footer: bool,
    #[serde(default = "default_true")]
    pub tagged: bool,
    #[serde(default)]
    pub outline: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lease: Option<String>,
    #[serde(rename = "as", default, skip_serializing_if = "Option::is_none")]
    pub as_var: Option<String>,
}
impl Default for PdfQuery {
    fn default() -> Self {
        Self {
            space: String::new(),
            media: PdfMedia::Print,
            landscape: false,
            print_background: true,
            scale: 1.0,
            paper: None,
            paper_width: None,
            paper_height: None,
            prefer_css_page_size: false,
            margins: None,
            page_ranges: None,
            header_footer: false,
            tagged: true,
            outline: false,
            lease: None,
            as_var: None,
        }
    }
}

fn default_true() -> bool {
    true
}
fn default_pdf_scale() -> f64 {
    1.0
}

/// A validated, fully resolved print request.
#[derive(Debug, Clone, PartialEq)]
pub struct PdfLayout {
    pub media: PdfMedia,
    pub landscape: bool,
    pub print_background: bool,
    pub scale: f64,
    /// `None` for an explicit `paperWidth`/`paperHeight`.
    pub paper: Option<PdfPaper>,
    /// Portrait paper size in inches, as passed to CEF (it rotates for `landscape`).
    pub paper_width: f64,
    pub paper_height: f64,
    pub prefer_css_page_size: bool,
    pub margins: PdfMarginLayout,
    /// Normalized (`"1-3,5"`); empty prints every page.
    pub page_ranges: String,
    pub header_footer: bool,
    pub tagged: bool,
    pub outline: bool,
}
impl PdfLayout {
    /// Oriented page size in inches (width, height).
    pub fn page_inches(&self) -> (f64, f64) {
        if self.landscape {
            (self.paper_height, self.paper_width)
        } else {
            (self.paper_width, self.paper_height)
        }
    }
}

impl PdfQuery {
    pub fn validate(&self) -> Result<(), CommandError> {
        self.layout().map(|_| ())
    }

    pub fn layout(&self) -> Result<PdfLayout, CommandError> {
        if !self.scale.is_finite() || !(MIN_PDF_SCALE..=MAX_PDF_SCALE).contains(&self.scale) {
            return Err(CommandError::invalid_argument(format!(
                "pdf scale must be {MIN_PDF_SCALE}..={MAX_PDF_SCALE}"
            )));
        }
        let (paper, paper_width, paper_height) = match (
            self.paper,
            self.paper_width,
            self.paper_height,
        ) {
            (Some(_), Some(_), _) | (Some(_), _, Some(_)) => {
                return Err(CommandError::invalid_argument(
                    "pdf paper cannot be combined with paperWidth/paperHeight",
                ));
            }
            (None, Some(width), Some(height)) => {
                for (name, value) in [("paperWidth", width), ("paperHeight", height)] {
                    if !value.is_finite()
                        || !(MIN_PDF_PAPER_INCHES..=MAX_PDF_PAPER_INCHES).contains(&value)
                    {
                        return Err(CommandError::invalid_argument(format!(
                            "pdf {name} must be {MIN_PDF_PAPER_INCHES}..={MAX_PDF_PAPER_INCHES} inches"
                        )));
                    }
                }
                (None, width, height)
            }
            (None, Some(_), None) | (None, None, Some(_)) => {
                return Err(CommandError::invalid_argument(
                    "pdf paperWidth and paperHeight go together",
                ));
            }
            (paper, None, None) => {
                let paper = paper.unwrap_or_default();
                let (width, height) = paper.inches();
                (Some(paper), width, height)
            }
        };
        let margins = resolve_margins(self.margins)?;
        let layout_size = if self.landscape {
            (paper_height, paper_width)
        } else {
            (paper_width, paper_height)
        };
        if margins.kind == PdfMarginKind::Custom {
            let m = margins.inches;
            if layout_size.0 - m.left - m.right < MIN_PDF_CONTENT_INCHES
                || layout_size.1 - m.top - m.bottom < MIN_PDF_CONTENT_INCHES
            {
                return Err(CommandError::invalid_argument(format!(
                    "pdf margins leave less than {MIN_PDF_CONTENT_INCHES} inch of printable area"
                )));
            }
        }
        let page_ranges = match &self.page_ranges {
            Some(ranges) => normalize_page_ranges(ranges)?,
            None => String::new(),
        };
        Ok(PdfLayout {
            media: self.media,
            landscape: self.landscape,
            print_background: self.print_background,
            scale: self.scale,
            paper,
            paper_width,
            paper_height,
            prefer_css_page_size: self.prefer_css_page_size,
            margins,
            page_ranges,
            header_footer: self.header_footer,
            tagged: self.tagged,
            outline: self.outline,
        })
    }
}

fn resolve_margins(margins: Option<PdfMargins>) -> Result<PdfMarginLayout, CommandError> {
    let preset = |kind, label, inches| PdfMarginLayout {
        kind,
        label,
        inches,
    };
    Ok(match margins {
        None | Some(PdfMargins::Preset(PdfMarginPreset::Default)) => {
            preset(PdfMarginKind::Default, "default", PdfMarginBox::default())
        }
        Some(PdfMargins::Preset(PdfMarginPreset::None)) => {
            preset(PdfMarginKind::None, "none", PdfMarginBox::default())
        }
        Some(PdfMargins::Preset(PdfMarginPreset::Minimum)) => {
            let m = PDF_MINIMUM_MARGIN_INCHES;
            preset(
                PdfMarginKind::Custom,
                "minimum",
                PdfMarginBox {
                    top: m,
                    right: m,
                    bottom: m,
                    left: m,
                },
            )
        }
        Some(PdfMargins::Custom(inches)) => {
            for (name, value) in [
                ("top", inches.top),
                ("right", inches.right),
                ("bottom", inches.bottom),
                ("left", inches.left),
            ] {
                if !value.is_finite() || !(0.0..=MAX_PDF_MARGIN_INCHES).contains(&value) {
                    return Err(CommandError::invalid_argument(format!(
                        "pdf margin {name} must be 0..={MAX_PDF_MARGIN_INCHES} inches"
                    )));
                }
            }
            preset(PdfMarginKind::Custom, "custom", inches)
        }
    })
}

/// Validate `pageRanges` (`"1-3, 5, 7-"`, one-based) and return it without spaces.
/// Items are `N`, `N-M` (N ≤ M), `N-` (to the end) or `-M` (from the first page).
pub fn normalize_page_ranges(input: &str) -> Result<String, CommandError> {
    let invalid = |detail: &str| {
        CommandError::invalid_argument(format!("pdf pageRanges {input:?} is invalid: {detail}"))
    };
    if input.len() > MAX_PDF_PAGE_RANGES_BYTES {
        return Err(CommandError::invalid_argument(format!(
            "pdf pageRanges exceeds {MAX_PDF_PAGE_RANGES_BYTES} bytes"
        )));
    }
    if input.trim().is_empty() {
        return Err(invalid("empty; omit it to print every page"));
    }
    let page = |text: &str| -> Result<Option<u32>, CommandError> {
        let text = text.trim();
        if text.is_empty() {
            return Ok(None);
        }
        if !text.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(invalid("use page numbers, `N-M`, `N-` or `-M`"));
        }
        match text.parse::<u32>() {
            Ok(number) if (1..=MAX_PDF_PAGE_NUMBER).contains(&number) => Ok(Some(number)),
            _ => Err(invalid(&format!("pages are 1..={MAX_PDF_PAGE_NUMBER}"))),
        }
    };
    let mut items = Vec::new();
    for item in input.split(',') {
        let item = item.trim();
        if item.is_empty() {
            return Err(invalid("empty range item"));
        }
        let normalized = match item.split_once('-') {
            None => page(item)?
                .ok_or_else(|| invalid("empty range item"))?
                .to_string(),
            Some((start, end)) => match (page(start)?, page(end)?) {
                (Some(start), Some(end)) if start > end => {
                    return Err(invalid("range start is greater than its end"));
                }
                (Some(start), Some(end)) => format!("{start}-{end}"),
                (Some(start), None) => format!("{start}-"),
                (None, Some(end)) => format!("-{end}"),
                (None, None) => return Err(invalid("`-` needs a start or an end")),
            },
        };
        items.push(normalized);
    }
    Ok(items.join(","))
}

/// Count page objects (`/Type /Page`, not `/Pages`) in an uncompressed-dictionary PDF such
/// as Chromium/Skia output. `None` when no page object is found (e.g. object streams).
pub fn count_pdf_pages(bytes: &[u8]) -> Option<u32> {
    const TYPE: &[u8] = b"/Type";
    const PAGE: &[u8] = b"/Page";
    let mut count = 0u32;
    let mut index = 0;
    while index + TYPE.len() <= bytes.len() {
        if &bytes[index..index + TYPE.len()] != TYPE {
            index += 1;
            continue;
        }
        let mut cursor = index + TYPE.len();
        while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
            cursor += 1;
        }
        if bytes[cursor..].starts_with(PAGE) {
            let after = cursor + PAGE.len();
            let continues_name = bytes
                .get(after)
                .is_some_and(|byte| byte.is_ascii_alphanumeric());
            if !continues_name {
                count += 1;
            }
        }
        index = cursor.max(index + 1);
    }
    (count > 0).then_some(count)
}

/// Facts about the written file, gathered by the adapter.
#[derive(Debug, Clone, PartialEq)]
pub struct PdfOutput<'a> {
    pub path: &'a str,
    pub bytes: u64,
    pub sha256: &'a str,
    pub pages: Option<u32>,
    /// Already redacted by the caller (`redact_url`).
    pub url: &'a str,
    pub title: &'a str,
}

fn round_inches(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

pub fn build_pdf_result(layout: &PdfLayout, output: &PdfOutput<'_>) -> Value {
    let (width, height) = layout.page_inches();
    let mut result = json!({
        "path": output.path,
        "format": "pdf",
        "bytes": output.bytes,
        "sha256": output.sha256,
        "media": layout.media.as_str(),
        "paper": layout.paper.map_or("custom", PdfPaper::as_str),
        "size": {"widthIn": round_inches(width), "heightIn": round_inches(height)},
        "landscape": layout.landscape,
        "scale": layout.scale,
        "margins": layout.margins.label,
        "preferCssPageSize": layout.prefer_css_page_size,
        "printBackground": layout.print_background,
        "headerFooter": layout.header_footer,
        "tagged": layout.tagged,
        "outline": layout.outline,
        "url": output.url,
        "title": output.title,
    });
    if let Some(pages) = output.pages {
        result["pages"] = json!(pages);
    }
    if !layout.page_ranges.is_empty() {
        result["pageRanges"] = json!(layout.page_ranges);
    }
    result
}

/// `capabilities.pdf`: what the engine supports for `pdf`.
pub fn pdf_capability() -> Value {
    json!({
        "pipeline": "cef-print-to-pdf",
        "media": ["print", "screen"],
        "defaultMedia": "print",
        "papers": ["A4", "Letter", "Legal", "A3", "A5", "Tabloid"],
        "defaultPaper": "A4",
        "customPaperInches": {"min": MIN_PDF_PAPER_INCHES, "max": MAX_PDF_PAPER_INCHES},
        "scale": {"min": MIN_PDF_SCALE, "max": MAX_PDF_SCALE, "default": 1.0},
        "margins": ["default", "none", "minimum", "custom"],
        "maxMarginInches": MAX_PDF_MARGIN_INCHES,
        "maxPageRangesBytes": MAX_PDF_PAGE_RANGES_BYTES,
        "headerFooter": "chromium-default-templates",
        "customTemplates": false,
        "tagged": true,
        "outline": true,
        "timeoutMs": PDF_TIMEOUT_MS,
        "output": "<artifacts>/pdf/<uuid>.pdf",
        "leaseGated": true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query(params: Value) -> Result<PdfQuery, serde_json::Error> {
        serde_json::from_value(params)
    }
    fn layout(params: Value) -> Result<PdfLayout, CommandError> {
        query(params).expect("parses").layout()
    }

    #[test]
    fn s008_defaults_are_a4_portrait_print_media_with_background() {
        let layout = layout(json!({"space":"s"})).unwrap();
        assert_eq!(layout.media, PdfMedia::Print);
        assert_eq!(layout.paper, Some(PdfPaper::A4));
        assert_eq!((layout.paper_width, layout.paper_height), (8.27, 11.69));
        assert!(!layout.landscape);
        assert!(layout.print_background);
        assert_eq!(layout.scale, 1.0);
        assert_eq!(layout.margins.kind, PdfMarginKind::Default);
        assert!(layout.page_ranges.is_empty());
        assert!(layout.tagged && !layout.outline && !layout.header_footer);
        assert!(!layout.prefer_css_page_size);
    }

    #[test]
    fn s008_paper_presets_and_landscape_orientation() {
        for (name, size) in [
            ("A4", (8.27, 11.69)),
            ("Letter", (8.5, 11.0)),
            ("Legal", (8.5, 14.0)),
            ("A3", (11.69, 16.54)),
            ("A5", (5.83, 8.27)),
            ("Tabloid", (11.0, 17.0)),
        ] {
            let portrait = layout(json!({"space":"s","paper":name})).unwrap();
            assert_eq!(portrait.page_inches(), size, "{name}");
            let landscape = layout(json!({"space":"s","paper":name,"landscape":true})).unwrap();
            assert_eq!(landscape.page_inches(), (size.1, size.0), "{name}");
            // CEF receives the portrait size and rotates it itself.
            assert_eq!(
                (landscape.paper_width, landscape.paper_height),
                size,
                "{name}"
            );
        }
        assert!(query(json!({"space":"s","paper":"B5"})).is_err());
        assert!(query(json!({"space":"s","paper":"a4"})).is_err());
    }

    #[test]
    fn s008_custom_paper_requires_both_sides_in_range_and_excludes_preset() {
        let custom = layout(json!({"space":"s","paperWidth":4.0,"paperHeight":6.0})).unwrap();
        assert_eq!(custom.paper, None);
        assert_eq!(custom.page_inches(), (4.0, 6.0));
        for bad in [
            json!({"space":"s","paperWidth":4.0}),
            json!({"space":"s","paperHeight":6.0}),
            json!({"space":"s","paper":"A4","paperWidth":4.0,"paperHeight":6.0}),
            json!({"space":"s","paper":"A4","paperHeight":6.0}),
            json!({"space":"s","paperWidth":0.5,"paperHeight":6.0}),
            json!({"space":"s","paperWidth":4.0,"paperHeight":101.0}),
        ] {
            let error = layout(bad.clone()).unwrap_err();
            assert_eq!(error.code, "INVALID_ARGUMENT", "{bad}");
        }
    }

    #[test]
    fn s008_scale_range() {
        assert_eq!(layout(json!({"space":"s","scale":0.1})).unwrap().scale, 0.1);
        assert_eq!(layout(json!({"space":"s","scale":2.0})).unwrap().scale, 2.0);
        for bad in [0.0, 0.09, 2.01, -1.0] {
            assert!(layout(json!({"space":"s","scale":bad})).is_err(), "{bad}");
        }
    }

    #[test]
    fn s008_margins_presets_custom_box_and_printable_area() {
        let none = layout(json!({"space":"s","margins":"none"})).unwrap();
        assert_eq!(none.margins.kind, PdfMarginKind::None);
        let minimum = layout(json!({"space":"s","margins":"minimum"})).unwrap();
        assert_eq!(minimum.margins.kind, PdfMarginKind::Custom);
        assert_eq!(minimum.margins.label, "minimum");
        assert_eq!(minimum.margins.inches.top, PDF_MINIMUM_MARGIN_INCHES);
        let custom =
            layout(json!({"space":"s","margins":{"top":1.0,"left":0.5,"right":0.5}})).unwrap();
        assert_eq!(custom.margins.kind, PdfMarginKind::Custom);
        assert_eq!(custom.margins.label, "custom");
        assert_eq!(
            custom.margins.inches,
            PdfMarginBox {
                top: 1.0,
                right: 0.5,
                bottom: 0.0,
                left: 0.5
            }
        );
        for bad in [
            json!({"space":"s","margins":{"top":-0.1}}),
            json!({"space":"s","margins":{"top":10.5}}),
            // A4 is 8.27 in wide: 4 + 4 leaves 0.27 in.
            json!({"space":"s","margins":{"left":4.0,"right":4.0}}),
            // Landscape A4 is 8.27 in tall.
            json!({"space":"s","landscape":true,"margins":{"top":4.0,"bottom":4.0}}),
        ] {
            assert!(layout(bad.clone()).is_err(), "{bad}");
        }
        assert!(query(json!({"space":"s","margins":"wide"})).is_err());
        assert!(query(json!({"space":"s","margins":{"top":1.0,"inner":1.0}})).is_err());
    }

    #[test]
    fn s008_page_ranges_syntax_is_validated_and_normalized() {
        for (input, expected) in [
            ("1", "1"),
            ("1-3,5", "1-3,5"),
            (" 1 - 3 , 5 ", "1-3,5"),
            ("2-", "2-"),
            ("-4", "-4"),
            ("3-3", "3-3"),
        ] {
            assert_eq!(normalize_page_ranges(input).unwrap(), expected, "{input}");
        }
        for bad in [
            "", " ", "0", "3-1", "1,,2", "a", "1-2-3", "-", "1;2", "1.5", "+1", "100001",
        ] {
            let error = normalize_page_ranges(bad).unwrap_err();
            assert_eq!(error.code, "INVALID_ARGUMENT", "{bad:?}");
        }
        let long = "1,".repeat(129);
        assert!(normalize_page_ranges(&long).is_err());
        let layout = layout(json!({"space":"s","pageRanges":"1-2, 4"})).unwrap();
        assert_eq!(layout.page_ranges, "1-2,4");
    }

    #[test]
    fn s008_unknown_fields_and_templates_are_rejected() {
        for bad in [
            json!({"space":"s","nope":1}),
            json!({"space":"s","headerTemplate":"<b>x</b>"}),
            json!({"space":"s","footerTemplate":"x"}),
            json!({"space":"s","media":"tv"}),
        ] {
            assert!(query(bad.clone()).is_err(), "{bad}");
        }
    }

    #[test]
    fn s008_pdf_command_parses_validates_and_is_lease_gated() {
        let command: Command = serde_json::from_value(json!({
            "method":"pdf",
            "params":{"space":"s","media":"screen","landscape":true,"paper":"Letter",
                      "margins":"none","pageRanges":"1","headerFooter":true,
                      "tagged":false,"outline":true,"preferCssPageSize":true,
                      "printBackground":false,"scale":0.8,"lease":"tok"}
        }))
        .unwrap();
        command.validate().unwrap();
        assert!(command.requires_lease());
        assert_eq!(command.lease_token(), Some("tok"));
        assert_eq!(
            serde_json::to_value(&command).unwrap()["method"],
            json!("pdf")
        );
        for bad in [
            json!({"method":"pdf","params":{}}),
            json!({"method":"pdf","params":{"space":"s","as":"doc"}}),
            json!({"method":"pdf","params":{"space":"s","scale":3.0}}),
            json!({"method":"pdf","params":{"space":"s","pageRanges":"2-1"}}),
        ] {
            let command: Command = serde_json::from_value(bad.clone()).unwrap();
            assert!(command.validate().is_err(), "{bad}");
        }
        assert!(
            serde_json::from_value::<Command>(json!({"method":"pdf","params":{"space":"s","x":1}}))
                .is_err()
        );
    }

    #[test]
    fn s008_pdf_plan_step_maps_to_command_with_plan_space_and_lease() {
        let step: PlanStep =
            serde_json::from_value(json!({"op":"pdf","paper":"A5","as":"doc"})).unwrap();
        step.validate().unwrap();
        assert_eq!(step.op_name(), "pdf");
        assert_eq!(step.as_var(), Some("doc"));
        let command = step.to_command("sp", Some("lease-1"), 1_000).unwrap();
        command.validate().unwrap();
        let Command::Pdf(query) = command else {
            panic!("pdf command")
        };
        assert_eq!(query.space, "sp");
        assert_eq!(query.lease.as_deref(), Some("lease-1"));
        assert_eq!(query.as_var, None);
        assert_eq!(query.paper, Some(PdfPaper::A5));
        for bad in [
            json!({"op":"pdf","space":"other"}),
            json!({"op":"pdf","lease":"x"}),
            json!({"op":"pdf","scale":5.0}),
        ] {
            let step: PlanStep = serde_json::from_value(bad.clone()).unwrap();
            assert!(step.validate().is_err(), "{bad}");
        }
    }

    #[test]
    fn s008_count_pdf_pages_counts_page_objects_only() {
        let pdf = b"%PDF-1.4\n1 0 obj\n<</Type /Catalog /Pages 2 0 R>>\nendobj\n\
            2 0 obj\n<</Type /Pages /Count 3 /Kids [3 0 R 4 0 R 5 0 R]>>\nendobj\n\
            3 0 obj\n<</Type /Page /Parent 2 0 R>>\nendobj\n\
            4 0 obj\n<</Type/Page/Parent 2 0 R>>\nendobj\n\
            5 0 obj\n<</Type\n/Page\n/Parent 2 0 R>>\nendobj\n%%EOF";
        assert_eq!(count_pdf_pages(pdf), Some(3));
        assert_eq!(count_pdf_pages(b"%PDF-1.7\n<</Type /Pages>>"), None);
        assert_eq!(count_pdf_pages(b""), None);
        assert_eq!(count_pdf_pages(b"/Type"), None);
    }

    #[test]
    fn s008_result_reports_oriented_size_and_optional_fields() {
        let layout =
            layout(json!({"space":"s","paper":"Letter","landscape":true,"pageRanges":"1-2"}))
                .unwrap();
        let output = PdfOutput {
            path: "/a/pdf/x.pdf",
            bytes: 1234,
            sha256: "ab",
            pages: Some(2),
            url: "http://h/[redacted]",
            title: "T",
        };
        let value = build_pdf_result(&layout, &output);
        assert_eq!(value["paper"], json!("Letter"));
        assert_eq!(value["size"], json!({"widthIn":11.0,"heightIn":8.5}));
        assert_eq!(value["landscape"], json!(true));
        assert_eq!(value["pages"], json!(2));
        assert_eq!(value["pageRanges"], json!("1-2"));
        assert_eq!(value["media"], json!("print"));
        assert_eq!(value["format"], json!("pdf"));
        assert_eq!(value["margins"], json!("default"));
        let custom = self::layout(json!({"space":"s","paperWidth":4.0,"paperHeight":6.0})).unwrap();
        let value = build_pdf_result(
            &custom,
            &PdfOutput {
                pages: None,
                ..output
            },
        );
        assert_eq!(value["paper"], json!("custom"));
        assert!(value.get("pages").is_none());
        assert!(value.get("pageRanges").is_none());
    }
}
