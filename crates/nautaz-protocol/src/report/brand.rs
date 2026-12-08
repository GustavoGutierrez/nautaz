//! Spec 044-A (E01 branding): Nautaz default brand and company brand
//! (`nautaz.report-brand/v1`).
//!
//! Pure: parsing, validation (hex colors, WCAG contrast, logo type/size by magic bytes,
//! logo path shape) and the resolved brand that the manifest and the renderer consume.
//! The engine reads logo files through the closure passed to [`resolve_report_brand`].
//! The default palettes come from `nautaz-theme` (it depends on this crate, not the
//! other way around), so this module never duplicates brand HEX values.

use super::super::*;

use serde_json::{Value, json};
use std::collections::BTreeMap;

pub const REPORT_BRAND_SCHEMA: &str = "nautaz.report-brand/v1";
pub const MAX_BRAND_LOGO_BYTES: u64 = 512 * 1024;
pub const MAX_BRAND_TEXT_CHARS: usize = 200;
/// WCAG 2.2 SC 1.4.3 for normal text: every text pair of the report must reach it.
pub const BRAND_MIN_CONTRAST: f32 = 4.5;
/// Colors a brand may set; the rest is derived (see [`resolve_report_brand`]).
pub const BRAND_COLOR_KEYS: [&str; 6] = [
    "primary",
    "accent",
    "text",
    "background",
    "surface",
    "border",
];

/// The Paso symbol (positive, Abisal) and its negative (Sal), unaltered masters.
pub const NAUTAZ_SYMBOL_SVG: &str =
    include_str!("../../../../docs/manual-marca/assets/nautaz-simbolo.svg");
pub const NAUTAZ_SYMBOL_INVERSE_SVG: &str =
    include_str!("../../../../docs/manual-marca/assets/nautaz-simbolo-inverso.svg");

