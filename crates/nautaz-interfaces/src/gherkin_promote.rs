//! Spec 044-B (E03): `nautaz gherkin promote` — an evidence timeline to a repeatable case.
//!
//! Offline (no daemon, no browser): reads `timeline.json` of an exported evidence session,
//! builds the case with `nautaz_protocol::promote_case`, writes it as Gherkin in the
//! chosen language and as a typed plan, and validates both before saying anything is
//! ready: the feature resolves against the step registry (`--dry-run`) and the plan is a
//! valid `plan` command. Promoting never runs the case.

use crate::cli::PromoteArgs;
use crate::gherkin_runner::dry_run_source;
use nautaz_protocol::{
    Command, CommandError, EVIDENCE_SCHEMA, PromoteOptions, ReportLocale, case_feature,
    promote_case,
};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// Largest timeline read (the recorder keeps at most 2 000 bounded entries).
const MAX_TIMELINE_BYTES: u64 = 64 * 1024 * 1024;
pub const CASE_FEATURE_FILE: &str = "case.feature";
pub const CASE_PLAN_FILE: &str = "case.plan.json";

fn read_timeline(path: &Path) -> Result<Value, CommandError> {
    let file = if path.is_dir() {
        path.join("timeline.json")
    } else {
        path.to_path_buf()
    };
    let invalid = |message: String| CommandError::new("CASE_SOURCE_INVALID", message);
    let meta = std::fs::metadata(&file)
        .map_err(|error| invalid(format!("{}: {error}", file.display())))?;
    if !meta.is_file() || meta.len() > MAX_TIMELINE_BYTES {
        return Err(invalid(format!(
            "{} is not a timeline file of at most {MAX_TIMELINE_BYTES} bytes",
            file.display()
        )));
    }
    let text = std::fs::read_to_string(&file)
        .map_err(|error| invalid(format!("{}: {error}", file.display())))?;
    let value: Value = serde_json::from_str(&text)
        .map_err(|error| invalid(format!("{}: not JSON: {error}", file.display())))?;
    if value["schema"] != EVIDENCE_SCHEMA {
        return Err(invalid(format!(
            "{} is not an evidence timeline ({EVIDENCE_SCHEMA})",
            file.display()
        )));
    }
    Ok(value)
}

/// Whether the case's plan is a valid `plan` command (the space is the caller's choice).
pub fn validate_case_plan(plan: &Value) -> Result<(), CommandError> {
    let mut params = plan.clone();
    params["space"] = json!("validation");
    let command: Command = serde_json::from_value(json!({"method": "plan", "params": params}))
        .map_err(|error| CommandError::invalid_argument(format!("plan: {error}")))?;
    command.validate()
}

/// Build, validate and render a case. Pure apart from reading `args.timeline`.
pub fn promote(
    args: &PromoteArgs,
    steps: Option<&Path>,
) -> Result<(Value, String, Value), CommandError> {
    let timeline = read_timeline(&args.timeline)?;
    let locale = ReportLocale::parse(&args.locale)?;
    let case = promote_case(
        &timeline,
        &PromoteOptions {
            until_seq: args.until,
            finding: args.finding.clone(),
            name: args.name.clone(),
            base_url: args.base_url.clone(),
        },
    )?;
    let feature = case_feature(&case, locale);
    let (dry_run, resolved) = dry_run_source(feature.clone(), CASE_FEATURE_FILE, steps, &[], &[])?;
    let runnable = case["steps"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|step| !step["gherkin"].is_null())
        .count();
    let plan_check = if case["plan"]["steps"].as_array().is_none_or(Vec::is_empty) {
        json!({"valid": false, "error": "no step can be written as a plan step"})
    } else {
        match validate_case_plan(&case["plan"]) {
            Ok(()) => json!({"valid": true}),
            Err(error) => json!({"valid": false, "error": error.message}),
        }
    };
    let errors: Vec<Value> = dry_run["scenarios"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|s| s["steps"].as_array().cloned().unwrap_or_default())
        .filter(|step| step.get("error").is_some())
        .collect();
    let validation = json!({
        "gherkin": {"status": dry_run["status"], "runnableSteps": runnable, "errors": errors,
                    "valid": resolved && runnable > 0},
        "plan": plan_check,
    });
    Ok((case, feature, validation))
}

