//! `nautaz update <command>`: one JSON line on stdout, diagnostics on stderr.
//!
//! ```text
//! nautaz update keygen --out <prefix>                       # <prefix>.pub.json + <prefix>.key.json (0600)
//! nautaz update manifest --artifact F --version V --min-compatible V [--url U] [--platform P] [--notes T] [--out F]
//! nautaz update sign <manifest.json> --key <secret.json> [--out F]
//! nautaz update sign-release <latest.json> --key <secret.json> [--out F]     # spec 059
//! nautaz update verify-release <signed.json> [--pubkey K]                      # default: the keys inside
//! nautaz update verify <signed.json> <artifact> --pubkey K [--installed V] [--platform P]
//! nautaz update apply <signed.json> <artifact> --pubkey K --root DIR
//!                     [--health-cmd CMD | --no-health-check] [--health-timeout-secs N]
//! nautaz update rollback --root DIR
//! nautaz update status --root DIR
//! ```
//!
//! `--pubkey` takes a public key file or inline base64 and may be repeated (key rotation).
//! Exit codes: 0 success, 1 refused/failed/rolled back, 2 usage error.

use crate::artifact::{sha256_file, verify_artifact};
use crate::install::{self, ApplyOptions, ApplyOutcome, HealthCheck};
use crate::keys::{self, key_id};
use crate::manifest::{self, ArtifactRef, MANIFEST_SCHEMA, Manifest, PRODUCT};
use crate::policy::{UpdateDecision, check_update};
use crate::release;
use crate::trusted;
use crate::version::Version;
use crate::{Result, UpdateError, current_platform};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

const USAGE: &str = "usage: nautaz update keygen|manifest|sign|sign-release|verify|verify-release|apply|rollback|status ... (see docs/release-linux.md)";
const DEFAULT_HEALTH_TIMEOUT_SECS: u64 = 120;

/// Parsed `--flag value` options and positional arguments.
#[derive(Debug, Default, PartialEq, Eq)]
struct Args {
    positional: Vec<String>,
    options: BTreeMap<String, Vec<String>>,
    flags: Vec<String>,
}

const FLAGS: &[&str] = &["--no-health-check"];

fn parse_args(args: &[String]) -> std::result::Result<Args, String> {
    let mut parsed = Args::default();
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        if FLAGS.contains(&arg.as_str()) {
            parsed.flags.push(arg.clone());
            index += 1;
        } else if let Some(name) = arg.strip_prefix("--") {
            let (name, value) = match name.split_once('=') {
                Some((name, value)) => (name.to_string(), value.to_string()),
                None => {
                    let value = args
                        .get(index + 1)
                        .ok_or_else(|| format!("--{name} needs a value"))?;
                    index += 1;
                    (name.to_string(), value.clone())
                }
            };
            parsed
                .options
                .entry(format!("--{name}"))
                .or_default()
                .push(value);
            index += 1;
        } else {
            parsed.positional.push(arg.clone());
            index += 1;
        }
    }
    Ok(parsed)
}

impl Args {
    fn one(&self, name: &str) -> std::result::Result<Option<&str>, String> {
        match self.options.get(name).map(Vec::as_slice) {
            None => Ok(None),
            Some([value]) => Ok(Some(value)),
            Some(_) => Err(format!("{name} given more than once")),
        }
    }

    fn required(&self, name: &str) -> std::result::Result<&str, String> {
        self.one(name)?.ok_or_else(|| format!("{name} is required"))
    }

    fn all(&self, name: &str) -> &[String] {
        self.options.get(name).map(Vec::as_slice).unwrap_or(&[])
    }

    fn allow(&self, known: &[&str], positional: usize) -> std::result::Result<(), String> {
        if let Some(unknown) = self.options.keys().find(|k| !known.contains(&k.as_str())) {
            return Err(format!("unknown option {unknown}"));
        }
        if self.positional.len() != positional {
            return Err(format!(
                "expected {positional} positional argument(s), got {}",
                self.positional.len()
            ));
        }
        Ok(())
    }
}

