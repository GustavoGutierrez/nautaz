//! Configurable upload size limits (`artifacts uploadLimits`/`setUploadLimits`).
//!
//! The limits are a guardrail, not a memory bound: `upload` only hands paths to CEF and
//! Chromium streams the files from disk. Defaults are [`MAX_UPLOAD_FILE_BYTES`] per file
//! and [`MAX_UPLOAD_TOTAL_BYTES`] per upload set. Precedence per limit (pure,
//! [`resolve_upload_limits`]): `NAUTAZ_UPLOAD_MAX_FILE_BYTES` /
//! `NAUTAZ_UPLOAD_MAX_TOTAL_BYTES` > saved (`<config>/artifacts.json`, key `uploads`) >
//! default. The runtime keeps the saved value; the engine reads the effective limits at
//! upload time, so a change applies without a restart.

use super::*;

use serde::{Deserialize, Serialize};

/// Smallest accepted limit (per file and in total).
pub const MIN_UPLOAD_LIMIT_BYTES: u64 = 1024 * 1024;
/// Hard ceiling of any configured limit.
pub const MAX_UPLOAD_LIMIT_BYTES: u64 = 64 * 1024 * 1024 * 1024;
/// Environment override of the per-file limit (bytes).
pub const ENV_UPLOAD_MAX_FILE_BYTES: &str = "NAUTAZ_UPLOAD_MAX_FILE_BYTES";
/// Environment override of the per-set limit (bytes).
pub const ENV_UPLOAD_MAX_TOTAL_BYTES: &str = "NAUTAZ_UPLOAD_MAX_TOTAL_BYTES";

/// Upload size limits in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UploadLimits {
    pub max_file_bytes: u64,
    pub max_total_bytes: u64,
}

impl Default for UploadLimits {
    fn default() -> Self {
        Self {
            max_file_bytes: MAX_UPLOAD_FILE_BYTES,
            max_total_bytes: MAX_UPLOAD_TOTAL_BYTES,
        }
    }
}

fn check_range(field: &str, value: u64) -> Result<(), CommandError> {
    if !(MIN_UPLOAD_LIMIT_BYTES..=MAX_UPLOAD_LIMIT_BYTES).contains(&value) {
        return Err(CommandError::invalid_argument(format!(
            "{field} must be between {} and {} ({MIN_UPLOAD_LIMIT_BYTES}..={MAX_UPLOAD_LIMIT_BYTES} bytes), got {value}",
            format_size(MIN_UPLOAD_LIMIT_BYTES),
            format_size(MAX_UPLOAD_LIMIT_BYTES),
        ))
        .with_details(serde_json::json!({
            "field": field,
            "reason": "outOfRange",
            "min": MIN_UPLOAD_LIMIT_BYTES,
            "max": MAX_UPLOAD_LIMIT_BYTES,
        })));
    }
    Ok(())
}

impl UploadLimits {
    /// Checked pair: each limit in `MIN..=MAX`, the total at least the per-file limit.
    pub fn new(max_file_bytes: u64, max_total_bytes: u64) -> Result<Self, CommandError> {
        check_range("maxFileBytes", max_file_bytes)?;
        check_range("maxTotalBytes", max_total_bytes)?;
        if max_total_bytes < max_file_bytes {
            return Err(CommandError::invalid_argument(format!(
                "maxTotalBytes ({}) must be at least maxFileBytes ({})",
                format_size(max_total_bytes),
                format_size(max_file_bytes),
            ))
            .with_details(serde_json::json!({
                "field": "maxTotalBytes",
                "reason": "belowFile",
            })));
        }
        Ok(Self {
            max_file_bytes,
            max_total_bytes,
        })
    }

    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// `setUploadLimits`: the fields given replace those of `current`; the result is
    /// checked as a pair.
    pub fn merged(
        current: UploadLimits,
        max_file_bytes: Option<u64>,
        max_total_bytes: Option<u64>,
    ) -> Result<Self, CommandError> {
        Self::new(
            max_file_bytes.unwrap_or(current.max_file_bytes),
            max_total_bytes.unwrap_or(current.max_total_bytes),
        )
    }
}

/// Parses an environment override: a whole number of bytes within range.
pub fn parse_upload_limit_env(value: &str) -> Option<u64> {
    let bytes: u64 = value.trim().parse().ok()?;
    (MIN_UPLOAD_LIMIT_BYTES..=MAX_UPLOAD_LIMIT_BYTES)
        .contains(&bytes)
        .then_some(bytes)
}

/// Effective limits and where each one comes from (`env`, `config` or `default`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedUploadLimits {
    pub limits: UploadLimits,
    pub file_via: DirVia,
    pub total_via: DirVia,
    /// Variables set to a value that is not a number of bytes within range (ignored).
    pub ignored_env: Vec<&'static str>,
    /// The total was raised to the per-file limit (a per-file override above the total).
    pub total_raised: bool,
}