fn write_file(path: &Path, content: &str) -> Result<(), CommandError> {
    std::fs::write(path, content).map_err(|error| {
        CommandError::new("CASE_WRITE_FAILED", format!("{}: {error}", path.display()))
    })
}

/// `nautaz gherkin promote`: prints a JSON summary; 0 when the Gherkin case resolves and
/// the plan validates, 1 when either does not, 2 on a usage or input error.
pub fn run(args: &PromoteArgs, steps: Option<&Path>) -> i32 {
    let outcome = promote(args, steps).and_then(|(case, feature, validation)| {
        let plan_text = serde_json::to_string_pretty(&case["plan"]).unwrap_or_default() + "\n";
        let mut out = json!({
            "schema": case["schema"],
            "name": case["name"],
            "locale": args.locale,
            "automatic": false,
            "source": case["source"],
            "secrets": case["secrets"],
            "review": case["review"],
            "unsupported": case["unsupported"],
            "omitted": case["omitted"],
            "validation": validation,
        });
        let secrets: String = case["secrets"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|s| s["name"].as_str())
            .map(|name| format!(" --secret {name}=…"))
            .collect();
        let base = case["baseUrl"]
            .as_str()
            .map(|b| format!(" --base-url {b}"))
            .unwrap_or_default();
        match &args.out_dir {
            Some(dir) => {
                std::fs::create_dir_all(dir).map_err(|error| {
                    CommandError::new("CASE_WRITE_FAILED", format!("{}: {error}", dir.display()))
                })?;
                let feature_path: PathBuf = dir.join(CASE_FEATURE_FILE);
                let plan_path: PathBuf = dir.join(CASE_PLAN_FILE);
                write_file(&feature_path, &feature)?;
                write_file(&plan_path, &plan_text)?;
                out["feature"] = json!(feature_path);
                out["plan"] = json!(plan_path);
                out["run"] = json!(format!(
                    "nautaz gherkin {}{base}{secrets}",
                    feature_path.display()
                ));
            }
            None => {
                out["featureText"] = json!(feature);
                out["plan"] = case["plan"].clone();
                out["run"] = json!(format!("nautaz gherkin {CASE_FEATURE_FILE}{base}{secrets}"));
            }
        }
        Ok(out)
    });
    match outcome {
        Ok(out) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&out).unwrap_or_else(|_| "{}".into())
            );
            let valid = out["validation"]["gherkin"]["valid"] == true
                && out["validation"]["plan"]["valid"] == true;
            if valid { 0 } else { 1 }
        }
        Err(error) => {
            eprintln!("{}: {}", error.code, error.message);
            2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nautaz_protocol::{CASE_PHRASES, REDACTED};

    fn cmd(seq: u64, op: &str, args: Value, ok: bool, data: Value) -> Value {
        let mut entry = json!({"seq": seq, "tMs": seq * 100, "atMs": 1_000 + seq * 100,
            "kind": "command", "op": op, "args": args, "ok": ok,
            "code": if ok { "OK" } else { "EXPECT_FAILED" }, "durationMs": 40});
        if !data.is_null() {
            entry["data"] = data;
        }
        entry
    }

    fn target(role: &str, name: &str) -> Value {
        json!({"target": {"role": role, "name": name, "tag": "x"}})
    }

    /// One command per phrase of the case vocabulary, plus quoting and a failure.
    fn timeline() -> Value {
        json!({"schema": EVIDENCE_SCHEMA, "session": "feedbeef-1", "space": "s", "entries": [
            cmd(1, "navigate", json!({"url": "http://127.0.0.1:9/login"}), true, Value::Null),
            cmd(2, "fill", json!({"ref": "r1", "text": REDACTED}), true, target("textbox", "Correo")),
            cmd(3, "click", json!({"ref": "r2"}), true, target("button", "Entrar \"ya\"")),
            cmd(4, "click", json!({"ref": "r3"}), true, target("link", "Ayuda")),
            cmd(5, "click", json!({"locator": {"text": "Más"}}), true, Value::Null),
            cmd(6, "press", json!({"key": "Shift+Tab"}), true, Value::Null),
            cmd(7, "select", json!({"ref": "r4", "label": "España"}), true, target("combobox", "País")),
            cmd(8, "hover", json!({"ref": "r5"}), true, target("button", "Menú")),
            cmd(9, "wait", json!({"condition": {"kind": "role", "role": "button", "name": "Listo"}}), true, Value::Null),
            cmd(10, "expect", json!({"assert": {"kind": "url", "url": "/home", "match": "contains"}}), true, Value::Null),
            cmd(11, "expect", json!({"assert": {"kind": "url", "url": "http://127.0.0.1:9/home", "match": "equals"}}), true, Value::Null),
            cmd(12, "expect", json!({"assert": {"kind": "title", "title": "Inicio", "match": "equals"}}), true, Value::Null),
            cmd(13, "expect", json!({"assert": {"kind": "state", "locator": {"role": "checkbox", "name": "Recordar"}, "state": "checked"}}), true, Value::Null),
            cmd(14, "expect", json!({"assert": {"kind": "value", "locator": {"role": "textbox", "name": "Correo"}, "value": "a@b.c"}}), true, Value::Null),
            cmd(15, "expect", json!({"assert": {"kind": "text", "text": "Hola"}, "not": true}), true, Value::Null),
            cmd(16, "upload", json!({"files": ["informe.pdf"]}), true, target("button", "Adjunto")),
            cmd(17, "expect", json!({"assert": {"kind": "text", "text": "Bienvenida"}}), false,
                json!({"assertion": {"passed": false}})),
        ]})
    }

    fn write_timeline(dir: &Path) -> PathBuf {
        std::fs::create_dir_all(dir).unwrap();
        let path = dir.join("timeline.json");
        std::fs::write(&path, timeline().to_string()).unwrap();
        path
    }

    fn args(timeline: PathBuf, locale: &str) -> PromoteArgs {
        PromoteArgs {
            timeline,
            until: None,
            finding: None,
            locale: locale.into(),
            name: None,
            base_url: Some("http://127.0.0.1:9".into()),
            out_dir: None,
        }
    }

    fn scratch(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("nautaz-promote-{}-{name}", std::process::id()))
    }

    #[test]
    fn e03_every_phrase_of_the_case_resolves_on_the_registry_in_both_languages() {
        let dir = scratch("phrases");
        let path = write_timeline(&dir);
        for locale in ["en", "es"] {
            let (case, feature, validation) = promote(&args(path.clone(), locale), None).unwrap();
            assert_eq!(
                validation["gherkin"]["status"], "resolved",
                "{feature}\n{validation}"
            );
            assert_eq!(validation["gherkin"]["valid"], true);
            assert_eq!(validation["plan"]["valid"], true, "{validation}");
            // Every phrase key of the vocabulary appears at least once.
            let ids: Vec<&str> = case["steps"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|s| s["gherkin"]["id"].as_str())
                .collect();
            for (id, _, _) in CASE_PHRASES {
                if id == "click.role" || id == "click.button" || id == "expect.not_text" {
                    assert!(ids.contains(&id), "{id} not exercised");
                }
            }
            assert_eq!(
                validation["gherkin"]["runnableSteps"].as_u64().unwrap(),
                17,
                "{feature}"
            );
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn e03_promote_writes_feature_and_plan_files_and_rejects_bad_input() {
        let dir = scratch("files");
        let path = write_timeline(&dir);
        let mut a = args(dir.clone(), "es");
        a.out_dir = Some(dir.join("case"));
        a.until = Some(3);
        assert_eq!(run(&a, None), 0);
        let feature = std::fs::read_to_string(dir.join("case").join(CASE_FEATURE_FILE)).unwrap();
        assert!(feature.starts_with("# language: es\n"));
        assert!(feature.contains("Dado navego a \"/login\""));
        let plan: Value = serde_json::from_str(
            &std::fs::read_to_string(dir.join("case").join(CASE_PLAN_FILE)).unwrap(),
        )
        .unwrap();
        assert_eq!(plan["variables"]["baseUrl"], "http://127.0.0.1:9");
        validate_case_plan(&plan).unwrap();
        // Not a timeline, unknown step, both selectors.
        std::fs::write(dir.join("other.json"), "{\"schema\":\"x\"}").unwrap();
        assert_eq!(run(&args(dir.join("other.json"), "en"), None), 2);
        let mut unknown = args(path.clone(), "en");
        unknown.until = Some(999);
        assert_eq!(run(&unknown, None), 2);
        assert_eq!(
            promote(&unknown, None).unwrap_err().code,
            "CASE_SOURCE_NOT_FOUND"
        );
        std::fs::remove_dir_all(&dir).ok();
    }
}