/// Semantic colors of the report document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReportPalette {
    pub primary: Rgb,
    pub on_primary: Rgb,
    pub accent: Rgb,
    pub text: Rgb,
    pub text_muted: Rgb,
    pub background: Rgb,
    pub surface: Rgb,
    pub surface_muted: Rgb,
    pub border: Rgb,
    pub danger: Rgb,
    pub warning: Rgb,
    pub info: Rgb,
    /// Neutral magnitude bars of the charts (never a status color).
    pub series: Rgb,
    /// Status "pass". Reserved: a company brand never repaints it (only re-shades it
    /// against its surface), so a status color never follows the brand primary.
    pub pass: Rgb,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrandPartyRequest {
    pub name: String,
    pub url: Option<String>,
    pub logo: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReportBrandRequest {
    pub issuer: Option<BrandPartyRequest>,
    pub recipient: Option<BrandPartyRequest>,
    pub colors: BTreeMap<String, Rgb>,
    pub footer: Option<String>,
    pub locale: Option<ReportLocale>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrandLogo {
    pub mime: &'static str,
    pub data: Vec<u8>,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrandParty {
    pub name: String,
    pub url: Option<String>,
    pub logo: Option<BrandLogo>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedBrand {
    /// `nautaz` (built in), a saved brand id, or `inline` (the export's `brand` object).
    pub id: String,
    /// `builtin`, `saved` (the default or an id) or `param` (inline object).
    pub source: &'static str,
    /// Display name of a saved brand.
    pub name: Option<String>,
    /// A company brand was given (the footer keeps a small Nautaz credit).
    pub custom: bool,
    pub issuer: Option<BrandParty>,
    pub recipient: Option<BrandParty>,
    pub light: ReportPalette,
    /// `prefers-color-scheme: dark` palette (Nautaz colors only).
    pub dark: Option<ReportPalette>,
    pub footer: Option<String>,
    /// Pairs that failed WCAG and were moved to the nearest passing shade (`brandingWarning`).
    pub warnings: Vec<Value>,
}

pub(crate) fn brand_error(message: impl Into<String>) -> CommandError {
    CommandError::new("INVALID_BRAND", message.into())
}

/// `#RRGGBB` (case-insensitive) to a color; anything else is an error.
pub fn parse_hex_color(text: &str) -> Option<Rgb> {
    let hex = text.strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    Some(Rgb::new(byte(0)?, byte(2)?, byte(4)?))
}

/// `#RRGGBB` (uppercase).
pub fn hex_color(color: Rgb) -> String {
    format!("#{:02X}{:02X}{:02X}", color.r, color.g, color.b)
}

pub(crate) fn brand_text(value: &Value, field: &str, max: usize) -> Result<String, CommandError> {
    let text = value
        .as_str()
        .ok_or_else(|| brand_error(format!("{field} must be a string")))?;
    if text.trim().is_empty() {
        return Err(brand_error(format!("{field} must not be empty")));
    }
    if text.chars().count() > max {
        return Err(brand_error(format!(
            "{field} is longer than {max} characters"
        )));
    }
    if text.chars().any(|c| c.is_control()) {
        return Err(brand_error(format!(
            "{field} must not contain control characters"
        )));
    }
    Ok(text.to_string())
}

/// A logo path must be absolute and free of `..` (the engine also refuses symlinks and
/// anything that is not a regular file).
pub fn validate_brand_logo_path(path: &str) -> Result<(), CommandError> {
    let windows_abs =
        path.len() > 2 && path.as_bytes()[1] == b':' && matches!(path.as_bytes()[2], b'\\' | b'/');
    if !(path.starts_with('/') || windows_abs) {
        return Err(brand_error(format!(
            "logo must be an absolute path; got {path:?}"
        )));
    }
    if path.split(['/', '\\']).any(|part| part == "..") {
        return Err(brand_error("logo path must not contain .."));
    }
    if path.len() > 4_096 || path.chars().any(|c| c.is_control()) {
        return Err(brand_error("logo path is not valid"));
    }
    Ok(())
}

fn parse_party(value: &Value, field: &str) -> Result<BrandPartyRequest, CommandError> {
    let map = value
        .as_object()
        .ok_or_else(|| brand_error(format!("{field} must be an object")))?;
    if let Some(key) = map
        .keys()
        .find(|k| !matches!(k.as_str(), "name" | "url" | "logo"))
    {
        return Err(brand_error(format!("unknown key {field}.{key}")));
    }
    let name = brand_text(
        map.get("name").unwrap_or(&Value::Null),
        &format!("{field}.name"),
        MAX_BRAND_TEXT_CHARS,
    )?;
    let url = map
        .get("url")
        .map(|v| brand_text(v, &format!("{field}.url"), 300))
        .transpose()?;
    let logo = match map.get("logo") {
        None => None,
        Some(v) => {
            let path = brand_text(v, &format!("{field}.logo"), 4_096)?;
            validate_brand_logo_path(&path)?;
            Some(path)
        }
    };
    Ok(BrandPartyRequest { name, url, logo })
}

/// Parse a `nautaz.report-brand/v1` document (file contents or the inline `brand` param).
pub fn parse_report_brand(value: &Value) -> Result<ReportBrandRequest, CommandError> {
    let map = value
        .as_object()
        .ok_or_else(|| brand_error("brand must be a JSON object"))?;
    const KEYS: [&str; 6] = [
        "schema",
        "issuer",
        "recipient",
        "colors",
        "footer",
        "locale",
    ];
    if let Some(key) = map.keys().find(|k| !KEYS.contains(&k.as_str())) {
        return Err(brand_error(format!("unknown brand key {key:?}")));
    }
    if let Some(schema) = map.get("schema")
        && schema != REPORT_BRAND_SCHEMA
    {
        return Err(brand_error(format!(
            "brand schema must be {REPORT_BRAND_SCHEMA}"
        )));
    }
    let mut request = ReportBrandRequest::default();
    if let Some(issuer) = map.get("issuer") {
        request.issuer = Some(parse_party(issuer, "issuer")?);
    }
    if let Some(recipient) = map.get("recipient") {
        request.recipient = Some(parse_party(recipient, "recipient")?);
    }
    if let Some(colors) = map.get("colors") {
        let colors = colors
            .as_object()
            .ok_or_else(|| brand_error("colors must be an object"))?;
        for (key, value) in colors {
            if !BRAND_COLOR_KEYS.contains(&key.as_str()) {
                return Err(brand_error(format!(
                    "unknown color {key:?}; use {}",
                    BRAND_COLOR_KEYS.join(", ")
                )));
            }
            let color = value
                .as_str()
                .and_then(parse_hex_color)
                .ok_or_else(|| brand_error(format!("colors.{key} must be #RRGGBB; got {value}")))?;
            request.colors.insert(key.clone(), color);
        }
    }
    if let Some(footer) = map.get("footer") {
        request.footer = Some(brand_text(footer, "footer", MAX_BRAND_TEXT_CHARS)?);
    }
    if let Some(locale) = map.get("locale") {
        let code = locale.as_str().unwrap_or_default();
        request.locale = Some(ReportLocale::parse(code)?);
    }
    Ok(request)
}

/// Logo type by magic bytes: PNG, JPEG, WebP or SVG (never trusted by extension).
pub fn sniff_brand_logo(bytes: &[u8]) -> Result<&'static str, CommandError> {
    if bytes.len() as u64 > MAX_BRAND_LOGO_BYTES {
        return Err(CommandError::new(
            "BRAND_LOGO_TOO_LARGE",
            format!(
                "logos are limited to {MAX_BRAND_LOGO_BYTES} bytes; got {}",
                bytes.len()
            ),
        ));
    }
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Ok("image/png");
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Ok("image/jpeg");
    }
    if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Ok("image/webp");
    }
    let head = &bytes[..bytes.len().min(2_048)];
    let text = String::from_utf8_lossy(head);
    let text = text.trim_start_matches('\u{feff}').trim_start();
    if (text.starts_with("<?xml") || text.starts_with("<svg") || text.starts_with("<!--"))
        && text.contains("<svg")
    {
        return Ok("image/svg+xml");
    }
    Err(CommandError::new(
        "BRAND_LOGO_INVALID",
        "logos must be PNG, JPEG, WebP or SVG",
    ))
}

impl BrandLogo {
    pub fn from_bytes(data: Vec<u8>) -> Result<Self, CommandError> {
        let mime = sniff_brand_logo(&data)?;
        let sha256 = crate::sha256_hex(&data);
        Ok(Self { mime, data, sha256 })
    }
    /// `data:` URI for an `<img src>` (SVG stays an image: never inline markup).
    pub fn data_uri(&self) -> String {
        format!(
            "data:{};base64,{}",
            self.mime,
            crate::base64_encode(&self.data)
        )
    }
}

/// Contrast pairs every report palette must meet: (name, foreground, background, minimum).
/// `accent` is decorative only (brand rule: Arena never carries text or an essential
/// boundary), so it is not a checked pair.
pub(crate) fn palette_pairs(p: &ReportPalette) -> [(&'static str, Rgb, Rgb, f32); 6] {
    [
        ("text/background", p.text, p.background, BRAND_MIN_CONTRAST),
        ("text/surface", p.text, p.surface, BRAND_MIN_CONTRAST),
        (
            "textMuted/surface",
            p.text_muted,
            p.surface,
            BRAND_MIN_CONTRAST,
        ),
        (
            "primary/background",
            p.primary,
            p.background,
            BRAND_MIN_CONTRAST,
        ),
        (
            "onPrimary/primary",
            p.on_primary,
            p.primary,
            BRAND_MIN_CONTRAST,
        ),
        ("danger/surface", p.danger, p.surface, 3.0),
    ]
}

/// Check every text and UI pair of a palette (used by `nautaz-theme` for the defaults).
pub fn validate_report_palette(palette: &ReportPalette) -> Result<(), CommandError> {
    for (pair, fg, bg, min) in palette_pairs(palette) {
        let ratio = fg.contrast(bg);
        if ratio < min {
            return Err(CommandError::new(
                "INVALID_BRAND",
                format!("{pair} contrast is {ratio:.2}:1; needs {min}:1"),
            )
            .with_details(json!({"pair": pair, "ratio": round2(ratio), "min": min})));
        }
    }
    Ok(())
}

pub(crate) fn round2(value: f32) -> f64 {
    (f64::from(value) * 100.0).round() / 100.0
}

fn mix(color: Rgb, toward: Rgb, t: f32) -> Rgb {
    let channel = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * t).round() as u8;
    Rgb::new(
        channel(color.r, toward.r),
        channel(color.g, toward.g),
        channel(color.b, toward.b),
    )
}

/// Nearest shade of `color` (mixed toward black or white, whichever reaches `min` first)
/// with at least `min` contrast against every color of `against`.
fn nearest_passing(color: Rgb, against: &[Rgb], min: f32) -> Rgb {
    let passes = |c: Rgb| against.iter().all(|bg| c.contrast(*bg) >= min);
    if passes(color) {
        return color;
    }
    let mut best: Option<(u32, Rgb)> = None;
    for target in [Rgb::new(0, 0, 0), Rgb::new(0xFF, 0xFF, 0xFF)] {
        for step in 1..=100u32 {
            let candidate = mix(color, target, step as f32 / 100.0);
            if passes(candidate) {
                if best.is_none_or(|(s, _)| step < s) {
                    best = Some((step, candidate));
                }
                break;
            }
        }
    }
    best.map_or(Rgb::new(0, 0, 0), |(_, c)| c)
}

fn best_on(color: Rgb) -> Rgb {
    let (black, white) = (Rgb::new(0, 0, 0), Rgb::new(0xFF, 0xFF, 0xFF));
    if white.contrast(color) >= black.contrast(color) {
        white
    } else {
        black
    }
}

/// Resolve a brand request against the Nautaz palettes. Colors not given keep the Nautaz
/// roles; with any custom color, `textMuted` follows `text`, `surfaceMuted` follows
/// `surface`, `onPrimary` is black or white (whichever contrasts more) and there is no
/// dark variant. A pair below WCAG (4.5:1 text, 3:1 UI marks) moves to the nearest
/// passing shade and is reported in `warnings` (malformed values were rejected earlier).
pub fn resolve_report_brand(
    request: &ReportBrandRequest,
    light: &ReportPalette,
    dark: Option<&ReportPalette>,
    mut load_logo: impl FnMut(&str) -> Result<Vec<u8>, CommandError>,
) -> Result<ResolvedBrand, CommandError> {
    let mut party = |req: &Option<BrandPartyRequest>| -> Result<Option<BrandParty>, CommandError> {
        let Some(req) = req else { return Ok(None) };
        let logo = match &req.logo {
            Some(path) => Some(BrandLogo::from_bytes(load_logo(path)?)?),
            None => None,
        };
        Ok(Some(BrandParty {
            name: req.name.clone(),
            url: req.url.clone(),
            logo,
        }))
    };
    let issuer = party(&request.issuer)?;
    let recipient = party(&request.recipient)?;
    let mut palette = *light;
    let mut warnings = Vec::new();
    let custom_colors = !request.colors.is_empty();
    if custom_colors {
        let get = |key: &str, fallback: Rgb| request.colors.get(key).copied().unwrap_or(fallback);
        palette.primary = get("primary", light.primary);
        palette.accent = get("accent", light.accent);
        palette.text = get("text", light.text);
        palette.background = get("background", light.background);
        palette.surface = get("surface", light.surface);
        palette.border = get("border", light.border);
        let mut adjust = |pair: &str, key: &str, color: Rgb, against: &[Rgb], min: f32| -> Rgb {
            let fixed = nearest_passing(color, against, min);
            if fixed != color {
                let worst = against
                    .iter()
                    .map(|bg| color.contrast(*bg))
                    .fold(f32::INFINITY, f32::min);
                let adjusted = against
                    .iter()
                    .map(|bg| fixed.contrast(*bg))
                    .fold(f32::INFINITY, f32::min);
                warnings.push(json!({
                    "code": "brandingWarning",
                    "pair": pair,
                    "color": key,
                    "given": hex_color(color),
                    "used": hex_color(fixed),
                    "ratio": round2(worst),
                    "adjustedRatio": round2(adjusted),
                    "min": min,
                }));
            }
            fixed
        };
        palette.text = adjust(
            "text/background",
            "text",
            palette.text,
            &[palette.background, palette.surface],
            BRAND_MIN_CONTRAST,
        );
        palette.primary = adjust(
            "primary/background",
            "primary",
            palette.primary,
            &[palette.background, palette.surface],
            BRAND_MIN_CONTRAST,
        );
        palette.danger = adjust(
            "danger/surface",
            "danger",
            palette.danger,
            &[palette.surface],
            3.0,
        );
        palette.warning = adjust(
            "warning/surface",
            "warning",
            palette.warning,
            &[palette.surface],
            3.0,
        );
        palette.info = adjust(
            "info/surface",
            "info",
            palette.info,
            &[palette.surface],
            3.0,
        );
        palette.pass = adjust(
            "pass/surface",
            "pass",
            palette.pass,
            &[palette.surface],
            3.0,
        );
        palette.text_muted = palette.text;
        palette.series = palette.text;
        palette.surface_muted = palette.surface;
        palette.on_primary = best_on(palette.primary);
    }
    validate_report_palette(&palette)?;
    let custom =
        custom_colors || issuer.is_some() || recipient.is_some() || request.footer.is_some();
    Ok(ResolvedBrand {
        id: "inline".into(),
        source: "param",
        name: None,
        custom,
        issuer,
        recipient,
        light: palette,
        dark: if custom_colors { None } else { dark.copied() },
        footer: request.footer.clone(),
        warnings,
    })
}

impl ReportPalette {
    /// CSS custom properties (validated colors only, so the text is safe to inline).
    pub fn css_vars(&self) -> String {
        let pairs = [
            ("primary", self.primary),
            ("on-primary", self.on_primary),
            ("accent", self.accent),
            ("text", self.text),
            ("text-muted", self.text_muted),
            ("background", self.background),
            ("surface", self.surface),
            ("surface-muted", self.surface_muted),
            ("border", self.border),
            ("danger", self.danger),
            ("warning", self.warning),
            ("info", self.info),
            ("series", self.series),
            ("pass", self.pass),
        ];
        let mut css = String::new();
        for (name, color) in pairs {
            css.push_str(&format!("--{name}:{};", hex_color(color)));
        }
        css
    }
    pub fn to_json(&self) -> Value {
        json!({
            "primary": hex_color(self.primary),
            "onPrimary": hex_color(self.on_primary),
            "accent": hex_color(self.accent),
            "text": hex_color(self.text),
            "background": hex_color(self.background),
            "surface": hex_color(self.surface),
            "border": hex_color(self.border),
        })
    }
}

impl ResolvedBrand {
    /// The Nautaz brand (no company brand).
    pub fn nautaz(light: ReportPalette, dark: Option<ReportPalette>) -> Self {
        Self {
            id: BUILTIN_BRAND_ID.into(),
            source: "builtin",
            name: None,
            custom: false,
            issuer: None,
            recipient: None,
            light,
            dark,
            footer: None,
            warnings: Vec::new(),
        }
    }
    /// What the manifest shows of the brand (names, logo hashes, colors, warnings).
    pub fn summary(&self) -> Value {
        let party = |party: &Option<BrandParty>| {
            party.as_ref().map(|p| {
                json!({
                    "name": p.name,
                    "url": p.url,
                    "logo": p.logo.as_ref().map(|logo| json!({
                        "contentType": logo.mime,
                        "bytes": logo.data.len(),
                        "sha256": logo.sha256,
                    })),
                })
            })
        };
        json!({
            "id": self.id,
            "source": self.source,
            "name": self.name,
            "custom": self.custom,
            "issuer": party(&self.issuer),
            "recipient": party(&self.recipient),
            "colors": self.light.to_json(),
            "darkScheme": self.dark.is_some(),
            "footer": self.footer,
            "warnings": self.warnings,
        })
    }
}

#[cfg(test)]
#[path = "brand_tests.rs"]
mod tests;
