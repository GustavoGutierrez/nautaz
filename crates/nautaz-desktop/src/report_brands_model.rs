//! Spec 044-A: pure model of the «Informes» / «Reports» settings section (saved report
//! brands). The window only draws it (`report_brands_ui.rs`); the brands live in the host
//! and every change is an `artifacts` brand action (`reportBrands`, `reportBrand`,
//! `previewReportBrand`, `setReportBrand`, `deleteReportBrand`, `setDefaultReportBrand`,
//! `resetReportBrand`).
//!
//! Here: the list rows, the editor form built from a brand view and the partial patch it
//! sends (only what changed; `null` removes a field), dirty tracking, field validation,
//! the id slug of a name, duplicate names, which buttons are enabled, the translated
//! errors, the contrast rows and adjustments of a preview, hex/HSV conversions of the
//! color picker, the preview debounce and the eyedropper's pixel mapping.

use crate::i18n::{BrandKey, Locale, tr_brand, tr_brand_n};
use nautaz_protocol::{BRAND_COLOR_KEYS, BUILTIN_BRAND_ID, MAX_BRAND_ID_LEN, MAX_SAVED_BRANDS};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Wait after the last edit before asking the host for a preview.
pub const PREVIEW_DEBOUNCE: Duration = Duration::from_millis(150);
/// Text fields of a brand (name, party name, footer) and URLs, as the protocol limits them.
pub const MAX_TEXT_CHARS: usize = 200;
pub const MAX_URL_CHARS: usize = 300;

/// One row of the brand list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrandRow {
    pub id: String,
    pub name: String,
    pub read_only: bool,
    pub default: bool,
    /// sha256 of the stored logos (issuer first).
    pub logos: Vec<String>,
    /// Colors the host adjusted for contrast.
    pub warnings: usize,
    /// The brand cannot be resolved (a stored logo is missing, …): code.
    pub error: Option<String>,
}

/// `reportBrands` result.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BrandList {
    pub default: String,
    pub rows: Vec<BrandRow>,
    /// `<config>/report-brands.json`.
    pub file: Option<PathBuf>,
}

impl BrandList {
    pub fn saved_count(&self) -> usize {
        self.rows.iter().filter(|r| !r.read_only).count()
    }

    pub fn ids(&self) -> Vec<String> {
        self.rows.iter().map(|r| r.id.clone()).collect()
    }

    pub fn row(&self, id: &str) -> Option<&BrandRow> {
        self.rows.iter().find(|r| r.id == id)
    }

    /// Folder of the stored logos (`<config>/report-brand`).
    pub fn logo_dir(&self) -> Option<PathBuf> {
        self.file
            .as_ref()
            .and_then(|f| f.parent())
            .map(|dir| dir.join(nautaz_protocol::REPORT_BRAND_LOGO_DIR))
    }
}

/// Parse a `reportBrands` result (also the `brands` of a change result).
pub fn parse_list(value: &Value) -> Option<BrandList> {
    let rows = value["brands"].as_array()?;
    let rows = rows
        .iter()
        .filter_map(|row| {
            Some(BrandRow {
                id: row["id"].as_str()?.to_owned(),
                name: row["name"].as_str().unwrap_or_default().to_owned(),
                read_only: row["readOnly"].as_bool().unwrap_or(false),
                default: row["default"].as_bool().unwrap_or(false),
                logos: row["logos"]
                    .as_array()
                    .map(|l| {
                        l.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default(),
                warnings: row["warnings"].as_array().map_or(0, Vec::len),
                error: row["error"]["code"].as_str().map(str::to_owned),
            })
        })
        .collect();
    Some(BrandList {
        default: value["default"]
            .as_str()
            .unwrap_or(BUILTIN_BRAND_ID)
            .to_owned(),
        rows,
        file: value["file"].as_str().map(PathBuf::from),
    })
}

/// Stored logo file of `sha256` in `dir`, whatever its extension.
pub fn stored_logo_path(dir: &Path, sha256: &str) -> Option<PathBuf> {
    ["png", "jpg", "webp", "svg"]
        .iter()
        .map(|ext| dir.join(format!("{sha256}.{ext}")))
        .find(|p| p.is_file())
}

/// A logo field of the editor.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum LogoField {
    #[default]
    None,
    /// The saved logo (stored name `<sha256>.<ext>`).
    Stored {
        name: String,
        sha256: String,
        mime: String,
        bytes: u64,
    },
    /// A new logo: the absolute path typed in the field.
    Path(String),
}

impl LogoField {
    pub fn is_none(&self) -> bool {
        matches!(self, LogoField::None) || matches!(self, LogoField::Path(p) if p.trim().is_empty())
    }

    /// What the path field shows.
    pub fn text(&self) -> String {
        match self {
            LogoField::Path(p) => p.clone(),
            _ => String::new(),
        }
    }
}

/// Issuer or recipient in the form.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PartyForm {
    pub name: String,
    pub url: String,
    pub logo: LogoField,
}

impl PartyForm {
    pub fn is_empty(&self) -> bool {
        self.name.trim().is_empty() && self.url.trim().is_empty() && self.logo.is_none()
    }
}

/// Report language of a brand: none (English, the report default), English or Spanish.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FormLocale {
    #[default]
    Default,
    En,
    Es,
}

impl FormLocale {
    pub fn code(self) -> Option<&'static str> {
        match self {
            FormLocale::Default => None,
            FormLocale::En => Some("en"),
            FormLocale::Es => Some("es"),
        }
    }

    fn parse(code: Option<&str>) -> Self {
        match code {
            Some("en") => FormLocale::En,
            Some("es") => FormLocale::Es,
            _ => FormLocale::Default,
        }
    }

    /// English is the report default: `Default` and `En` render the same.
    pub fn is_spanish(self) -> bool {
        self == FormLocale::Es
    }
}