/// Pure precedence: valid env > saved > default, per limit. The total never ends below
/// the per-file limit.
pub fn resolve_upload_limits(
    env_file: Option<&str>,
    env_total: Option<&str>,
    saved: Option<UploadLimits>,
) -> ResolvedUploadLimits {
    let base = saved.unwrap_or_default();
    let base_via = if saved.is_some() {
        DirVia::Config
    } else {
        DirVia::Default
    };
    let mut ignored_env = Vec::new();
    let mut pick = |name: &'static str, env: Option<&str>, fallback: u64| match env
        .filter(|value| !value.trim().is_empty())
    {
        Some(value) => match parse_upload_limit_env(value) {
            Some(bytes) => (bytes, DirVia::Env),
            None => {
                ignored_env.push(name);
                (fallback, base_via)
            }
        },
        None => (fallback, base_via),
    };
    let (file, file_via) = pick(ENV_UPLOAD_MAX_FILE_BYTES, env_file, base.max_file_bytes);
    let (total, total_via) = pick(ENV_UPLOAD_MAX_TOTAL_BYTES, env_total, base.max_total_bytes);
    ResolvedUploadLimits {
        limits: UploadLimits {
            max_file_bytes: file,
            max_total_bytes: total.max(file),
        },
        file_via,
        total_via,
        ignored_env,
        total_raised: total < file,
    }
}

/// Human size with binary units (`4 GiB`, `250 MiB`, `1.5 GiB`, `512 KiB`, `12 B`).
pub fn format_size(bytes: u64) -> String {
    const UNITS: [(u64, &str); 4] = [
        (1 << 40, "TiB"),
        (1 << 30, "GiB"),
        (1 << 20, "MiB"),
        (1 << 10, "KiB"),
    ];
    for (unit, name) in UNITS {
        if bytes >= unit {
            let value = bytes as f64 / unit as f64;
            let text = format!("{value:.1}");
            let text = text.strip_suffix(".0").unwrap_or(&text);
            return format!("{text} {name}");
        }
    }
    format!("{bytes} B")
}

const CHANGE_HINT: &str =
    "change it with `artifacts setUploadLimits` (or Preferences > Attachments in the window)";

/// `UPLOAD_TOO_LARGE` for one file over the per-file limit.
pub fn upload_file_too_large(file: &str, size: u64, limits: UploadLimits) -> CommandError {
    CommandError::new(
        "UPLOAD_TOO_LARGE",
        format!(
            "{file:?} is {} ({size} bytes), over the per-file upload limit of {} ({} bytes); {CHANGE_HINT}",
            format_size(size),
            format_size(limits.max_file_bytes),
            limits.max_file_bytes,
        ),
    )
    .with_details(serde_json::json!({
        "file": file,
        "bytes": size,
        "limit": "maxFileBytes",
        "maxFileBytes": limits.max_file_bytes,
        "maxTotalBytes": limits.max_total_bytes,
    }))
}

