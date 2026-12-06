//! F47: `nautaz artifacts usage|prune`, the opt-in retention command.
//!
//! It works on the directory alone (no daemon, no CEF, no display):
//! `nautaz artifacts prune --max-age-hours 24 --max-bytes 1073741824 [--dir D] [--dry-run]`;
//! `--category har` (spec 032) limits the command to one category.
//! Nothing is ever pruned automatically.

use nautaz_protocol::CommandError;
use nautaz_runtime::retention::{
    Category, IN_USE_GUARD, Layout, RetentionPolicy, Usage, apply_prune, plan_prune, scan_layout,
};
use serde_json::json;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use crate::client::invalid;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArtifactsAction {
    Usage,
    Prune,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtifactsOptions {
    pub action: ArtifactsAction,
    pub dir: Option<PathBuf>,
    pub max_age: Option<Duration>,
    pub max_bytes: Option<u64>,
    pub dry_run: bool,
    /// Spec 032: only this category (`--category har`).
    pub category: Option<Category>,
}

/// Parse `artifacts <usage|prune> [options]` (arguments after `artifacts`).
pub fn parse(args: &[String]) -> Result<ArtifactsOptions, CommandError> {
    let action = match args.first().map(String::as_str) {
        Some("usage") => ArtifactsAction::Usage,
        Some("prune") => ArtifactsAction::Prune,
        _ => return Err(invalid("artifacts requires `usage` or `prune`")),
    };
    let mut options = ArtifactsOptions {
        action,
        dir: None,
        max_age: None,
        max_bytes: None,
        dry_run: false,
        category: None,
    };
    let mut index = 1;
    while index < args.len() {
        let arg = &args[index];
        if arg == "--dry-run" {
            options.dry_run = true;
            index += 1;
            continue;
        }
        let (name, value) = match arg.split_once('=') {
            Some((name, value)) => {
                index += 1;
                (name, value.to_string())
            }
            None => {
                let value = args
                    .get(index + 1)
                    .ok_or_else(|| invalid(format!("{arg} requires a value")))?;
                index += 2;
                (arg.as_str(), value.clone())
            }
        };
        let number = |value: &str| {
            value
                .parse::<u64>()
                .map_err(|_| invalid(format!("{name} requires a non-negative integer")))
        };
        match name {
            "--dir" => options.dir = Some(PathBuf::from(value)),
            "--max-age-hours" => {
                options.max_age = Some(Duration::from_secs(number(&value)?.saturating_mul(3600)))
            }
            "--max-age-secs" => options.max_age = Some(Duration::from_secs(number(&value)?)),
            "--max-bytes" => options.max_bytes = Some(number(&value)?),
            "--category" => {
                options.category = Some(Category::parse(&value).ok_or_else(|| {
                    invalid(format!(
                        "--category must be one of {}",
                        Category::ALL.map(Category::as_str).join(", ")
                    ))
                })?)
            }
            _ => return Err(invalid(format!("unknown artifacts option {arg:?}"))),
        }
    }
    if options.action == ArtifactsAction::Prune
        && options.max_age.is_none()
        && options.max_bytes.is_none()
    {
        return Err(invalid(
            "artifacts prune requires --max-age-hours, --max-age-secs or --max-bytes",
        ));
    }
    Ok(options)
}

/// Run the command; prints one JSON line and returns the exit code.
pub fn run(options: &ArtifactsOptions) -> i32 {
    // `--dir D`: the preconfigured layout under D. Otherwise spec 019's effective folders
    // (env, saved setting, artifacts base), where only Nautaz names are units in a folder
    // the user chose.
    let (dir, mut layout) = match &options.dir {
        Some(dir) => (dir.clone(), Layout::under(dir)),
        None => {
            let layout = nautaz_runtime::artifact_dirs::layout();
            (nautaz_runtime::retention::artifacts_dir(), layout)
        }
    };
    if let Some(category) = options.category {
        layout.dirs.retain(|(c, _, _)| *c == category);
    }
    let scan = |layout: &Layout| scan_layout(layout);
    let units = scan(&layout);
    let before = Usage::of(&units);
    if options.action == ArtifactsAction::Usage {
        println!(
            "{}",
            json!({"ok": true, "dir": dir, "dirs": dirs_json(&layout), "neverPruned": layout.protected, "units": units.len(), "usage": before.to_json()})
        );
        return 0;
    }
    let policy = RetentionPolicy {
        max_age: options.max_age,
        max_bytes: options.max_bytes,
        in_use_guard: IN_USE_GUARD,
    };
    let plan = plan_prune(units, SystemTime::now(), &policy);
    let failures = if options.dry_run {
        Vec::new()
    } else {
        apply_prune(&plan)
    };
    let after = Usage::of(&scan(&layout));
    let deleted: Vec<_> = plan
        .delete
        .iter()
        .map(|unit| json!({"category": unit.category.as_str(), "paths": unit.paths, "bytes": unit.bytes}))
        .collect();
    println!(
        "{}",
        json!({
            "ok": failures.is_empty(),
            "dir": dir,
            "dirs": dirs_json(&layout),
            "neverPruned": layout.protected,
            "dryRun": options.dry_run,
            "deleted": deleted,
            "freedBytes": plan.freed_bytes(),
            "protectedInUse": plan.protected,
            "before": before.to_json(),
            "after": after.to_json(),
            "failures": failures.iter().map(|(path, error)| json!({"path": path, "error": error})).collect::<Vec<_>>(),
        })
    );
    if failures.is_empty() { 0 } else { 1 }
}

/// Folders scanned, per category.
fn dirs_json(layout: &Layout) -> serde_json::Value {
    layout
        .dirs
        .iter()
        .map(|(category, dir, strict)| {
            (
                category.as_str().to_string(),
                json!({"path": dir, "nautazNamesOnly": strict}),
            )
        })
        .collect::<serde_json::Map<_, _>>()
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    #[test]
    fn f47_artifacts_prune_requires_an_explicit_limit() {
        assert_eq!(
            parse(&args(&["prune"])).unwrap_err().code,
            "INVALID_ARGUMENT"
        );
        assert_eq!(parse(&args(&[])).unwrap_err().code, "INVALID_ARGUMENT");
        let usage = parse(&args(&["usage", "--dir", "/tmp/a"])).unwrap();
        assert_eq!(usage.action, ArtifactsAction::Usage);
        assert_eq!(usage.dir, Some(PathBuf::from("/tmp/a")));
        let prune = parse(&args(&[
            "prune",
            "--max-age-hours=2",
            "--max-bytes",
            "10",
            "--dry-run",
        ]))
        .unwrap();
        assert_eq!(prune.max_age, Some(Duration::from_secs(7200)));
        assert_eq!(prune.max_bytes, Some(10));
        assert!(prune.dry_run);
        assert_eq!(
            parse(&args(&["prune", "--max-bytes", "-5"]))
                .unwrap_err()
                .code,
            "INVALID_ARGUMENT"
        );
        assert_eq!(
            parse(&args(&["prune", "--bogus", "1"])).unwrap_err().code,
            "INVALID_ARGUMENT"
        );
    }
}