/// The editor of one brand.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BrandForm {
    /// `true` until the brand is saved once (the id is editable only then).
    pub create: bool,
    pub id: String,
    pub name: String,
    pub issuer: PartyForm,
    pub recipient: PartyForm,
    pub footer: String,
    pub locale: FormLocale,
    /// Hex text of each [`BRAND_COLOR_KEYS`] color; empty = the Nautaz color.
    pub colors: [String; 6],
}

pub fn color_index(key: &str) -> Option<usize> {
    BRAND_COLOR_KEYS.iter().position(|k| *k == key)
}

fn party_from_view(saved: &Value, field: &Value) -> PartyForm {
    if !saved.is_object() {
        return PartyForm::default();
    }
    let logo = match (saved["logo"].as_str(), field["logo"].as_object()) {
        (Some(name), Some(meta)) => LogoField::Stored {
            name: name.to_owned(),
            sha256: meta
                .get("sha256")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            mime: meta
                .get("contentType")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            bytes: meta.get("bytes").and_then(Value::as_u64).unwrap_or(0),
        },
        (Some(name), None) => LogoField::Stored {
            name: name.to_owned(),
            sha256: name.split('.').next().unwrap_or_default().to_owned(),
            mime: String::new(),
            bytes: 0,
        },
        _ => LogoField::None,
    };
    PartyForm {
        name: saved["name"].as_str().unwrap_or_default().to_owned(),
        url: saved["url"].as_str().unwrap_or_default().to_owned(),
        logo,
    }
}

impl BrandForm {
    /// The form of a `reportBrand` view (a saved brand, or the built-in one: empty).
    pub fn from_view(view: &Value) -> Self {
        let saved = &view["saved"];
        let fields = &view["fields"];
        let mut colors: [String; 6] = Default::default();
        for (i, key) in BRAND_COLOR_KEYS.iter().enumerate() {
            colors[i] = saved["colors"][key].as_str().unwrap_or_default().to_owned();
        }
        Self {
            create: false,
            id: view["id"].as_str().unwrap_or_default().to_owned(),
            name: view["name"].as_str().unwrap_or_default().to_owned(),
            issuer: party_from_view(&saved["issuer"], &fields["issuer"]),
            recipient: party_from_view(&saved["recipient"], &fields["recipient"]),
            footer: saved["footer"].as_str().unwrap_or_default().to_owned(),
            locale: FormLocale::parse(saved["locale"].as_str()),
            colors,
        }
    }

    /// An empty brand to create, with a free id.
    pub fn new_brand(locale: Locale, taken: &[String]) -> Self {
        let name = tr_brand(locale, BrandKey::NewBrandName).to_owned();
        Self {
            create: true,
            id: unique_id(&slug_from_name(&name), taken),
            name,
            ..Self::default()
        }
    }

    /// A copy to create: «Acme (copia)», a free id, the same fields. Stored logos become
    /// the paths of their files (`logo_dir`), which the host stores again by content.
    pub fn duplicate(&self, locale: Locale, taken: &[String], logo_dir: Option<&Path>) -> Self {
        let mut copy = self.clone();
        copy.create = true;
        copy.name = duplicate_name(locale, &self.name);
        copy.id = unique_id(&slug_from_name(&copy.name), taken);
        for party in [&mut copy.issuer, &mut copy.recipient] {
            if let LogoField::Stored { name, .. } = &party.logo {
                party.logo = match logo_dir {
                    Some(dir) => LogoField::Path(dir.join(name).display().to_string()),
                    None => LogoField::None,
                };
            }
        }
        copy
    }

    pub fn color(&self, key: &str) -> &str {
        color_index(key).map_or("", |i| &self.colors[i])
    }

    pub fn set_color(&mut self, key: &str, value: &str) {
        if let Some(i) = color_index(key) {
            self.colors[i] = value.to_owned();
        }
    }

    /// Partial patch for `setReportBrand`/`previewReportBrand`: on create, every field
    /// set; on update, only what differs from `baseline` (`null` removes). `None` when the
    /// form is not valid (see [`validate`]).
    pub fn patch(&self, baseline: Option<&BrandForm>) -> Option<Value> {
        if !validate(self, &[]).is_empty() {
            return None;
        }
        let empty = BrandForm::default();
        let base = match baseline {
            Some(b) if !self.create => b,
            _ => &empty,
        };
        let mut out = Map::new();
        if self.create || self.name.trim() != base.name.trim() {
            out.insert("name".into(), json!(self.name.trim()));
        }
        for (key, now, before) in [
            ("issuer", &self.issuer, &base.issuer),
            ("recipient", &self.recipient, &base.recipient),
        ] {
            if let Some(value) = party_patch(now, before) {
                out.insert(key.into(), value);
            }
        }
        let mut colors = Map::new();
        for (i, key) in BRAND_COLOR_KEYS.iter().enumerate() {
            let now = normalize_hex(&self.colors[i]);
            let before = normalize_hex(&base.colors[i]);
            if now != before {
                colors.insert((*key).into(), now.map_or(Value::Null, Value::String));
            }
        }
        if !colors.is_empty() {
            out.insert("colors".into(), Value::Object(colors));
        }
        if self.footer.trim() != base.footer.trim() {
            out.insert("footer".into(), text_or_null(&self.footer));
        }
        if self.locale != base.locale {
            out.insert(
                "locale".into(),
                self.locale.code().map_or(Value::Null, |c| json!(c)),
            );
        }
        Some(Value::Object(out))
    }