enum Outcome {
    Ok(Value),
    /// Command ran but the result is a refusal (e.g. rolled back): exit 1 with the result.
    Refused(UpdateError, Value),
}

pub fn run(args: &[String]) -> i32 {
    let Some((command, rest)) = args.split_first() else {
        eprintln!("{USAGE}");
        return 2;
    };
    let parsed = match parse_args(rest) {
        Ok(parsed) => parsed,
        Err(message) => return usage(&message),
    };
    let result = match command.as_str() {
        "keygen" => keygen(&parsed),
        "manifest" => make_manifest(&parsed),
        "sign" => sign(&parsed),
        "verify" => verify(&parsed),
        "sign-release" => sign_release(&parsed),
        "verify-release" => verify_release(&parsed),
        "apply" => apply(&parsed),
        "rollback" => rollback(&parsed),
        "status" => status(&parsed),
        _ => return usage(&format!("unknown update command {command:?}")),
    };
    match result {
        Ok(Ok(Outcome::Ok(value))) => {
            println!("{}", json!({"ok": true, "result": value}));
            0
        }
        Ok(Ok(Outcome::Refused(error, value))) => {
            println!(
                "{}",
                json!({"ok": false, "error": {"code": error.code, "message": error.message}, "result": value})
            );
            1
        }
        Ok(Err(error)) => {
            println!(
                "{}",
                json!({"ok": false, "error": {"code": error.code, "message": error.message}})
            );
            1
        }
        Err(message) => usage(&message),
    }
}

fn usage(message: &str) -> i32 {
    eprintln!("{message}\n{USAGE}");
    2
}

type Step = std::result::Result<Result<Outcome>, String>;

fn keys_from(args: &Args) -> std::result::Result<Result<Vec<ed25519_dalek::VerifyingKey>>, String> {
    let specs = args.all("--pubkey");
    if specs.is_empty() {
        return Err("--pubkey is required".into());
    }
    Ok(specs.iter().map(|s| keys::load_public(s)).collect())
}

fn read(path: &Path, code: &'static str) -> Result<Vec<u8>> {
    std::fs::read(path).map_err(|e| UpdateError::new(code, format!("read {}: {e}", path.display())))
}

fn write_output(out: Option<&str>, bytes: &[u8]) -> Result<Option<String>> {
    match out {
        None => Ok(None),
        Some(path) => {
            std::fs::write(path, bytes)
                .map_err(|e| UpdateError::new("WRITE_FAILED", format!("write {path}: {e}")))?;
            Ok(Some(path.to_string()))
        }
    }
}

fn keygen(args: &Args) -> Step {
    args.allow(&["--out"], 0)?;
    let prefix = PathBuf::from(args.required("--out")?);
    Ok((|| {
        let key = keys::generate()?;
        let (public, secret) = keys::write_keypair(&prefix, &key)?;
        let public_file = keys::public_key_file(&key.verifying_key());
        Ok(Outcome::Ok(json!({
            "keyId": public_file.key_id,
            "publicKey": public_file.key,
            "publicKeyFile": public.display().to_string(),
            "secretKeyFile": secret.display().to_string(),
        })))
    })())
}

fn make_manifest(args: &Args) -> Step {
    args.allow(
        &[
            "--artifact",
            "--version",
            "--min-compatible",
            "--url",
            "--platform",
            "--notes",
            "--released-at",
            "--out",
        ],
        0,
    )?;
    let artifact = PathBuf::from(args.required("--artifact")?);
    let version = args.required("--version")?.to_string();
    let min = args.required("--min-compatible")?.to_string();
    let platform = args
        .one("--platform")?
        .map(str::to_string)
        .unwrap_or_else(current_platform);
    let url = args.one("--url")?.map(str::to_string);
    let notes = args.one("--notes")?.map(str::to_string);
    let released_at = args.one("--released-at")?.map(str::to_string);
    let out = args.one("--out")?.map(str::to_string);
    Ok((|| {
        let (sha256, size) = sha256_file(&artifact)?;
        let url = url.unwrap_or_else(|| {
            artifact
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        });
        let manifest = Manifest {
            schema: MANIFEST_SCHEMA.into(),
            product: PRODUCT.into(),
            version,
            platform,
            artifact: ArtifactRef { url, sha256, size },
            min_compatible_version: min,
            released_at,
            notes,
        };
        manifest.validate()?;
        let mut bytes = serde_json::to_vec_pretty(&manifest).expect("manifest serializes");
        bytes.push(b'\n');
        let written = write_output(out.as_deref(), &bytes)?;
        Ok(Outcome::Ok(json!({"manifest": manifest, "out": written})))
    })())
}

