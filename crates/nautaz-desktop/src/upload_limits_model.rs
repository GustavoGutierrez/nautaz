//! Pure model of the «Archivos adjuntos» preferences section (no egui, no engine; TDD).
//!
//! It reads the `uploadLimits` block of the `artifacts` view (effective limits, where
//! each one comes from, the saved and the default pair), turns sizes into friendly text
//! (`500 MB`, `4 GB`, `1,5 GB`) and back, checks the two fields with the protocol's own
//! rules before anything is sent and builds the exact `artifacts setUploadLimits`
//! command the window runs (`source:"ui"`). Units are binary: 1 GB = 1024 MB, the same
//! bytes the protocol counts.

use crate::i18n::{Key, Locale, tr, tr_n};
use nautaz_protocol::{
    ArtifactsAction, ArtifactsQuery, CommandError, DirVia, MAX_UPLOAD_LIMIT_BYTES,
    MIN_UPLOAD_LIMIT_BYTES, UploadLimits,
};
use serde_json::Value;

const MB: u64 = 1024 * 1024;
const GB: u64 = 1024 * MB;

/// The `uploadLimits` block of the `artifacts` view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UploadLimitsView {
    /// Effective limits (what `upload` enforces now).
    pub limits: UploadLimits,
    pub file_via: DirVia,
    pub total_via: DirVia,
    /// Saved in the preferences (`artifacts.json`), even when a variable overrides it.
    pub saved: Option<UploadLimits>,
    pub default: UploadLimits,
    pub env_file: String,
    pub env_total: String,
}

impl UploadLimitsView {
    /// The pair the fields edit: the saved one, else the default (never the variables).
    pub fn configured(&self) -> UploadLimits {
        self.saved.unwrap_or(self.default)
    }
}

/// Parses `view["uploadLimits"]` (`None` when absent or malformed).
pub fn parse_upload_view(view: &Value) -> Option<UploadLimitsView> {
    let block = view.get("uploadLimits")?;
    let pair = |value: &Value| serde_json::from_value::<UploadLimits>(value.clone()).ok();
    let via = |name: &str| serde_json::from_value::<DirVia>(block["via"][name].clone()).ok();
    Some(UploadLimitsView {
        limits: UploadLimits {
            max_file_bytes: block.get("maxFileBytes")?.as_u64()?,
            max_total_bytes: block.get("maxTotalBytes")?.as_u64()?,
        },
        file_via: via("maxFileBytes")?,
        total_via: via("maxTotalBytes")?,
        saved: block.get("saved").and_then(pair),
        default: block.get("default").and_then(pair).unwrap_or_default(),
        env_file: block["env"]["maxFileBytes"]
            .as_str()
            .unwrap_or(nautaz_protocol::ENV_UPLOAD_MAX_FILE_BYTES)
            .to_owned(),
        env_total: block["env"]["maxTotalBytes"]
            .as_str()
            .unwrap_or(nautaz_protocol::ENV_UPLOAD_MAX_TOTAL_BYTES)
            .to_owned(),
    })
}

fn trim_decimals(value: f64, decimals: usize) -> String {
    let text = format!("{value:.decimals$}");
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        text
    }
}

/// Friendly size: `4 GB`, `1,5 GB` (Spanish decimal comma), `250 MB`, `0,5 MB`.
pub fn size_text(locale: Locale, bytes: u64) -> String {
    let text = if bytes >= GB {
        format!("{} GB", trim_decimals(bytes as f64 / GB as f64, 2))
    } else {
        format!("{} MB", trim_decimals(bytes as f64 / MB as f64, 1))
    };
    match locale {
        Locale::Es => text.replace('.', ","),
        Locale::En => text,
    }
}

/// Why a size field cannot be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SizeError {
    Empty,
    /// Not a positive number with an optional `MB`/`GB` unit.
    Unreadable,
}