    /// Whether the form differs from what is saved (a new brand is always unsaved).
    pub fn dirty(&self, baseline: Option<&BrandForm>) -> bool {
        match baseline {
            _ if self.create => true,
            Some(base) => self.patch(Some(base)).is_none_or(|p| p != json!({})),
            None => true,
        }
    }
}

/// Fields «Restablecer» accepts (the names of `resetReportBrand`).
pub fn reset_field_ok(field: &str) -> bool {
    matches!(
        field,
        "issuer" | "recipient" | "footer" | "locale" | "colors"
    ) || field
        .strip_prefix("colors.")
        .is_some_and(|k| color_index(k).is_some())
}

/// `form` with `field` taken from `from` (the host's state after `resetReportBrand`, or
/// an empty form while creating); the other edits stay.
pub fn apply_reset(form: &BrandForm, from: &BrandForm, field: &str) -> BrandForm {
    let mut next = form.clone();
    match field {
        "issuer" => next.issuer = from.issuer.clone(),
        "recipient" => next.recipient = from.recipient.clone(),
        "footer" => next.footer = from.footer.clone(),
        "locale" => next.locale = from.locale,
        "colors" => next.colors = from.colors.clone(),
        other => {
            if let Some(i) = other.strip_prefix("colors.").and_then(color_index) {
                next.colors[i] = from.colors[i].clone();
            }
        }
    }
    next
}

fn text_or_null(text: &str) -> Value {
    if text.trim().is_empty() {
        Value::Null
    } else {
        json!(text.trim())
    }
}

fn party_patch(now: &PartyForm, before: &PartyForm) -> Option<Value> {
    if now.is_empty() {
        return (!before.is_empty()).then_some(Value::Null);
    }
    let mut out = Map::new();
    let added = before.is_empty();
    if added || now.name.trim() != before.name.trim() {
        out.insert("name".into(), json!(now.name.trim()));
    }
    if now.url.trim() != before.url.trim() && !(added && now.url.trim().is_empty()) {
        out.insert("url".into(), text_or_null(&now.url));
    }
    match &now.logo {
        LogoField::Path(path) if !path.trim().is_empty() => {
            out.insert("logo".into(), json!(path.trim()));
        }
        // Only a saved brand has stored logos: kept as they are.
        LogoField::Stored { .. } => {}
        _ => {
            if !before.logo.is_none() {
                out.insert("logo".into(), Value::Null);
            }
        }
    }
    (!out.is_empty()).then_some(Value::Object(out))
}

/// A form field the validation points at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Field {
    Name,
    Id,
    IssuerName,
    IssuerUrl,
    IssuerLogo,
    RecipientName,
    RecipientUrl,
    RecipientLogo,
    Footer,
    /// Index into [`BRAND_COLOR_KEYS`].
    Color(usize),
}

impl Field {
    /// Stable name for the test hook.
    pub fn as_str(self) -> String {
        match self {
            Field::Name => "name".into(),
            Field::Id => "id".into(),
            Field::IssuerName => "issuer.name".into(),
            Field::IssuerUrl => "issuer.url".into(),
            Field::IssuerLogo => "issuer.logo".into(),
            Field::RecipientName => "recipient.name".into(),
            Field::RecipientUrl => "recipient.url".into(),
            Field::RecipientLogo => "recipient.logo".into(),
            Field::Footer => "footer".into(),
            Field::Color(i) => format!("colors.{}", BRAND_COLOR_KEYS[i]),
        }
    }
}

/// Problems of the form, in field order. `taken` are the ids already used (checked only
/// on create).
pub fn validate(form: &BrandForm, taken: &[String]) -> Vec<(Field, BrandKey)> {
    let mut out = Vec::new();
    let long = |text: &str, max: usize| text.trim().chars().count() > max;
    if form.name.trim().is_empty() {
        out.push((Field::Name, BrandKey::ErrNameRequired));
    } else if long(&form.name, MAX_TEXT_CHARS) {
        out.push((Field::Name, BrandKey::ErrTooLong));
    }
    if form.create {
        if nautaz_protocol::validate_brand_id(&form.id).is_err() {
            out.push((Field::Id, BrandKey::ErrIdFormat));
        } else if form.id == BUILTIN_BRAND_ID || taken.iter().any(|t| t == &form.id) {
            out.push((Field::Id, BrandKey::ErrIdTaken));
        }
    }
    for (party, name, url, logo) in [
        (
            &form.issuer,
            Field::IssuerName,
            Field::IssuerUrl,
            Field::IssuerLogo,
        ),
        (
            &form.recipient,
            Field::RecipientName,
            Field::RecipientUrl,
            Field::RecipientLogo,
        ),
    ] {
        if party.is_empty() {
            continue;
        }
        if party.name.trim().is_empty() {
            out.push((name, BrandKey::ErrPartyName));
        } else if long(&party.name, MAX_TEXT_CHARS) {
            out.push((name, BrandKey::ErrTooLong));
        }
        if long(&party.url, MAX_URL_CHARS) {
            out.push((url, BrandKey::ErrTooLong));
        }
        if let LogoField::Path(path) = &party.logo
            && !path.trim().is_empty()
            && nautaz_protocol::validate_brand_logo_path(path.trim()).is_err()
        {
            out.push((logo, BrandKey::ErrLogoPath));
        }
    }
    if long(&form.footer, MAX_TEXT_CHARS) {
        out.push((Field::Footer, BrandKey::ErrTooLong));
    }
    for (i, text) in form.colors.iter().enumerate() {
        if !text.trim().is_empty() && normalize_hex(text).is_none() {
            out.push((Field::Color(i), BrandKey::ErrHex));
        }
    }
    out
}