fn sign(args: &Args) -> Step {
    args.allow(&["--key", "--out"], 1)?;
    let manifest_path = PathBuf::from(&args.positional[0]);
    let key_path = PathBuf::from(args.required("--key")?);
    let out = args.one("--out")?.map(str::to_string);
    Ok((|| {
        let key = keys::load_secret(&key_path)?;
        let bytes = read(&manifest_path, "MANIFEST_INVALID")?;
        let signed = manifest::sign(&bytes, &key)?;
        let mut envelope = serde_json::to_vec_pretty(&signed).expect("envelope serializes");
        envelope.push(b'\n');
        let written = write_output(out.as_deref(), &envelope)?;
        Ok(Outcome::Ok(
            json!({"keyId": signed.key_id, "out": written, "envelope": signed}),
        ))
    })())
}

/// Spec 059 (A11): `latest.json`, for the release job.
fn sign_release(args: &Args) -> Step {
    args.allow(&["--key", "--out"], 1)?;
    let path = PathBuf::from(&args.positional[0]);
    let key_path = PathBuf::from(args.required("--key")?);
    let out = args.one("--out")?.map(str::to_string);
    Ok((|| {
        let key = keys::load_secret(&key_path)?;
        let signed = release::sign(&read(&path, "RELEASE_INVALID")?, &key)?;
        let mut envelope = serde_json::to_vec_pretty(&signed).expect("envelope serializes");
        envelope.push(b'\n');
        let written = write_output(out.as_deref(), &envelope)?;
        Ok(Outcome::Ok(
            json!({"keyId": signed.key_id, "out": written, "envelope": signed}),
        ))
    })())
}

fn verify_release(args: &Args) -> Step {
    args.allow(&["--pubkey"], 1)?;
    let path = PathBuf::from(&args.positional[0]);
    let keys = if args.all("--pubkey").is_empty() {
        Ok(trusted::release_keys())
    } else {
        keys_from(args)?
    };
    Ok((|| {
        let verified = release::verify(&read(&path, "RELEASE_INVALID")?, &keys?)?;
        Ok(Outcome::Ok(json!({
            "verified": true,
            "keyId": verified.key_id,
            "release": verified.release,
        })))
    })())
}

fn verify(args: &Args) -> Step {
    args.allow(&["--pubkey", "--installed", "--platform"], 2)?;
    let envelope_path = PathBuf::from(&args.positional[0]);
    let artifact_path = PathBuf::from(&args.positional[1]);
    let keys = keys_from(args)?;
    let installed = args.one("--installed")?.map(str::to_string);
    let platform = args
        .one("--platform")?
        .map(str::to_string)
        .unwrap_or_else(current_platform);
    Ok((|| {
        let keys = keys?;
        let manifest = manifest::verify(&read(&envelope_path, "ENVELOPE_INVALID")?, &keys)?;
        verify_artifact(&artifact_path, &manifest.artifact)?;
        let installed = installed.as_deref().map(Version::parse).transpose()?;
        let decision = check_update(&manifest, installed.as_ref(), &platform)?;
        let key = keys
            .iter()
            .map(key_id)
            .find(|id| envelope_key_id(&envelope_path).as_deref() == Some(id.as_str()));
        Ok(Outcome::Ok(json!({
            "verified": true,
            "keyId": key,
            "version": manifest.version,
            "platform": manifest.platform,
            "minCompatibleVersion": manifest.min_compatible_version,
            "artifact": {"sha256": manifest.artifact.sha256, "size": manifest.artifact.size, "url": manifest.artifact.url},
            "decision": match decision { UpdateDecision::Install => "install", UpdateDecision::UpToDate => "upToDate" },
        })))
    })())
}

