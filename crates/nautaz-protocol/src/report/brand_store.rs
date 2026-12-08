//! Spec 044-A: saved report brands (`nautaz.report-brands/v1`).
//!
//! Pure model of `<config>/report-brands.json`: several named brands, an optional default,
//! and the operations of the `artifacts` brand actions (create/update by partial patch,
//! delete, choose the default, reset fields). The built-in `nautaz` brand is not stored:
//! it is always listed, read-only, and used when no brand is chosen. Logos are stored once
//! by content (`<config>/report-brand/<sha256>.<ext>`) and shared across brands; the
//! runtime copies them and removes the copies no brand references
//! ([`ReportBrandStore::unreferenced_logos`]).

use super::super::*;

use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub const REPORT_BRANDS_SCHEMA: &str = "nautaz.report-brands/v1";
pub const REPORT_BRANDS_FILE: &str = "report-brands.json";
/// Folder of the stored logos, next to the brands file.
pub const REPORT_BRAND_LOGO_DIR: &str = "report-brand";
pub const MAX_SAVED_BRANDS: usize = 32;
/// The built-in brand: always present, read-only, never stored.
pub const BUILTIN_BRAND_ID: &str = "nautaz";
pub const BUILTIN_BRAND_NAME: &str = "Nautaz";
pub const MAX_BRAND_ID_LEN: usize = 40;
/// Fields `resetReportBrand` accepts (besides `colors.<key>`).
pub const BRAND_RESET_FIELDS: [&str; 9] = [
    "issuer",
    "recipient",
    "colors",
    "footer",
    "locale",
    "issuer.url",
    "issuer.logo",
    "recipient.url",
    "recipient.logo",
];

/// `[a-z0-9-]{1,40}`.
pub fn validate_brand_id(id: &str) -> Result<(), CommandError> {
    if id.is_empty()
        || id.len() > MAX_BRAND_ID_LEN
        || !id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return Err(CommandError::invalid_argument(format!(
            "brand id must be 1-{MAX_BRAND_ID_LEN} characters of a-z, 0-9 and -; got {id:?}"
        )));
    }
    Ok(())
}

fn writable_id(id: &str) -> Result<(), CommandError> {
    validate_brand_id(id)?;
    if id == BUILTIN_BRAND_ID {
        return Err(CommandError::new(
            "BRAND_READ_ONLY",
            "the built-in nautaz brand cannot be changed or deleted; create your own brand id",
        ));
    }
    Ok(())
}

fn not_found(id: &str) -> CommandError {
    CommandError::new(
        "BRAND_NOT_FOUND",
        format!("no saved report brand {id:?} (see artifacts reportBrands)"),
    )
    .with_details(json!({"id": id}))
}

fn logo_ext(mime: &str) -> Option<&'static str> {
    match mime {
        "image/png" => Some("png"),
        "image/jpeg" => Some("jpg"),
        "image/webp" => Some("webp"),
        "image/svg+xml" => Some("svg"),
        _ => None,
    }
}

/// `<sha256>.<ext>` of a stored logo.
pub fn stored_logo_name(sha256: &str, mime: &str) -> String {
    format!("{sha256}.{}", logo_ext(mime).unwrap_or("bin"))
}