/// Lower-case id from a display name: letters and digits (accents folded), other runs as
/// one `-`, at most 40 characters; `brand` when nothing is left.
pub fn slug_from_name(name: &str) -> String {
    let folded = crate::settings_nav::fold(name);
    let mut slug = String::new();
    for c in folded.chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c);
        } else if !slug.ends_with('-') && !slug.is_empty() {
            slug.push('-');
        }
    }
    let mut slug: String = slug.chars().take(MAX_BRAND_ID_LEN).collect();
    while slug.ends_with('-') {
        slug.pop();
    }
    if slug.is_empty() || slug == BUILTIN_BRAND_ID {
        "brand".into()
    } else {
        slug
    }
}

/// `base`, or `base-2`, `base-3`… (≤ 40 characters) not in `taken` nor `nautaz`.
pub fn unique_id(base: &str, taken: &[String]) -> String {
    let free = |id: &str| id != BUILTIN_BRAND_ID && !taken.iter().any(|t| t == id);
    if free(base) {
        return base.to_owned();
    }
    for n in 2.. {
        let suffix = format!("-{n}");
        let stem: String = base.chars().take(MAX_BRAND_ID_LEN - suffix.len()).collect();
        let id = format!("{}{suffix}", stem.trim_end_matches('-'));
        if free(&id) {
            return id;
        }
    }
    unreachable!("ids are finite")
}

/// «Acme (copia)» / «Acme (copy)»; a copy of a copy stays one level deep.
pub fn duplicate_name(locale: Locale, name: &str) -> String {
    let suffix = tr_brand(locale, BrandKey::CopySuffix);
    let base = name
        .trim()
        .strip_suffix(suffix)
        .unwrap_or(name.trim())
        .trim();
    format!("{base} {suffix}")
}

/// `#RRGGBB` (upper case) from `#RRGGBB`, `RRGGBB`, `#RGB` or `RGB`.
pub fn normalize_hex(text: &str) -> Option<String> {
    let hex = text.trim();
    let hex = hex.strip_prefix('#').unwrap_or(hex);
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let full: String = match hex.len() {
        6 => hex.to_owned(),
        3 => hex.chars().flat_map(|c| [c, c]).collect(),
        _ => return None,
    };
    Some(format!("#{}", full.to_ascii_uppercase()))
}

pub fn parse_hex(text: &str) -> Option<[u8; 3]> {
    let hex = normalize_hex(text)?;
    let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    Some([byte(1)?, byte(3)?, byte(5)?])
}

pub fn to_hex(rgb: [u8; 3]) -> String {
    format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2])
}