fn envelope_key_id(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    let value: Value = serde_json::from_slice(&bytes).ok()?;
    value.get("keyId")?.as_str().map(str::to_string)
}

fn apply(args: &Args) -> Step {
    args.allow(
        &[
            "--pubkey",
            "--root",
            "--health-cmd",
            "--health-timeout-secs",
        ],
        2,
    )?;
    let keys = keys_from(args)?;
    let root = PathBuf::from(args.required("--root")?);
    let skip = args.flags.iter().any(|f| f == "--no-health-check");
    let health = match (args.one("--health-cmd")?, skip) {
        (Some(_), true) => {
            return Err("--health-cmd and --no-health-check exclude each other".into());
        }
        (Some(command), false) => HealthCheck::Command(command.to_string()),
        (None, true) => HealthCheck::Skip,
        (None, false) => HealthCheck::Bundled,
    };
    let timeout = match args.one("--health-timeout-secs")? {
        None => DEFAULT_HEALTH_TIMEOUT_SECS,
        Some(text) => text
            .parse::<u64>()
            .ok()
            .filter(|n| *n > 0)
            .ok_or_else(|| "--health-timeout-secs must be a positive integer".to_string())?,
    };
    let envelope = PathBuf::from(&args.positional[0]);
    let artifact = PathBuf::from(&args.positional[1]);
    Ok((|| {
        let options = ApplyOptions {
            root,
            envelope,
            artifact,
            keys: keys?,
            platform: current_platform(),
            health,
            health_timeout: Duration::from_secs(timeout),
        };
        let report = install::apply(&options)?;
        let value = serde_json::to_value(&report).expect("report serializes");
        if report.outcome == ApplyOutcome::RolledBack {
            let reason = report.reason.clone().unwrap_or_default();
            return Ok(Outcome::Refused(
                UpdateError::new("UPDATE_ROLLED_BACK", reason),
                value,
            ));
        }
        Ok(Outcome::Ok(value))
    })())
}

fn rollback(args: &Args) -> Step {
    args.allow(&["--root"], 0)?;
    let root = PathBuf::from(args.required("--root")?);
    Ok(install::rollback(&root).map(|r| Outcome::Ok(serde_json::to_value(r).expect("serializes"))))
}

fn status(args: &Args) -> Step {
    args.allow(&["--root"], 0)?;
    let root = PathBuf::from(args.required("--root")?);
    Ok(install::status(&root).map(|r| Outcome::Ok(serde_json::to_value(r).expect("serializes"))))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn f46_cli_parses_options_flags_and_repeated_keys() {
        let args = parse_args(&strings(&[
            "s.json",
            "a.tgz",
            "--pubkey",
            "k1",
            "--pubkey=k2",
            "--root",
            "/r",
            "--no-health-check",
        ]))
        .unwrap();
        assert_eq!(args.positional, vec!["s.json", "a.tgz"]);
        assert_eq!(args.all("--pubkey"), ["k1", "k2"]);
        assert_eq!(args.one("--root").unwrap(), Some("/r"));
        assert!(args.one("--pubkey").is_err());
        assert_eq!(args.flags, vec!["--no-health-check"]);
        assert!(args.allow(&["--pubkey", "--root"], 2).is_ok());
        assert!(args.allow(&["--pubkey"], 2).is_err());
        assert!(args.allow(&["--pubkey", "--root"], 1).is_err());
        assert!(parse_args(&strings(&["--root"])).is_err());
    }

    #[test]
    fn f46_cli_usage_errors_exit_2_without_touching_anything() {
        assert_eq!(run(&[]), 2);
        assert_eq!(run(&strings(&["frobnicate"])), 2);
        assert_eq!(run(&strings(&["verify", "only-one"])), 2);
        assert_eq!(run(&strings(&["verify", "a", "b"])), 2, "missing --pubkey");
        assert_eq!(
            run(&strings(&[
                "apply",
                "a",
                "b",
                "--pubkey",
                "k",
                "--root",
                "/nonexistent",
                "--health-cmd",
                "true",
                "--no-health-check"
            ])),
            2
        );
    }
}