/// A stored logo name: 64 lowercase hex, a dot and png/jpg/webp/svg. Nothing else is ever
/// read from or deleted in the logo folder.
pub fn is_stored_logo_name(name: &str) -> bool {
    let Some((hash, ext)) = name.split_once('.') else {
        return false;
    };
    hash.len() == 64
        && hash
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && matches!(ext, "png" | "jpg" | "webp" | "svg")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedParty {
    pub name: String,
    pub url: Option<String>,
    /// Stored logo name ([`is_stored_logo_name`]).
    pub logo: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedBrand {
    /// Display name (the list shows it; the id is the key).
    pub name: String,
    pub issuer: Option<SavedParty>,
    pub recipient: Option<SavedParty>,
    pub colors: BTreeMap<String, Rgb>,
    pub footer: Option<String>,
    pub locale: Option<ReportLocale>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReportBrandStore {
    /// `None` = the built-in brand.
    pub default: Option<String>,
    pub brands: BTreeMap<String, SavedBrand>,
}

/// One field of a patch: absent, `null` (remove) or a value.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum PatchField<T> {
    #[default]
    Keep,
    Remove,
    Set(T),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PartyPatch {
    pub name: Option<String>,
    pub url: PatchField<String>,
    /// A source path until the runtime maps it to a stored name ([`BrandPatch::map_logos`]).
    pub logo: PatchField<String>,
}

/// Partial update of a saved brand (also the body of a preview).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BrandPatch {
    pub name: Option<String>,
    pub issuer: PatchField<PartyPatch>,
    pub recipient: PatchField<PartyPatch>,
    /// `null` clears all colors; inside, `null` removes one color.
    pub colors: PatchField<BTreeMap<String, Option<Rgb>>>,
    pub footer: PatchField<String>,
    pub locale: PatchField<ReportLocale>,
}

fn field<T>(
    map: &Map<String, Value>,
    key: &str,
    parse: impl FnOnce(&Value) -> Result<T, CommandError>,
) -> Result<PatchField<T>, CommandError> {
    match map.get(key) {
        None => Ok(PatchField::Keep),
        Some(Value::Null) => Ok(PatchField::Remove),
        Some(value) => parse(value).map(PatchField::Set),
    }
}

fn parse_party_patch(value: &Value, name: &str) -> Result<PartyPatch, CommandError> {
    let map = value
        .as_object()
        .ok_or_else(|| brand_error(format!("{name} must be an object or null")))?;
    if let Some(key) = map
        .keys()
        .find(|k| !matches!(k.as_str(), "name" | "url" | "logo"))
    {
        return Err(brand_error(format!("unknown key {name}.{key}")));
    }
    let party_name = match map.get("name") {
        None => None,
        Some(v) => Some(brand_text(
            v,
            &format!("{name}.name"),
            MAX_BRAND_TEXT_CHARS,
        )?),
    };
    Ok(PartyPatch {
        name: party_name,
        url: field(map, "url", |v| brand_text(v, &format!("{name}.url"), 300))?,
        logo: field(map, "logo", |v| {
            brand_text(v, &format!("{name}.logo"), 4_096)
        })?,
    })
}

/// Parse a brand patch: keys `name`, `issuer`, `recipient`, `colors`, `footer`, `locale`
/// (and an optional `schema`). `null` removes a field. Logos are source paths here.
pub fn parse_brand_patch(value: &Value) -> Result<BrandPatch, CommandError> {
    let map = value
        .as_object()
        .ok_or_else(|| brand_error("brand must be a JSON object"))?;
    const KEYS: [&str; 7] = [
        "schema",
        "name",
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
    let name = match map.get("name") {
        None => None,
        Some(v) => Some(brand_text(v, "name", MAX_BRAND_TEXT_CHARS)?),
    };
    let colors = field(map, "colors", |v| {
        let colors = v
            .as_object()
            .ok_or_else(|| brand_error("colors must be an object or null"))?;
        let mut out = BTreeMap::new();
        for (key, value) in colors {
            if !BRAND_COLOR_KEYS.contains(&key.as_str()) {
                return Err(brand_error(format!(
                    "unknown color {key:?}; use {}",
                    BRAND_COLOR_KEYS.join(", ")
                )));
            }
            let color = match value {
                Value::Null => None,
                v => Some(v.as_str().and_then(parse_hex_color).ok_or_else(|| {
                    brand_error(format!("colors.{key} must be #RRGGBB or null; got {v}"))
                })?),
            };
            out.insert(key.clone(), color);
        }
        Ok(out)
    })?;
    Ok(BrandPatch {
        name,
        issuer: field(map, "issuer", |v| parse_party_patch(v, "issuer"))?,
        recipient: field(map, "recipient", |v| parse_party_patch(v, "recipient"))?,
        colors,
        footer: field(map, "footer", |v| {
            brand_text(v, "footer", MAX_BRAND_TEXT_CHARS)
        })?,
        locale: field(map, "locale", |v| {
            ReportLocale::parse(v.as_str().unwrap_or_default())
        })?,
    })
}

impl BrandPatch {
    fn parties_mut(&mut self) -> [&mut PatchField<PartyPatch>; 2] {
        [&mut self.issuer, &mut self.recipient]
    }

    /// Logo source paths the runtime must load (issuer first).
    pub fn logo_sources(&self) -> Vec<String> {
        [&self.issuer, &self.recipient]
            .into_iter()
            .filter_map(|p| match p {
                PatchField::Set(PartyPatch {
                    logo: PatchField::Set(path),
                    ..
                }) => Some(path.clone()),
                _ => None,
            })
            .collect()
    }

    /// Replace every logo source by what `map` returns (the stored name).
    pub fn map_logos(
        &mut self,
        mut map: impl FnMut(&str) -> Result<String, CommandError>,
    ) -> Result<(), CommandError> {
        for party in self.parties_mut() {
            if let PatchField::Set(PartyPatch {
                logo: PatchField::Set(path),
                ..
            }) = party
            {
                *path = map(path)?;
            }
        }
        Ok(())
    }
}

fn apply_party(
    current: Option<SavedParty>,
    patch: &PatchField<PartyPatch>,
    which: &str,
) -> Result<Option<SavedParty>, CommandError> {
    let p = match patch {
        PatchField::Keep => return Ok(current),
        PatchField::Remove => return Ok(None),
        PatchField::Set(p) => p,
    };
    let mut party = match (current, &p.name) {
        (Some(party), _) => party,
        (None, Some(name)) => SavedParty {
            name: name.clone(),
            url: None,
            logo: None,
        },
        (None, None) => {
            return Err(brand_error(format!(
                "{which}.name is required to add the {which}"
            )));
        }
    };
    if let Some(name) = &p.name {
        party.name = name.clone();
    }
    match &p.url {
        PatchField::Keep => {}
        PatchField::Remove => party.url = None,
        PatchField::Set(url) => party.url = Some(url.clone()),
    }
    match &p.logo {
        PatchField::Keep => {}
        PatchField::Remove => party.logo = None,
        PatchField::Set(name) if is_stored_logo_name(name) => party.logo = Some(name.clone()),
        PatchField::Set(_) => {
            return Err(brand_error(format!(
                "{which}.logo was not stored (internal: map logos first)"
            )));
        }
    }
    Ok(Some(party))
}

impl SavedBrand {
    pub fn named(name: &str) -> Self {
        Self {
            name: name.to_string(),
            issuer: None,
            recipient: None,
            colors: BTreeMap::new(),
            footer: None,
            locale: None,
        }
    }

    /// `self` with `patch` applied (validated; logos must be stored names).
    pub fn patched(&self, patch: &BrandPatch) -> Result<Self, CommandError> {
        let mut next = self.clone();
        if let Some(name) = &patch.name {
            next.name = name.clone();
        }
        next.issuer = apply_party(next.issuer.take(), &patch.issuer, "issuer")?;
        next.recipient = apply_party(next.recipient.take(), &patch.recipient, "recipient")?;
        match &patch.colors {
            PatchField::Keep => {}
            PatchField::Remove => next.colors.clear(),
            PatchField::Set(colors) => {
                for (key, color) in colors {
                    match color {
                        Some(color) => next.colors.insert(key.clone(), *color),
                        None => next.colors.remove(key),
                    };
                }
            }
        }
        match &patch.footer {
            PatchField::Keep => {}
            PatchField::Remove => next.footer = None,
            PatchField::Set(footer) => next.footer = Some(footer.clone()),
        }
        match &patch.locale {
            PatchField::Keep => {}
            PatchField::Remove => next.locale = None,
            PatchField::Set(locale) => next.locale = Some(*locale),
        }
        Ok(next)
    }

    /// The brand as a resolve request (logos are stored names).
    pub fn to_request(&self) -> ReportBrandRequest {
        let party = |p: &Option<SavedParty>| {
            p.as_ref().map(|p| BrandPartyRequest {
                name: p.name.clone(),
                url: p.url.clone(),
                logo: p.logo.clone(),
            })
        };
        ReportBrandRequest {
            issuer: party(&self.issuer),
            recipient: party(&self.recipient),
            colors: self.colors.clone(),
            footer: self.footer.clone(),
            locale: self.locale,
        }
    }

    pub fn to_json(&self) -> Value {
        let party = |p: &Option<SavedParty>| {
            p.as_ref().map(|p| {
                let mut v = json!({"name": p.name});
                if let Some(url) = &p.url {
                    v["url"] = json!(url);
                }
                if let Some(logo) = &p.logo {
                    v["logo"] = json!(logo);
                }
                v
            })
        };
        let mut v = json!({"name": self.name});
        if let Some(issuer) = party(&self.issuer) {
            v["issuer"] = issuer;
        }
        if let Some(recipient) = party(&self.recipient) {
            v["recipient"] = recipient;
        }
        if !self.colors.is_empty() {
            let colors: Map<String, Value> = self
                .colors
                .iter()
                .map(|(k, c)| (k.clone(), json!(hex_color(*c))))
                .collect();
            v["colors"] = Value::Object(colors);
        }
        if let Some(footer) = &self.footer {
            v["footer"] = json!(footer);
        }
        if let Some(locale) = self.locale {
            v["locale"] = json!(locale.code());
        }
        v
    }

    fn logos(&self) -> impl Iterator<Item = &String> {
        [&self.issuer, &self.recipient]
            .into_iter()
            .filter_map(|p| p.as_ref().and_then(|p| p.logo.as_ref()))
    }
}

impl ReportBrandStore {
    /// Read the brands file. A malformed file is an error (never silently replaced).
    pub fn parse(value: &Value) -> Result<Self, CommandError> {
        let invalid = |message: String| CommandError::new("BRAND_STORE_INVALID", message);
        if value["schema"] != REPORT_BRANDS_SCHEMA {
            return Err(invalid(format!(
                "{REPORT_BRANDS_FILE}: schema must be {REPORT_BRANDS_SCHEMA}"
            )));
        }
        let mut store = Self::default();
        let brands = value["brands"].as_object().cloned().unwrap_or_default();
        for (id, brand) in brands {
            validate_brand_id(&id)
                .map_err(|e| invalid(format!("{REPORT_BRANDS_FILE}: {}", e.message)))?;
            if id == BUILTIN_BRAND_ID {
                return Err(invalid(format!(
                    "{REPORT_BRANDS_FILE}: id nautaz is reserved"
                )));
            }
            let patch = parse_brand_patch(&brand)
                .map_err(|e| invalid(format!("{REPORT_BRANDS_FILE}: {id}: {}", e.message)))?;
            let base = SavedBrand::named(patch.name.as_deref().unwrap_or(&id));
            let saved = base
                .patched(&patch)
                .map_err(|e| invalid(format!("{REPORT_BRANDS_FILE}: {id}: {}", e.message)))?;
            store.brands.insert(id, saved);
        }
        if store.brands.len() > MAX_SAVED_BRANDS {
            return Err(invalid(format!(
                "{REPORT_BRANDS_FILE}: more than {MAX_SAVED_BRANDS} brands"
            )));
        }
        store.default = match &value["default"] {
            Value::Null => None,
            Value::String(id) if store.brands.contains_key(id) => Some(id.clone()),
            other => {
                return Err(invalid(format!(
                    "{REPORT_BRANDS_FILE}: default {other} is not a saved brand"
                )));
            }
        };
        Ok(store)
    }

    pub fn to_json(&self) -> Value {
        let brands: Map<String, Value> = self
            .brands
            .iter()
            .map(|(id, b)| (id.clone(), b.to_json()))
            .collect();
        json!({"schema": REPORT_BRANDS_SCHEMA, "default": self.default, "brands": brands})
    }

    /// The brand after `patch` without storing it (`setReportBrand` dry run and preview).
    pub fn preview(
        &self,
        id: Option<&str>,
        patch: &BrandPatch,
    ) -> Result<SavedBrand, CommandError> {
        let base = match id {
            Some(id) => {
                writable_id(id)?;
                self.brands
                    .get(id)
                    .cloned()
                    .unwrap_or_else(|| SavedBrand::named(id))
            }
            None => SavedBrand::named("preview"),
        };
        base.patched(patch)
    }

    /// Create or update; `true` when created.
    pub fn set(&mut self, id: &str, patch: BrandPatch) -> Result<bool, CommandError> {
        writable_id(id)?;
        let created = !self.brands.contains_key(id);
        if created && self.brands.len() >= MAX_SAVED_BRANDS {
            return Err(CommandError::new(
                "BRAND_LIMIT",
                format!("at most {MAX_SAVED_BRANDS} saved report brands; delete one first"),
            ));
        }
        let next = self.preview(Some(id), &patch)?;
        self.brands.insert(id.to_string(), next);
        Ok(created)
    }

    /// Delete; `true` when it was the default (the default becomes the built-in brand).
    pub fn delete(&mut self, id: &str) -> Result<bool, CommandError> {
        writable_id(id)?;
        if self.brands.remove(id).is_none() {
            return Err(not_found(id));
        }
        let was_default = self.default.as_deref() == Some(id);
        if was_default {
            self.default = None;
        }
        Ok(was_default)
    }

    /// `None` or `nautaz` = the built-in brand.
    pub fn set_default(&mut self, id: Option<&str>) -> Result<(), CommandError> {
        match id {
            None | Some(BUILTIN_BRAND_ID) => self.default = None,
            Some(id) => {
                validate_brand_id(id)?;
                if !self.brands.contains_key(id) {
                    return Err(not_found(id));
                }
                self.default = Some(id.to_string());
            }
        }
        Ok(())
    }

    /// Reset the whole brand (keeps its name) or the given fields.
    pub fn reset(&mut self, id: &str, fields: Option<&[String]>) -> Result<(), CommandError> {
        writable_id(id)?;
        let brand = self.brands.get_mut(id).ok_or_else(|| not_found(id))?;
        let Some(fields) = fields else {
            *brand = SavedBrand::named(&brand.name);
            return Ok(());
        };
        for f in fields {
            let known = BRAND_RESET_FIELDS.contains(&f.as_str())
                || f.strip_prefix("colors.")
                    .is_some_and(|k| BRAND_COLOR_KEYS.contains(&k));
            if !known {
                return Err(CommandError::invalid_argument(format!(
                    "unknown field {f:?}; reset accepts {}, colors.<{}>",
                    BRAND_RESET_FIELDS.join(", "),
                    BRAND_COLOR_KEYS.join("|")
                )));
            }
        }
        for f in fields {
            match f.as_str() {
                "issuer" => brand.issuer = None,
                "recipient" => brand.recipient = None,
                "colors" => brand.colors.clear(),
                "footer" => brand.footer = None,
                "locale" => brand.locale = None,
                "issuer.url" | "issuer.logo" | "recipient.url" | "recipient.logo" => {
                    let (party, key) = f.split_once('.').unwrap_or_default();
                    let party = if party == "issuer" {
                        &mut brand.issuer
                    } else {
                        &mut brand.recipient
                    };
                    if let Some(party) = party {
                        if key == "url" {
                            party.url = None
                        } else {
                            party.logo = None
                        }
                    }
                }
                color => {
                    brand.colors.remove(color.trim_start_matches("colors."));
                }
            }
        }
        Ok(())
    }

    /// Stored logos some brand still uses.
    pub fn referenced_logos(&self) -> BTreeSet<String> {
        self.brands
            .values()
            .flat_map(SavedBrand::logos)
            .cloned()
            .collect()
    }

    /// Files of the logo folder to delete: stored-logo names no brand references (any
    /// other file is left alone).
    pub fn unreferenced_logos(&self, on_disk: &[String]) -> Vec<String> {
        let used = self.referenced_logos();
        on_disk
            .iter()
            .filter(|name| is_stored_logo_name(name) && !used.contains(*name))
            .cloned()
            .collect()
    }

    /// Brand for an export: the requested id, else the default; `None` = built-in.
    /// An unknown id is an error (never a silent fallback).
    pub fn select(
        &self,
        requested: Option<&str>,
    ) -> Result<Option<(&str, &SavedBrand)>, CommandError> {
        let id = match requested {
            Some(BUILTIN_BRAND_ID) => return Ok(None),
            Some(id) => {
                validate_brand_id(id)?;
                return self
                    .brands
                    .get_key_value(id)
                    .map(|(k, b)| Some((k.as_str(), b)))
                    .ok_or_else(|| not_found(id));
            }
            None => self.default.as_deref(),
        };
        Ok(id
            .and_then(|id| self.brands.get_key_value(id))
            .map(|(k, b)| (k.as_str(), b)))
    }
}

/// `reportBrand` view: the saved values, what the report uses, where each field comes
/// from (`saved` or `default` = Nautaz), contrast of every pair and the adjustments.
pub fn report_brand_view(
    id: &str,
    saved: Option<&SavedBrand>,
    resolved: &ResolvedBrand,
    is_default: bool,
) -> Value {
    let palette = &resolved.light;
    let used = |key: &str| match key {
        "primary" => palette.primary,
        "accent" => palette.accent,
        "text" => palette.text,
        "background" => palette.background,
        "surface" => palette.surface,
        _ => palette.border,
    };
    let mut colors = Map::new();
    for key in BRAND_COLOR_KEYS {
        let requested = saved.and_then(|s| s.colors.get(key)).copied();
        colors.insert(
            key.to_string(),
            json!({
                "source": if requested.is_some() { "saved" } else { "default" },
                "requested": requested.map(hex_color),
                "used": hex_color(used(key)),
            }),
        );
    }
    let source = |present: bool| if present { "saved" } else { "default" };
    let party = |p: Option<&SavedParty>, r: &Option<BrandParty>| {
        json!({
            "source": source(p.is_some()),
            "name": p.map(|p| p.name.clone()),
            "url": p.and_then(|p| p.url.clone()),
            "logo": r.as_ref().and_then(|r| r.logo.as_ref()).map(|l| json!({
                "sha256": l.sha256, "contentType": l.mime, "bytes": l.data.len(),
            })),
        })
    };
    let contrast: Vec<Value> = palette_pairs(palette)
        .iter()
        .map(|(pair, fg, bg, min)| {
            let ratio = fg.contrast(*bg);
            json!({"pair": pair, "ratio": round2(ratio), "min": min, "pass": ratio + 1e-4 >= *min})
        })
        .collect();
    json!({
        "id": id,
        "name": saved.map_or(BUILTIN_BRAND_NAME.to_string(), |s| s.name.clone()),
        "readOnly": id == BUILTIN_BRAND_ID,
        "default": is_default,
        "saved": saved.map(SavedBrand::to_json),
        "fields": {
            "issuer": party(saved.and_then(|s| s.issuer.as_ref()), &resolved.issuer),
            "recipient": party(saved.and_then(|s| s.recipient.as_ref()), &resolved.recipient),
            "colors": colors,
            "footer": {"source": source(saved.is_some_and(|s| s.footer.is_some())), "value": resolved.footer},
            "locale": {
                "source": source(saved.is_some_and(|s| s.locale.is_some())),
                "value": saved.and_then(|s| s.locale).map(ReportLocale::code),
            },
        },
        "darkScheme": resolved.dark.is_some(),
        "contrast": contrast,
        "warnings": resolved.warnings,
    })
}

#[cfg(test)]
#[path = "brand_store_tests.rs"]
mod tests;