/// Reads `500 MB`, `4GB`, `1,5 gb`, `2 GiB`, `750 M`, `3 g`; a bare number is MB.
pub fn parse_size(text: &str) -> Result<u64, SizeError> {
    let text = text.trim();
    if text.is_empty() {
        return Err(SizeError::Empty);
    }
    let split = text
        .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == ','))
        .unwrap_or(text.len());
    let (number, unit) = text.split_at(split);
    let number = number.replace(',', ".");
    if number.is_empty() || number.matches('.').count() > 1 {
        return Err(SizeError::Unreadable);
    }
    let value: f64 = number.parse().map_err(|_| SizeError::Unreadable)?;
    let multiplier = match unit.trim().to_ascii_lowercase().as_str() {
        "" | "m" | "mb" | "mib" => MB,
        "g" | "gb" | "gib" => GB,
        _ => return Err(SizeError::Unreadable),
    };
    let bytes = (value * multiplier as f64).round();
    if !(bytes.is_finite() && bytes > 0.0) || bytes > u64::MAX as f64 {
        return Err(SizeError::Unreadable);
    }
    Ok(bytes as u64)
}

/// Field of the section.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UploadField {
    File,
    Total,
}
impl UploadField {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::File => "maxFile",
            Self::Total => "maxTotal",
        }
    }
}

/// What «Aplicar» does with the two fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UploadApply {
    /// The fields hold the configured limits already: nothing to send.
    Unchanged,
    /// A field the protocol would refuse: the message is shown under it, nothing is sent.
    Invalid(UploadField, String),
    /// The `setUploadLimits` command to run.
    Ready(Box<ArtifactsQuery>),
}

fn size_error(locale: Locale, error: SizeError) -> String {
    match error {
        SizeError::Empty | SizeError::Unreadable => tr(locale, Key::UploadsErrorNumber).to_owned(),
    }
}

fn range_text(locale: Locale) -> String {
    tr_n(
        locale,
        Key::UploadsErrorRange,
        size_text(locale, MIN_UPLOAD_LIMIT_BYTES),
    )
    .replace("{max}", &size_text(locale, MAX_UPLOAD_LIMIT_BYTES))
}

/// Checks both fields and builds the command: the defaults become `reset:true`.
pub fn upload_input(
    locale: Locale,
    view: &UploadLimitsView,
    file_text: &str,
    total_text: &str,
) -> UploadApply {
    let file = match parse_size(file_text) {
        Ok(bytes) => bytes,
        Err(error) => return UploadApply::Invalid(UploadField::File, size_error(locale, error)),
    };
    let total = match parse_size(total_text) {
        Ok(bytes) => bytes,
        Err(error) => return UploadApply::Invalid(UploadField::Total, size_error(locale, error)),
    };
    let in_range = |bytes: u64| (MIN_UPLOAD_LIMIT_BYTES..=MAX_UPLOAD_LIMIT_BYTES).contains(&bytes);
    if !in_range(file) {
        return UploadApply::Invalid(UploadField::File, range_text(locale));
    }
    if !in_range(total) {
        return UploadApply::Invalid(UploadField::Total, range_text(locale));
    }
    let Ok(limits) = UploadLimits::new(file, total) else {
        return UploadApply::Invalid(
            UploadField::Total,
            tr(locale, Key::UploadsErrorBelowFile).to_owned(),
        );
    };
    if limits == view.configured() {
        return UploadApply::Unchanged;
    }
    if limits == view.default {
        return UploadApply::Ready(Box::new(upload_reset_query()));
    }
    let mut query = ArtifactsQuery::new(ArtifactsAction::SetUploadLimits);
    query.max_file_bytes = Some(limits.max_file_bytes);
    query.max_total_bytes = Some(limits.max_total_bytes);
    UploadApply::Ready(Box::new(query))
}

/// «Restablecer»: forget the saved limits.
pub fn upload_reset_query() -> ArtifactsQuery {
    let mut query = ArtifactsQuery::new(ArtifactsAction::SetUploadLimits);
    query.reset = Some(true);
    query
}

/// Where a limit comes from, in words.
pub fn via_text(locale: Locale, via: DirVia, env: &str) -> String {
    match via {
        DirVia::Env => tr_n(locale, Key::ArtifactsViaEnv, env),
        DirVia::Config => tr(locale, Key::UploadsViaConfig).to_owned(),
        _ => tr(locale, Key::UploadsViaDefault).to_owned(),
    }
}