/// `UPLOAD_TOO_LARGE` for a set over the total limit.
pub fn upload_total_too_large(total: u64, limits: UploadLimits) -> CommandError {
    CommandError::new(
        "UPLOAD_TOO_LARGE",
        format!(
            "the upload set is at least {} ({total} bytes), over the total upload limit of {} ({} bytes); {CHANGE_HINT}",
            format_size(total),
            format_size(limits.max_total_bytes),
            limits.max_total_bytes,
        ),
    )
    .with_details(serde_json::json!({
        "bytes": total,
        "limit": "maxTotalBytes",
        "maxFileBytes": limits.max_file_bytes,
        "maxTotalBytes": limits.max_total_bytes,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIB: u64 = 1024 * 1024;
    const GIB: u64 = 1024 * MIB;

    #[test]
    fn upload_limits_default_to_the_constants() {
        let limits = UploadLimits::default();
        assert_eq!(limits.max_file_bytes, 4 * GIB);
        assert_eq!(limits.max_total_bytes, 8 * GIB);
        assert!(limits.is_default());
        assert_eq!(
            serde_json::to_value(limits).unwrap(),
            serde_json::json!({"maxFileBytes": 4 * GIB, "maxTotalBytes": 8 * GIB})
        );
    }

    #[test]
    fn upload_limits_are_checked_as_a_pair() {
        assert!(UploadLimits::new(MIB, MIB).is_ok());
        assert!(UploadLimits::new(64 * GIB, 64 * GIB).is_ok());
        for (file, total) in [
            (MIB - 1, 8 * GIB),
            (0, 8 * GIB),
            (64 * GIB + 1, 64 * GIB + 1),
            (4 * GIB, 64 * GIB + 1),
            (4 * GIB, 2 * GIB),
        ] {
            let error = UploadLimits::new(file, total).unwrap_err();
            assert_eq!(error.code, "INVALID_ARGUMENT", "{file} {total}");
        }
        let below = UploadLimits::new(4 * GIB, 2 * GIB).unwrap_err();
        assert_eq!(below.details.unwrap()["reason"], "belowFile");
        let range = UploadLimits::new(10, 8 * GIB).unwrap_err();
        assert_eq!(range.details.as_ref().unwrap()["field"], "maxFileBytes");
        assert!(range.message.contains("1 MiB"), "{}", range.message);
        assert!(range.message.contains("64 GiB"), "{}", range.message);
    }

    #[test]
    fn upload_limits_merge_keeps_the_missing_field() {
        let current = UploadLimits::new(GIB, 2 * GIB).unwrap();
        assert_eq!(
            UploadLimits::merged(current, Some(500 * MIB), None).unwrap(),
            UploadLimits::new(500 * MIB, 2 * GIB).unwrap()
        );
        assert_eq!(
            UploadLimits::merged(current, None, Some(3 * GIB)).unwrap(),
            UploadLimits::new(GIB, 3 * GIB).unwrap()
        );
        // The merged pair is still checked.
        assert!(UploadLimits::merged(current, Some(3 * GIB), None).is_err());
    }

    #[test]
    fn upload_limit_env_is_whole_bytes_in_range() {
        assert_eq!(parse_upload_limit_env("1048576"), Some(MIB));
        assert_eq!(parse_upload_limit_env(" 5368709120 "), Some(5 * GIB));
        for bad in ["", "abc", "1.5", "-1", "1048575", "68719476737", "4GB"] {
            assert_eq!(parse_upload_limit_env(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn upload_limits_precedence_env_saved_default() {
        let saved = UploadLimits::new(GIB, 2 * GIB).unwrap();
        let none = resolve_upload_limits(None, None, None);
        assert_eq!(none.limits, UploadLimits::default());
        assert_eq!(
            (none.file_via, none.total_via),
            (DirVia::Default, DirVia::Default)
        );
        let config = resolve_upload_limits(None, Some(""), Some(saved));
        assert_eq!(config.limits, saved);
        assert_eq!(
            (config.file_via, config.total_via),
            (DirVia::Config, DirVia::Config)
        );
        let env = resolve_upload_limits(Some("104857600"), None, Some(saved));
        assert_eq!(env.limits, UploadLimits::new(100 * MIB, 2 * GIB).unwrap());
        assert_eq!((env.file_via, env.total_via), (DirVia::Env, DirVia::Config));
        assert!(env.ignored_env.is_empty());
        // An invalid variable is ignored and reported.
        let bad = resolve_upload_limits(Some("lots"), Some("10"), None);
        assert_eq!(bad.limits, UploadLimits::default());
        assert_eq!(
            bad.ignored_env,
            vec![ENV_UPLOAD_MAX_FILE_BYTES, ENV_UPLOAD_MAX_TOTAL_BYTES]
        );
        // A per-file override above the total raises the total.
        let raised = resolve_upload_limits(Some(&(16 * GIB).to_string()), None, None);
        assert_eq!(
            raised.limits,
            UploadLimits::new(16 * GIB, 16 * GIB).unwrap()
        );
        assert!(raised.total_raised);
    }

    #[test]
    fn sizes_read_as_binary_units() {
        assert_eq!(format_size(4 * GIB), "4 GiB");
        assert_eq!(format_size(250 * MIB), "250 MiB");
        assert_eq!(format_size(3 * GIB / 2), "1.5 GiB");
        assert_eq!(format_size(512 * 1024), "512 KiB");
        assert_eq!(format_size(12), "12 B");
    }

    #[test]
    fn too_large_errors_name_the_limit_and_how_to_change_it() {
        let limits = UploadLimits::new(10 * MIB, 20 * MIB).unwrap();
        let file = upload_file_too_large("big.bin", 11 * MIB, limits);
        assert_eq!(file.code, "UPLOAD_TOO_LARGE");
        assert!(file.message.contains("10 MiB"), "{}", file.message);
        assert!(file.message.contains("setUploadLimits"), "{}", file.message);
        let details = file.details.unwrap();
        assert_eq!(details["limit"], "maxFileBytes");
        assert_eq!(details["maxFileBytes"], 10 * MIB);
        let total = upload_total_too_large(21 * MIB, limits);
        assert!(total.message.contains("20 MiB"), "{}", total.message);
        assert_eq!(total.details.unwrap()["limit"], "maxTotalBytes");
    }
}