/// sRGB (gamma) to hue 0–1, saturation 0–1, value 0–1 (what the picker square shows).
pub fn rgb_to_hsv(rgb: [u8; 3]) -> [f32; 3] {
    let [r, g, b] = rgb.map(|c| f32::from(c) / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    let hue = if delta == 0.0 {
        0.0
    } else if max == r {
        ((g - b) / delta).rem_euclid(6.0) / 6.0
    } else if max == g {
        ((b - r) / delta + 2.0) / 6.0
    } else {
        ((r - g) / delta + 4.0) / 6.0
    };
    let saturation = if max == 0.0 { 0.0 } else { delta / max };
    [hue, saturation, max]
}

pub fn hsv_to_rgb(hsv: [f32; 3]) -> [u8; 3] {
    let [h, s, v] = hsv;
    let h = (h.rem_euclid(1.0)) * 6.0;
    let i = h.floor();
    let f = h - i;
    let (p, q, t) = (v * (1.0 - s), v * (1.0 - s * f), v * (1.0 - s * (1.0 - f)));
    let (r, g, b) = match i as i32 % 6 {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };
    [r, g, b].map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// One contrast pair of a brand view.
#[derive(Debug, Clone, PartialEq)]
pub struct ContrastRow {
    pub pair: String,
    pub ratio: f64,
    pub min: f64,
    pub pass: bool,
}

pub fn parse_contrast(view: &Value) -> Vec<ContrastRow> {
    view["contrast"]
        .as_array()
        .map(|rows| {
            rows.iter()
                .filter_map(|r| {
                    Some(ContrastRow {
                        pair: r["pair"].as_str()?.to_owned(),
                        ratio: r["ratio"].as_f64()?,
                        min: r["min"].as_f64()?,
                        pass: r["pass"].as_bool()?,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// A color the host moved to the nearest passing shade (`brandingWarning`).
#[derive(Debug, Clone, PartialEq)]
pub struct Adjustment {
    /// Color key (`text`, `primary`, or a reserved status such as `pass`).
    pub color: String,
    pub pair: String,
    pub given: String,
    pub used: String,
    pub ratio: f64,
    pub adjusted_ratio: f64,
    pub min: f64,
}

pub fn parse_adjustments(view: &Value) -> Vec<Adjustment> {
    view["warnings"]
        .as_array()
        .map(|rows| {
            rows.iter()
                .filter(|w| w["code"] == "brandingWarning")
                .filter_map(|w| {
                    Some(Adjustment {
                        color: w["color"].as_str()?.to_owned(),
                        pair: w["pair"].as_str().unwrap_or_default().to_owned(),
                        given: w["given"].as_str()?.to_owned(),
                        used: w["used"].as_str()?.to_owned(),
                        ratio: w["ratio"].as_f64().unwrap_or(0.0),
                        adjusted_ratio: w["adjustedRatio"].as_f64().unwrap_or(0.0),
                        min: w["min"].as_f64().unwrap_or(0.0),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Translated name of a contrast pair (`text/background` → «Texto sobre fondo»).
pub fn pair_label(locale: Locale, pair: &str) -> String {
    let part = |name: &str| -> String {
        let key = match name {
            "text" => BrandKey::ColorText,
            "textMuted" => BrandKey::ColorTextMuted,
            "background" => BrandKey::ColorBackground,
            "surface" => BrandKey::ColorSurface,
            "primary" => BrandKey::ColorPrimary,
            "onPrimary" => BrandKey::ColorOnPrimary,
            "danger" => BrandKey::ColorDanger,
            "warning" => BrandKey::ColorWarning,
            "info" => BrandKey::ColorInfo,
            "pass" => BrandKey::ColorPass,
            "accent" => BrandKey::ColorAccent,
            "border" => BrandKey::ColorBorder,
            other => return other.to_owned(),
        };
        tr_brand(locale, key).to_owned()
    };
    match pair.split_once('/') {
        Some(("onPrimary", _)) => tr_brand(locale, BrandKey::ColorOnPrimary).to_owned(),
        Some((fg, bg)) => tr_brand(locale, BrandKey::PairOn)
            .replace("{fg}", &part(fg))
            .replace("{bg}", &lower_first(&part(bg))),
        None => part(pair),
    }
}

fn lower_first(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_lowercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// Label of a color key.
pub fn color_label(locale: Locale, key: &str) -> String {
    pair_label(locale, key)
}

/// Translated text of a refused brand action.
pub fn error_text(locale: Locale, code: &str, message: &str) -> String {
    let key = match code {
        "BRAND_NOT_FOUND" => BrandKey::ErrNotFound,
        "BRAND_READ_ONLY" => BrandKey::ErrReadOnly,
        "BRAND_LIMIT" => return tr_brand_n(locale, BrandKey::ErrLimit, MAX_SAVED_BRANDS),
        "BRAND_LOGO_NOT_FOUND" => BrandKey::ErrLogoNotFound,
        "BRAND_LOGO_INVALID" => BrandKey::ErrLogoInvalid,
        "PATH_NOT_ALLOWED" => BrandKey::ErrPathNotAllowed,
        "BRAND_STORE_INVALID" => BrandKey::ErrStoreInvalid,
        "INVALID_ARGUMENT" | "INVALID_BRAND" => {
            return tr_brand_n(locale, BrandKey::ErrInvalid, message);
        }
        _ => return tr_brand_n(locale, BrandKey::ErrOther, format!("{code}: {message}")),
    };
    tr_brand(locale, key).to_owned()
}

/// Which buttons of the list and the editor are enabled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Actions {
    pub add: bool,
    pub duplicate: bool,
    pub delete: bool,
    pub make_default: bool,
    pub save: bool,
    pub discard: bool,
}

/// `selected`: the brand shown (`None` while nothing is loaded); `creating`: the form is
/// a new brand; `dirty`/`valid`: of the form; `busy`: a change is running.
pub fn actions(
    list: &BrandList,
    selected: Option<&str>,
    creating: bool,
    dirty: bool,
    valid: bool,
    busy: bool,
) -> Actions {
    let room = list.saved_count() < MAX_SAVED_BRANDS;
    let row = selected.and_then(|id| list.row(id));
    let saved = row.is_some_and(|r| !r.read_only) && !creating;
    let is_default = row.is_some_and(|r| r.default);
    Actions {
        add: room && !busy,
        duplicate: room && !busy && (saved || selected == Some(BUILTIN_BRAND_ID)) && !creating,
        delete: saved && !busy,
        make_default: row.is_some() && !creating && !is_default && !busy,
        save: dirty && valid && !busy,
        discard: dirty && !busy,
    }
}

/// Debounced preview: each edit pushes the deadline back.
#[derive(Debug, Clone, Copy, Default)]
pub struct Debounce {
    due: Option<Instant>,
}

impl Debounce {
    pub fn touch(&mut self, now: Instant) {
        self.due = Some(now + PREVIEW_DEBOUNCE);
    }

    pub fn pending(&self) -> bool {
        self.due.is_some()
    }

    /// `Ok(())` when due (and clears it), else how long to wait.
    pub fn take(&mut self, now: Instant) -> Result<(), Option<Duration>> {
        match self.due {
            Some(due) if now >= due => {
                self.due = None;
                Ok(())
            }
            Some(due) => Err(Some(due - now)),
            None => Err(None),
        }
    }
}

/// Frame pixel under a window point: `image` is where the frame is drawn
/// (`[left, top, width, height]`), `frame` its size in pixels.
pub fn pixel_at(image: [f32; 4], frame: (u32, u32), point: (f32, f32)) -> Option<(u32, u32)> {
    let [left, top, width, height] = image;
    if width <= 0.0 || height <= 0.0 || frame.0 == 0 || frame.1 == 0 {
        return None;
    }
    let (fx, fy) = ((point.0 - left) / width, (point.1 - top) / height);
    if !(0.0..1.0).contains(&fx) || !(0.0..1.0).contains(&fy) {
        return None;
    }
    Some((
        ((fx * frame.0 as f32) as u32).min(frame.0 - 1),
        ((fy * frame.1 as f32) as u32).min(frame.1 - 1),
    ))
}

/// Visible color of a premultiplied BGRA pixel: the window paints white under the frame
/// (Chromium's default canvas), so a transparent pixel is composited over white.
pub fn visible_rgb(bgra: [u8; 4]) -> [u8; 3] {
    let [b, g, r, a] = bgra;
    let over = |c: u8| (u16::from(c) + (255 - u16::from(a))).min(255) as u8;
    [over(r), over(g), over(b)]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(saved: Value, fields: Value) -> Value {
        json!({"id": "acme", "name": "Acme", "readOnly": false, "default": false,
               "saved": saved, "fields": fields})
    }

    fn acme() -> BrandForm {
        BrandForm::from_view(&view(
            json!({"name": "Acme", "issuer": {"name": "Acme QA", "url": "https://acme.test",
                   "logo": format!("{}.png", "a".repeat(64))},
                   "colors": {"primary": "#0A5C36"}, "footer": "Confidential", "locale": "es"}),
            json!({"issuer": {"logo": {"sha256": "a".repeat(64), "contentType": "image/png",
                   "bytes": 120}}, "recipient": {"logo": null}}),
        ))
    }

    #[test]
    fn list_rows_parse_default_and_logos() {
        let list = parse_list(&json!({
            "default": "acme",
            "file": "/home/u/.config/nautaz/report-brands.json",
            "brands": [
                {"id": "nautaz", "name": "Nautaz", "readOnly": true, "default": false, "logos": [], "warnings": []},
                {"id": "acme", "name": "Acme", "readOnly": false, "default": true,
                 "logos": ["ab"], "warnings": [{"code": "brandingWarning"}]},
                {"id": "broken", "name": "Broken", "readOnly": false, "default": false,
                 "logos": [], "warnings": [], "error": {"code": "BRAND_LOGO_NOT_FOUND", "message": "x"}},
            ]
        }))
        .unwrap();
        assert_eq!(list.default, "acme");
        assert_eq!(list.ids(), ["nautaz", "acme", "broken"]);
        assert!(list.rows[0].read_only);
        assert!(list.rows[1].default);
        assert_eq!(list.rows[1].logos, ["ab"]);
        assert_eq!(list.rows[1].warnings, 1);
        assert_eq!(list.rows[2].error.as_deref(), Some("BRAND_LOGO_NOT_FOUND"));
        assert_eq!(list.saved_count(), 2);
        assert_eq!(
            list.logo_dir().unwrap(),
            PathBuf::from("/home/u/.config/nautaz/report-brand")
        );
        assert!(parse_list(&json!({})).is_none());
    }

    #[test]
    fn form_reads_a_saved_view() {
        let form = acme();
        assert!(!form.create);
        assert_eq!(form.id, "acme");
        assert_eq!(form.name, "Acme");
        assert_eq!(form.issuer.name, "Acme QA");
        assert_eq!(form.issuer.url, "https://acme.test");
        assert!(
            matches!(&form.issuer.logo, LogoField::Stored { bytes: 120, mime, .. } if mime == "image/png")
        );
        assert!(form.recipient.is_empty());
        assert_eq!(form.color("primary"), "#0A5C36");
        assert_eq!(form.color("text"), "");
        assert_eq!(form.footer, "Confidential");
        assert_eq!(form.locale, FormLocale::Es);
        // The built-in brand has no saved fields.
        let builtin =
            BrandForm::from_view(&json!({"id": "nautaz", "name": "Nautaz", "saved": null}));
        assert_eq!(builtin.name, "Nautaz");
        assert!(builtin.issuer.is_empty());
    }

    #[test]
    fn unchanged_form_is_clean_and_sends_an_empty_patch() {
        let base = acme();
        assert!(!base.dirty(Some(&base)));
        assert_eq!(base.patch(Some(&base)).unwrap(), json!({}));
    }

    #[test]
    fn update_patch_has_only_changes_and_nulls_for_removed_fields() {
        let base = acme();
        let mut form = base.clone();
        form.set_color("primary", "#123");
        form.set_color("text", "172a30");
        form.footer = "  ".into();
        form.locale = FormLocale::Default;
        form.issuer.url.clear();
        form.issuer.logo = LogoField::Path("/tmp/new.png".into());
        assert!(form.dirty(Some(&base)));
        assert_eq!(
            form.patch(Some(&base)).unwrap(),
            json!({
                "issuer": {"url": null, "logo": "/tmp/new.png"},
                "colors": {"primary": "#112233", "text": "#172A30"},
                "footer": null,
                "locale": null,
            })
        );
        // Clearing a color sends null; removing the issuer sends null.
        let mut form = base.clone();
        form.set_color("primary", "");
        form.issuer = PartyForm::default();
        assert_eq!(
            form.patch(Some(&base)).unwrap(),
            json!({"issuer": null, "colors": {"primary": null}})
        );
        // Removing the logo only.
        let mut form = base.clone();
        form.issuer.logo = LogoField::None;
        assert_eq!(
            form.patch(Some(&base)).unwrap(),
            json!({"issuer": {"logo": null}})
        );
    }

    #[test]
    fn create_patch_has_every_set_field_and_no_nulls() {
        let mut form = BrandForm::new_brand(Locale::Es, &["nautaz".into()]);
        assert!(form.create);
        assert_eq!(form.name, "Marca nueva");
        assert_eq!(form.id, "marca-nueva");
        form.recipient.name = "Cliente".into();
        form.set_color("accent", "#D6AE60");
        assert!(form.dirty(None));
        assert_eq!(
            form.patch(None).unwrap(),
            json!({"name": "Marca nueva", "recipient": {"name": "Cliente"},
                   "colors": {"accent": "#D6AE60"}})
        );
        // A new brand is dirty even against a baseline.
        assert!(form.dirty(Some(&form.clone())));
    }

    #[test]
    fn reset_takes_one_field_and_keeps_other_edits() {
        let saved = acme();
        let mut form = saved.clone();
        form.name = "Acme Corp".into();
        form.set_color("primary", "#000000");
        form.set_color("text", "#111111");
        let host = BrandForm {
            colors: Default::default(),
            ..saved.clone()
        };
        let next = apply_reset(&form, &host, "colors.primary");
        assert_eq!(next.color("primary"), "");
        assert_eq!(next.color("text"), "#111111");
        assert_eq!(next.name, "Acme Corp");
        let next = apply_reset(&form, &BrandForm::default(), "issuer");
        assert!(next.issuer.is_empty());
        assert_eq!(apply_reset(&form, &host, "colors").colors, host.colors);
        assert_eq!(apply_reset(&form, &host, "locale").locale, saved.locale);
        assert!(reset_field_ok("colors.border"));
        assert!(reset_field_ok("footer"));
        assert!(!reset_field_ok("colors.pass"));
        assert!(!reset_field_ok("name"));
    }

    #[test]
    fn validation_points_at_each_field() {
        let mut form = BrandForm {
            create: true,
            id: "Bad Id".into(),
            ..BrandForm::default()
        };
        form.issuer.url = "https://x.test".into();
        form.recipient.logo = LogoField::Path("relative.png".into());
        form.recipient.name = "R".into();
        form.set_color("border", "#12345");
        form.footer = "x".repeat(201);
        let fields: Vec<String> = validate(&form, &[])
            .into_iter()
            .map(|(f, _)| f.as_str())
            .collect();
        assert_eq!(
            fields,
            [
                "name",
                "id",
                "issuer.name",
                "recipient.logo",
                "footer",
                "colors.border"
            ]
        );
        assert!(form.patch(None).is_none());
        // Taken and reserved ids (create only).
        let mut form = BrandForm::new_brand(Locale::En, &[]);
        form.id = "acme".into();
        assert_eq!(
            validate(&form, &["acme".into()])[0],
            (Field::Id, BrandKey::ErrIdTaken)
        );
        form.id = "nautaz".into();
        assert_eq!(validate(&form, &[])[0].1, BrandKey::ErrIdTaken);
        form.create = false;
        assert!(validate(&form, &["nautaz".into()]).is_empty());
    }

    #[test]
    fn slug_and_unique_ids() {
        assert_eq!(slug_from_name("Acme QA"), "acme-qa");
        assert_eq!(slug_from_name("  Ñandú & Cía.  "), "nandu-cia");
        assert_eq!(slug_from_name("Acme (copia)"), "acme-copia");
        assert_eq!(slug_from_name("¡¡!!"), "brand");
        assert_eq!(slug_from_name("Nautaz"), "brand");
        assert_eq!(slug_from_name(&"x".repeat(60)).len(), 40);
        let taken = vec!["acme".to_owned(), "acme-2".to_owned()];
        assert_eq!(unique_id("acme", &taken), "acme-3");
        assert_eq!(unique_id("globex", &taken), "globex");
        assert_eq!(unique_id("nautaz", &[]), "nautaz-2");
        let long = "y".repeat(40);
        let id = unique_id(&long, std::slice::from_ref(&long));
        assert_eq!(id.len(), 40);
        assert!(id.ends_with("-2"));
    }

    #[test]
    fn duplicates_are_named_copies_with_logo_files() {
        assert_eq!(duplicate_name(Locale::Es, "Acme"), "Acme (copia)");
        assert_eq!(duplicate_name(Locale::Es, "Acme (copia)"), "Acme (copia)");
        assert_eq!(duplicate_name(Locale::En, "Acme"), "Acme (copy)");
        let copy = acme().duplicate(
            Locale::Es,
            &["nautaz".into(), "acme".into()],
            Some(Path::new("/cfg/report-brand")),
        );
        assert!(copy.create);
        assert_eq!(copy.name, "Acme (copia)");
        assert_eq!(copy.id, "acme-copia");
        assert_eq!(
            copy.issuer.logo,
            LogoField::Path(format!("/cfg/report-brand/{}.png", "a".repeat(64)))
        );
        assert_eq!(copy.color("primary"), "#0A5C36");
        let patch = copy.patch(None).unwrap();
        assert_eq!(patch["issuer"]["name"], "Acme QA");
        assert_eq!(patch["locale"], "es");
        // Without the logo folder the logo is dropped rather than sent as a stored name.
        let copy = acme().duplicate(Locale::En, &[], None);
        assert_eq!(copy.issuer.logo, LogoField::None);
    }

    #[test]
    fn hex_and_hsv_round_trip() {
        assert_eq!(normalize_hex("#0a5c36").as_deref(), Some("#0A5C36"));
        assert_eq!(normalize_hex("fff").as_deref(), Some("#FFFFFF"));
        assert_eq!(normalize_hex(" #ABC ").as_deref(), Some("#AABBCC"));
        assert!(normalize_hex("#12345").is_none());
        assert!(normalize_hex("#GGGGGG").is_none());
        assert!(normalize_hex("").is_none());
        assert_eq!(parse_hex("#236F7A"), Some([0x23, 0x6F, 0x7A]));
        assert_eq!(to_hex([0x23, 0x6F, 0x7A]), "#236F7A");
        assert_eq!(rgb_to_hsv([255, 0, 0]), [0.0, 1.0, 1.0]);
        assert_eq!(hsv_to_rgb([0.0, 0.0, 0.0]), [0, 0, 0]);
        assert_eq!(hsv_to_rgb([1.0 / 3.0, 1.0, 1.0]), [0, 255, 0]);
        for rgb in [
            [0x23, 0x6F, 0x7A],
            [0xD6, 0xAE, 0x60],
            [0x10, 0x3E, 0x48],
            [0xFF, 0xFF, 0xFF],
            [0x80, 0x80, 0x80],
            [0xB2, 0x3C, 0x35],
        ] {
            assert_eq!(hsv_to_rgb(rgb_to_hsv(rgb)), rgb, "{rgb:?}");
        }
    }

    #[test]
    fn preview_contrast_and_adjustments_parse() {
        let preview = json!({
            "contrast": [
                {"pair": "text/background", "ratio": 14.2, "min": 4.5, "pass": true},
                {"pair": "primary/background", "ratio": 4.6, "min": 4.5, "pass": true},
            ],
            "warnings": [
                {"code": "brandingWarning", "pair": "primary/background", "color": "primary",
                 "given": "#9AD0F5", "used": "#3A7FB0", "ratio": 1.6, "adjustedRatio": 4.6, "min": 4.5},
                {"code": "other"},
            ]
        });
        let rows = parse_contrast(&preview);
        assert_eq!(rows.len(), 2);
        assert!(rows[1].pass);
        let adjusted = parse_adjustments(&preview);
        assert_eq!(adjusted.len(), 1);
        assert_eq!(adjusted[0].color, "primary");
        assert_eq!(adjusted[0].used, "#3A7FB0");
        assert_eq!(
            pair_label(Locale::Es, "text/background"),
            "Texto sobre fondo"
        );
        assert_eq!(
            pair_label(Locale::En, "onPrimary/primary"),
            "Text on primary"
        );
        assert_eq!(color_label(Locale::Es, "surface"), "Superficie");
    }

    #[test]
    fn errors_are_translated() {
        assert_eq!(
            error_text(Locale::Es, "BRAND_NOT_FOUND", "x"),
            "Esa marca ya no existe. Actualiza la lista."
        );
        assert!(error_text(Locale::En, "BRAND_READ_ONLY", "x").contains("read-only"));
        assert!(error_text(Locale::Es, "BRAND_LIMIT", "x").contains("32"));
        assert_eq!(
            error_text(
                Locale::En,
                "INVALID_ARGUMENT",
                "colors.text must be #RRGGBB"
            ),
            "Invalid value: colors.text must be #RRGGBB"
        );
        assert!(error_text(Locale::Es, "INVALID_BRAND", "m").ends_with(": m"));
        assert!(error_text(Locale::En, "BRAND_LOGO_INVALID", "x").contains("PNG"));
        assert_eq!(
            error_text(Locale::En, "WHATEVER", "boom"),
            "Could not apply the change (WHATEVER: boom)."
        );
    }

    #[test]
    fn enabled_actions_follow_selection_dirty_and_limits() {
        let list = parse_list(&json!({"default": "nautaz", "brands": [
            {"id": "nautaz", "name": "Nautaz", "readOnly": true, "default": true},
            {"id": "acme", "name": "Acme", "readOnly": false, "default": false},
        ]}))
        .unwrap();
        let builtin = actions(&list, Some("nautaz"), false, false, true, false);
        assert!(builtin.add && builtin.duplicate);
        assert!(!builtin.delete && !builtin.make_default && !builtin.save);
        let acme = actions(&list, Some("acme"), false, false, true, false);
        assert!(acme.delete && acme.make_default && acme.duplicate);
        assert!(!acme.save && !acme.discard);
        let edited = actions(&list, Some("acme"), false, true, true, false);
        assert!(edited.save && edited.discard);
        let invalid = actions(&list, Some("acme"), false, true, false, false);
        assert!(!invalid.save && invalid.discard);
        let creating = actions(&list, Some("new"), true, true, true, false);
        assert!(creating.save && !creating.delete && !creating.make_default && !creating.duplicate);
        let busy = actions(&list, Some("acme"), false, true, true, true);
        assert_eq!(busy, Actions::default());
        // 32 saved brands: no add nor duplicate.
        let mut full = list.clone();
        for i in 0..31 {
            full.rows.push(BrandRow {
                id: format!("b{i}"),
                name: String::new(),
                read_only: false,
                default: false,
                logos: vec![],
                warnings: 0,
                error: None,
            });
        }
        let at_limit = actions(&full, Some("acme"), false, false, true, false);
        assert!(!at_limit.add && !at_limit.duplicate && at_limit.delete);
    }

    #[test]
    fn debounce_waits_after_the_last_edit() {
        let t0 = Instant::now();
        let mut d = Debounce::default();
        assert_eq!(d.take(t0), Err(None));
        d.touch(t0);
        assert!(d.pending());
        assert_eq!(
            d.take(t0 + Duration::from_millis(100)),
            Err(Some(Duration::from_millis(50)))
        );
        d.touch(t0 + Duration::from_millis(100));
        assert!(d.take(t0 + Duration::from_millis(200)).is_err());
        assert_eq!(d.take(t0 + Duration::from_millis(250)), Ok(()));
        assert!(!d.pending());
    }

    #[test]
    fn eyedropper_maps_points_and_composites_over_white() {
        // A 400×300 frame drawn at half size from (100, 50).
        let image = [100.0, 50.0, 200.0, 150.0];
        assert_eq!(pixel_at(image, (400, 300), (100.0, 50.0)), Some((0, 0)));
        assert_eq!(
            pixel_at(image, (400, 300), (200.0, 125.0)),
            Some((200, 150))
        );
        assert_eq!(
            pixel_at(image, (400, 300), (299.9, 199.9)),
            Some((399, 299))
        );
        assert_eq!(pixel_at(image, (400, 300), (300.0, 100.0)), None);
        assert_eq!(pixel_at(image, (400, 300), (99.0, 100.0)), None);
        assert_eq!(pixel_at(image, (0, 0), (150.0, 100.0)), None);
        // Opaque BGRA → RGB; fully transparent → white; half-premultiplied red → pink.
        assert_eq!(visible_rgb([0x7A, 0x6F, 0x23, 255]), [0x23, 0x6F, 0x7A]);
        assert_eq!(visible_rgb([0, 0, 0, 0]), [255, 255, 255]);
        assert_eq!(visible_rgb([0, 0, 128, 128]), [255, 127, 127]);
    }
}