/// The default pair in words («Por defecto: 4 GB por archivo, 8 GB en total»).
pub fn default_text(locale: Locale, default: UploadLimits) -> String {
    tr_n(
        locale,
        Key::UploadsDefault,
        size_text(locale, default.max_file_bytes),
    )
    .replace("{total}", &size_text(locale, default.max_total_bytes))
}

/// Warning when a variable overrides a limit: the field edits the saved value only.
pub fn override_text(locale: Locale, view: &UploadLimitsView) -> Option<String> {
    let names: Vec<&str> = [
        (view.file_via, view.env_file.as_str()),
        (view.total_via, view.env_total.as_str()),
    ]
    .into_iter()
    .filter(|(via, _)| *via == DirVia::Env)
    .map(|(_, name)| name)
    .collect();
    (!names.is_empty()).then(|| tr_n(locale, Key::UploadsOverridden, names.join(", ")))
}

/// A refused change in words (the protocol message keeps the detail).
pub fn error_text(locale: Locale, error: &CommandError) -> String {
    let key = match error.code.as_str() {
        "CONFIG_UNAVAILABLE" => Key::ArtifactsErrorConfig,
        _ => Key::ArtifactsErrorGeneric,
    };
    tr_n(locale, key, &error.message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn view_json() -> Value {
        json!({
            "dirs": {},
            "uploadLimits": {
                "maxFileBytes": 20 * MB, "maxTotalBytes": 8 * GB,
                "via": {"maxFileBytes": "env", "maxTotalBytes": "config"},
                "saved": {"maxFileBytes": GB, "maxTotalBytes": 8 * GB},
                "default": {"maxFileBytes": 4 * GB, "maxTotalBytes": 8 * GB},
                "env": {"maxFileBytes": "NAUTAZ_UPLOAD_MAX_FILE_BYTES",
                        "maxTotalBytes": "NAUTAZ_UPLOAD_MAX_TOTAL_BYTES"},
                "ignoredEnv": [], "min": MB, "max": 64 * GB,
            }
        })
    }

    fn defaults_view() -> UploadLimitsView {
        UploadLimitsView {
            limits: UploadLimits::default(),
            file_via: DirVia::Default,
            total_via: DirVia::Default,
            saved: None,
            default: UploadLimits::default(),
            env_file: "NAUTAZ_UPLOAD_MAX_FILE_BYTES".into(),
            env_total: "NAUTAZ_UPLOAD_MAX_TOTAL_BYTES".into(),
        }
    }

    #[test]
    fn upload_view_parses_limits_sources_and_saved_pair() {
        let view = parse_upload_view(&view_json()).unwrap();
        assert_eq!(view.limits.max_file_bytes, 20 * MB);
        assert_eq!(
            (view.file_via, view.total_via),
            (DirVia::Env, DirVia::Config)
        );
        assert_eq!(view.saved, Some(UploadLimits::new(GB, 8 * GB).unwrap()));
        assert_eq!(view.configured(), view.saved.unwrap());
        assert_eq!(view.default, UploadLimits::default());
        assert_eq!(parse_upload_view(&json!({"dirs": {}})), None);
        let mut broken = view_json();
        broken["uploadLimits"]["via"]["maxFileBytes"] = json!("somewhere");
        assert_eq!(parse_upload_view(&broken), None);
        assert_eq!(defaults_view().configured(), UploadLimits::default());
    }

    #[test]
    fn sizes_are_friendly_both_ways() {
        assert_eq!(size_text(Locale::Es, 4 * GB), "4 GB");
        assert_eq!(size_text(Locale::Es, 3 * GB / 2), "1,5 GB");
        assert_eq!(size_text(Locale::En, 3 * GB / 2), "1.5 GB");
        assert_eq!(size_text(Locale::En, 250 * MB), "250 MB");
        assert_eq!(size_text(Locale::Es, MB / 2), "0,5 MB");
        assert_eq!(size_text(Locale::En, 64 * GB), "64 GB");
        for (text, bytes) in [
            ("500 MB", 500 * MB),
            ("500", 500 * MB),
            (" 4GB ", 4 * GB),
            ("1,5 gb", 3 * GB / 2),
            ("1.5 GB", 3 * GB / 2),
            ("2 GiB", 2 * GB),
            ("750 M", 750 * MB),
            ("3 g", 3 * GB),
        ] {
            assert_eq!(parse_size(text), Ok(bytes), "{text:?}");
        }
        assert_eq!(parse_size("  "), Err(SizeError::Empty));
        for bad in ["GB", "4 TB", "abc", "-1 GB", "0", "1.2.3 GB", "4 GB extra"] {
            assert!(parse_size(bad).is_err(), "{bad:?}");
        }
        // What the window shows reads back to the same bytes.
        for bytes in [MB, 250 * MB, 4 * GB, 3 * GB / 2, 64 * GB] {
            assert_eq!(parse_size(&size_text(Locale::Es, bytes)), Ok(bytes));
        }
    }

    #[test]
    fn apply_checks_both_fields_before_sending() {
        let view = defaults_view();
        let es = Locale::Es;
        assert_eq!(
            upload_input(es, &view, "4 GB", "8 GB"),
            UploadApply::Unchanged
        );
        assert!(matches!(
            upload_input(es, &view, "mucho", "8 GB"),
            UploadApply::Invalid(UploadField::File, text) if text.contains("500 MB")
        ));
        assert!(matches!(
            upload_input(es, &view, "4 GB", ""),
            UploadApply::Invalid(UploadField::Total, _)
        ));
        assert!(matches!(
            upload_input(es, &view, "0,5 MB", "8 GB"),
            UploadApply::Invalid(UploadField::File, text) if text.contains("1 MB") && text.contains("64 GB")
        ));
        assert!(matches!(
            upload_input(Locale::En, &view, "4 GB", "65 GB"),
            UploadApply::Invalid(UploadField::Total, _)
        ));
        assert!(matches!(
            upload_input(Locale::En, &view, "4 GB", "2 GB"),
            UploadApply::Invalid(UploadField::Total, text) if text.contains("per-file")
        ));
        let UploadApply::Ready(query) = upload_input(es, &view, "500 MB", "1 GB") else {
            panic!("ready")
        };
        assert_eq!(
            serde_json::to_value(&query).unwrap(),
            json!({"action": "setUploadLimits", "maxFileBytes": 500 * MB, "maxTotalBytes": GB})
        );
        assert!(query.validate().is_ok());
        // Back to the defaults from a saved pair: reset, so nothing stays saved.
        let saved = parse_upload_view(&view_json()).unwrap();
        let UploadApply::Ready(reset) = upload_input(es, &saved, "4 GB", "8 GB") else {
            panic!("ready")
        };
        assert_eq!(*reset, upload_reset_query());
        assert!(reset.validate().is_ok());
        assert_eq!(
            upload_input(es, &saved, "1 GB", "8 GB"),
            UploadApply::Unchanged
        );
    }

    #[test]
    fn sources_defaults_and_overrides_in_words() {
        let es = Locale::Es;
        assert_eq!(via_text(es, DirVia::Default, "X"), "Por defecto");
        assert_eq!(
            via_text(Locale::En, DirVia::Config, "X"),
            "Saved in preferences"
        );
        assert_eq!(
            via_text(es, DirVia::Env, "NAUTAZ_UPLOAD_MAX_FILE_BYTES"),
            "Variable NAUTAZ_UPLOAD_MAX_FILE_BYTES"
        );
        assert_eq!(
            default_text(es, UploadLimits::default()),
            "Por defecto: 4 GB por archivo, 8 GB en total."
        );
        assert_eq!(
            default_text(Locale::En, UploadLimits::default()),
            "Default: 4 GB per file, 8 GB in total."
        );
        let view = parse_upload_view(&view_json()).unwrap();
        let text = override_text(es, &view).unwrap();
        assert!(text.contains("NAUTAZ_UPLOAD_MAX_FILE_BYTES"), "{text}");
        assert!(!text.contains("TOTAL"), "{text}");
        assert_eq!(override_text(es, &defaults_view()), None);
        let config = CommandError::new("CONFIG_UNAVAILABLE", "no HOME");
        assert!(error_text(es, &config).contains("no HOME"));
    }
}
