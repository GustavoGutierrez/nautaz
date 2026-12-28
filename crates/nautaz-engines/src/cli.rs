//! `nautaz engines <command>`: one JSON line on stdout, progress on stderr. Needs no daemon,
//! browser, display or session bus. This crate never uses the network: the download of
//! `install <engine>` belongs to the root crate, which then installs those files.
//!
//! ```text
//! nautaz engines list
//! nautaz engines install --from <engine.signed.json> [--pubkey K] [--yes]
//! nautaz engines install <engine>... [--yes]                               # downloads them (spec 059)
//! nautaz engines rollback <engine> [--yes]
//! nautaz engines verify [engine] [--build ID] [--pubkey K]
//! nautaz engines remove <engine> [--build ID] [--yes]
//! nautaz engines default [<engine> | --unset] [--mode headless|desktop]
//! nautaz engines path [engine]
//! nautaz engines sign <descriptor.json> --key <secret.json> --out F      # maintainers
//! ```
//!
//! The signed descriptor names the archives of the runtime and the adapter; they are looked
//! for next to it, and only those of the parts not installed yet are needed. Without `--pubkey` it
//! has to be signed by a release key of Nautaz; other keys are those of `nautaz update keygen`.
//! Exit codes: 0 success, 1 refused or failed, 2 usage error.

use crate::descriptor::{self, DESCRIPTOR_FILE, ENVELOPE_FILE, Role};
use crate::files;
use crate::install::{self, Environment, HealthTarget, InstallReport, Package, Phase};
use crate::preferences::{self, Preferences};
use crate::select::{BuildState, Source, choose};
use crate::store::{self, Store, default_root};
use crate::{EngineError, Host, Mode, Result};
use ed25519_dalek::VerifyingKey;
use nautaz_protocol::{ENGINE_NOT_INSTALLED, EngineName};
use nautaz_update::keys;
use nautaz_update::trusted::release_keys;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::{IsTerminal, Write};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

const USAGE: &str = "usage: nautaz engines list
       nautaz engines install <chromium|firefox>... [--yes]
       nautaz engines install --from <engine.signed.json> [--pubkey <key>] [--yes]
       nautaz engines rollback <engine> [--yes]
       nautaz engines verify [engine] [--build <id>] [--pubkey <key>]
       nautaz engines remove <engine> [--build <id>] [--yes]
       nautaz engines default [<engine> | --unset] [--mode headless|desktop]
       nautaz engines path [engine]";
const FLAGS: [&str; 2] = ["--yes", "--unset"];

/// Everything the commands take from outside.
pub struct Context<'a> {
    pub host: Host,
    pub get: &'a dyn Fn(&str) -> Option<String>,
    pub health: &'a dyn Fn(&HealthTarget) -> Result<()>,
    /// Asks a yes/no question; `None` when there is nobody to ask.
    pub confirm: &'a mut dyn FnMut(&str) -> Option<bool>,
    pub progress: &'a mut dyn FnMut(Phase, &str),
    pub now: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Failure {
    Usage(String),
    Error(EngineError),
}

impl From<EngineError> for Failure {
    fn from(error: EngineError) -> Self {
        Self::Error(error)
    }
}

type Outcome = std::result::Result<Value, Failure>;

/// Runs against the process environment and prints the result.
pub fn run(
    args: &[String],
    nautaz_version: &str,
    health: &dyn Fn(&HealthTarget) -> Result<()>,
) -> i32 {
    let result = execute(
        args,
        &mut Context {
            host: Host::current(nautaz_version),
            get: &|name| std::env::var(name).ok(),
            health,
            confirm: &mut ask,
            progress: &mut |_, line| eprintln!("{line}"),
            now: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |elapsed| elapsed.as_secs()),
        },
    );
    match result {
        Ok(value) => {
            println!("{}", json!({"ok": true, "result": value}));
            0
        }
        Err(Failure::Error(error)) => {
            println!(
                "{}",
                json!({"ok": false, "error": {"code": error.code, "message": error.message}})
            );
            1
        }
        Err(Failure::Usage(message)) => {
            eprintln!("{message}\n{USAGE}");
            2
        }
    }
}

/// Asks the person at the terminal; `None` when there is none.
pub fn ask(question: &str) -> Option<bool> {
    let stdin = std::io::stdin();
    if !stdin.is_terminal() {
        return None;
    }
    eprint!("{question} [y/N] ");
    let _ = std::io::stderr().flush();
    let mut answer = String::new();
    stdin.read_line(&mut answer).ok()?;
    Some(matches!(
        answer.trim().to_lowercase().as_str(),
        "y" | "yes" | "s" | "sí" | "si"
    ))
}

pub fn execute(args: &[String], context: &mut Context<'_>) -> Outcome {
    let Some((command, rest)) = args.split_first() else {
        return usage("engines needs a command");
    };
    supported(&context.host)?;
    let args = Args::parse(rest).map_err(Failure::Usage)?;
    match command.as_str() {
        "list" => {
            args.allow(&[], 0)?;
            list(context)
        }
        "install" => {
            args.allow(&["--from", "--pubkey", "--yes"], 0)?;
            not_root(command)?;
            install_package(&args, context)
        }
        "rollback" => {
            args.allow(&["--yes"], 1)?;
            not_root(command)?;
            rollback(&args, context)
        }
        "verify" => {
            args.allow(&["--build", "--pubkey"], 1)?;
            verify(&args, context)
        }
        "remove" => {
            args.allow(&["--build", "--yes"], 1)?;
            remove(&args, context)
        }
        "default" => {
            args.allow(&["--mode", "--unset"], 1)?;
            default(&args, context)
        }
        "path" => {
            args.allow(&[], 1)?;
            path(&args, context)
        }
        "sign" => {
            args.allow(&["--key", "--out"], 1)?;
            sign(&args)
        }
        _ => usage(format!("unknown engines command {command:?}")),
    }
}

/// `install <engine>... [--yes]`: the engines to download, each once, and the consent.
pub fn published(args: &[String]) -> Option<(Vec<EngineName>, bool)> {
    let (command, rest) = args.split_first()?;
    let args = Args::parse(rest).ok()?;
    args.allow(&["--yes"], usize::MAX).ok()?;
    if command != "install" || args.positional.is_empty() {
        return None;
    }
    let mut engines = Vec::new();
    for name in &args.positional {
        let engine = EngineName::parse(name)?;
        if !engines.contains(&engine) {
            engines.push(engine);
        }
    }
    Some((engines, args.has("--yes")))
}

/// An engine belongs to the user that runs it: installed with `sudo` nobody would find it, and
/// its test would run a browser as root.
pub fn not_root(command: &str) -> Result<()> {
    // SAFETY: plain syscall without arguments.
    if unsafe { libc::geteuid() } != 0 {
        return Ok(());
    }
    Err(EngineError::new(
        "ENGINE_AS_ITS_USER",
        format!(
            "engines are installed for each user and never run as root; repeat `nautaz engines {command}` as that user, without sudo"
        ),
    ))
}

fn supported(host: &Host) -> Result<()> {
    if host.platform == "linux-x86_64" {
        return Ok(());
    }
    Err(EngineError::new(
        "ENGINE_PLATFORM_UNSUPPORTED",
        format!(
            "there are no separate engine packages for {}",
            host.platform
        ),
    ))
}

fn usage<T>(message: impl Into<String>) -> std::result::Result<T, Failure> {
    Err(Failure::Usage(message.into()))
}

#[derive(Default)]
struct Args {
    positional: Vec<String>,
    options: BTreeMap<String, Vec<String>>,
}

impl Args {
    fn parse(args: &[String]) -> std::result::Result<Self, String> {
        let mut parsed = Self::default();
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            if !arg.starts_with("--") {
                parsed.positional.push(arg.clone());
                continue;
            }
            let (name, value) = match arg.split_once('=') {
                _ if FLAGS.contains(&arg.as_str()) => (arg.as_str(), String::new()),
                Some((name, value)) => (name, value.to_string()),
                None => {
                    let value = args.next().ok_or_else(|| format!("{arg} needs a value"))?;
                    (arg.as_str(), value.clone())
                }
            };
            parsed.options.entry(name.into()).or_default().push(value);
        }
        Ok(parsed)
    }

    fn allow(&self, known: &[&str], positional: usize) -> std::result::Result<(), Failure> {
        if let Some(name) = self
            .options
            .keys()
            .find(|name| !known.contains(&name.as_str()))
        {
            return usage(format!("unknown option {name}"));
        }
        if let Some(extra) = self.positional.get(positional) {
            return usage(format!("unexpected argument {extra:?}"));
        }
        Ok(())
    }

    fn has(&self, name: &str) -> bool {
        self.options.contains_key(name)
    }

    fn one(&self, name: &str) -> std::result::Result<Option<&str>, Failure> {
        match self.options.get(name).map(Vec::as_slice) {
            None => Ok(None),
            Some([value]) => Ok(Some(value)),
            Some(_) => usage(format!("{name} given more than once")),
        }
    }

    fn required(&self, name: &str) -> std::result::Result<&str, Failure> {
        match self.one(name)? {
            Some(value) => Ok(value),
            None => usage(format!("{name} is required")),
        }
    }

    fn engine(&self) -> std::result::Result<Option<EngineName>, Failure> {
        let Some(name) = self.positional.first() else {
            return Ok(None);
        };
        match EngineName::parse(name) {
            Some(engine) => Ok(Some(engine)),
            None => usage(format!(
                "{name:?} is not an engine; known ones: {}",
                EngineName::ALL.map(EngineName::as_str).join(", ")
            )),
        }
    }

    fn keys(&self) -> Result<Vec<VerifyingKey>> {
        self.options
            .get("--pubkey")
            .into_iter()
            .flatten()
            .map(|key| {
                keys::load_public(key)
                    .map_err(|error| EngineError::new("ENGINE_KEY_INVALID", error.to_string()))
            })
            .collect()
    }
}

fn root(context: &Context<'_>) -> Result<PathBuf> {
    default_root(context.get).ok_or_else(|| {
        EngineError::new(
            "ENGINE_IO",
            "no folder for the engines: set HOME, XDG_DATA_HOME or NAUTAZ_ENGINES_DIR",
        )
    })
}

fn preferences_path(context: &Context<'_>) -> Result<PathBuf> {
    preferences::path(context.get).ok_or_else(|| {
        EngineError::new(
            "ENGINE_IO",
            "no folder for the settings: set HOME, XDG_CONFIG_HOME or NAUTAZ_CONFIG_DIR",
        )
    })
}

fn not_installed(engine: Option<EngineName>) -> EngineError {
    EngineError::new(
        ENGINE_NOT_INSTALLED,
        match engine {
            Some(engine) => format!("{} is not installed", engine.as_str()),
            None => "no engine is installed".into(),
        },
    )
}

fn defaults_json(preferences: &Preferences) -> Value {
    let mode = |mode: Mode| preferences.defaults.get(mode.as_str());
    json!({"headless": mode(Mode::Headless), "desktop": mode(Mode::Desktop)})
}

fn list(context: &Context<'_>) -> Outcome {
    let root = root(context)?;
    let preferences = Preferences::load(&preferences_path(context)?)?;
    let mut builds = Vec::new();
    let mut candidates = Vec::new();
    if let Some(store) = Store::open(&root)? {
        candidates = store.candidates(&context.host)?;
        let registry = store.registry()?;
        for candidate in &candidates {
            let engine = candidate.engine.as_str();
            let entry = &registry.engines[engine];
            let record = &entry.builds[&candidate.build_id];
            let dir = store.build_dir(engine, &record.platform, &candidate.build_id);
            let reason = (candidate.state != BuildState::Ready)
                .then(|| candidate.state.error(engine, &candidate.build_id).message);
            builds.push(json!({
                "engine": engine,
                "buildId": candidate.build_id,
                "version": record.version,
                "nautazVersion": record.nautaz_version,
                "platform": record.platform,
                "modes": candidate.modes,
                "active": candidate.active,
                "previous": entry.previous.as_ref() == Some(&candidate.build_id),
                "state": candidate.state.as_str(),
                "reason": reason,
                "inUse": matches!(store::lock_exclusive(&dir.join(DESCRIPTOR_FILE)), Ok(None)),
                "components": record.components,
                "sizeBytes": record.size_bytes,
                "installedAt": record.installed_at,
                "dir": dir.display().to_string(),
            }));
        }
    }
    let selected = |mode: Mode| {
        let chosen = preferences
            .engine(mode)
            .and_then(|preferred| choose(preferred, &candidates, mode));
        match chosen {
            Ok(None) => Value::Null,
            Ok(Some(choice)) => json!({
                "engine": choice.engine.as_str(),
                "buildId": choice.build_id,
                "source": match choice.source {
                    Source::Preference => "preference",
                    Source::Recommended => "recommended",
                },
            }),
            Err(error) => json!({"error": {"code": error.code, "message": error.message}}),
        }
    };
    Ok(json!({
        "dir": root.display().to_string(),
        // `false`: Chromium does not start and Firefox runs with less isolation.
        "userNamespaces": crate::sandbox::user_namespaces(),
        "engines": builds,
        "defaults": defaults_json(&preferences),
        "selected": {
            "headless": selected(Mode::Headless),
            "desktop": selected(Mode::Desktop),
        },
    }))
}

fn install_package(args: &Args, context: &mut Context<'_>) -> Outcome {
    let envelope = PathBuf::from(args.required("--from")?);
    if envelope
        .extension()
        .is_some_and(|extension| extension == "gz" || extension == "xz")
    {
        return usage(
            "--from takes the signed descriptor (.signed.json); its archives are looked for next to it",
        );
    }
    let trusted = if args.has("--pubkey") {
        args.keys()?
    } else {
        release_keys()
    };
    let package = install::inspect(&envelope, &trusted, &context.host)?;
    let descriptor = &package.verified.descriptor;
    let root = root(context)?;
    let parts: Vec<String> = install::plan(Store::open(&root)?.as_ref(), &package)?
        .iter()
        .map(|part| {
            let name = part.role.as_str();
            if part.reused {
                return format!("{name} already installed");
            }
            format!(
                "{name} {} on disk from a {} package",
                size(part.size_bytes),
                size(descriptor.component(part.role).archive.size)
            )
        })
        .collect();
    confirm(
        args,
        context,
        &format!(
            "Install {} {} signed by key {} in {} ({}){}?{}",
            descriptor.engine,
            descriptor.version,
            package.verified.key_id,
            root.display(),
            parts.join(", "),
            license_url(&package)
                .map_or_else(String::new, |url| format!(", under the licence at {url}")),
            EngineName::parse(&descriptor.engine).map_or_else(String::new, notices)
        ),
    )?;
    install_previewed(&package, context)
}

/// What has to be said of an engine before installing it.
pub fn notices(engine: EngineName) -> String {
    [crate::notice(engine), crate::sandbox::notice(engine)]
        .into_iter()
        .flatten()
        .map(|text| format!(" {text}"))
        .collect()
}

/// Where the licence of an unmodified engine is published.
fn license_url(package: &Package) -> Option<&str> {
    let runtime = package.verified.descriptor.component(Role::Runtime);
    runtime.license_url.as_deref()
}

/// What the window shows before installing. Without `key`, only a release of Nautaz. The caller keeps the [`Package`]: installing that
/// one is installing exactly what was shown, whatever happens to the descriptor's file.
pub fn preview(
    envelope: &Path,
    key: Option<&Path>,
    context: &Context<'_>,
) -> std::result::Result<(Package, Value), Failure> {
    supported(&context.host)?;
    // `load_public` also takes the key as text; a path that is missing must say so.
    let invalid = |why: String| EngineError::new("ENGINE_KEY_INVALID", why);
    let trusted = match key {
        None => release_keys(),
        Some(key) => {
            let text = std::fs::read_to_string(key)
                .map_err(|error| invalid(format!("{}: {error}", key.display())))?;
            vec![keys::parse_public(&text).map_err(|error| invalid(error.to_string()))?]
        }
    };
    let package = install::inspect(envelope, &trusted, &context.host)?;
    let descriptor = &package.verified.descriptor;
    let root = root(context)?;
    let store = Store::open(&root)?;
    let plan = install::plan(store.as_ref(), &package)?;
    let registry = store.as_ref().map(Store::registry).transpose()?;
    let active = registry
        .as_ref()
        .and_then(|registry| registry.engines.get(&descriptor.engine)?.active.clone());
    let needed: u64 = plan
        .iter()
        .filter(|part| !part.reused)
        .map(|part| part.size_bytes)
        .sum();
    let parts: Vec<Value> = plan
        .iter()
        .map(|part| {
            let mut value = json!(part);
            value["archiveBytes"] = json!(descriptor.component(part.role).archive.size);
            value
        })
        .collect();
    let value = json!({
        "engine": descriptor.engine,
        "version": descriptor.version,
        "buildId": descriptor.build_id,
        "nautazVersion": descriptor.nautaz_version,
        "platform": descriptor.platform,
        "modes": descriptor.modes,
        "keyId": package.verified.key_id,
        "licenseUrl": license_url(&package),
        "components": parts,
        "neededBytes": needed,
        "freeBytes": free_bytes(&root),
        "active": active,
        "dir": root.display().to_string(),
    });
    Ok((package, value))
}

/// Installs a package already inspected and accepted by the user.
pub fn install_previewed(package: &Package, context: &mut Context<'_>) -> Outcome {
    let store = Store::create(&root(context)?)?;
    transaction(context, |env| install::install(&store, package, env))
}

fn rollback(args: &Args, context: &mut Context<'_>) -> Outcome {
    let Some(engine) = args.engine()? else {
        return usage("rollback needs the engine's name");
    };
    let root = root(context)?;
    let registry = match Store::open(&root)? {
        Some(store) => store.registry()?,
        None => return Err(not_installed(Some(engine)).into()),
    };
    let entry = registry
        .engines
        .get(engine.as_str())
        .ok_or_else(|| not_installed(Some(engine)))?;
    if let Some(previous) = &entry.previous {
        let question = format!("Go back to {} {previous}?", engine.as_str());
        confirm(args, context, &question)?;
    }
    let store = Store::create(&root)?;
    transaction(context, |env| {
        install::rollback(&store, engine.as_str(), env)
    })
}

fn transaction(
    context: &mut Context<'_>,
    run: impl FnOnce(&mut Environment<'_>) -> Result<InstallReport>,
) -> Outcome {
    let progress = &mut *context.progress;
    let report = run(&mut Environment {
        host: &context.host,
        health: context.health,
        free_bytes: &free_bytes,
        progress,
        now: context.now,
    })?;
    Ok(serde_json::to_value(report).expect("report serializes"))
}

fn confirm(args: &Args, context: &mut Context<'_>, question: &str) -> Result<()> {
    if args.has("--yes") {
        (context.progress)(Phase::Waiting, question.trim_end_matches('?'));
        return Ok(());
    }
    match (context.confirm)(question) {
        Some(true) => Ok(()),
        Some(false) => Err(EngineError::new("CANCELLED", "nothing was changed")),
        None => Err(EngineError::new(
            "CONFIRMATION_REQUIRED",
            format!("{question} There is no terminal to ask: repeat with --yes"),
        )),
    }
}

fn verify(args: &Args, context: &mut Context<'_>) -> Outcome {
    let engine = args.engine()?;
    let build = args.one("--build")?;
    let trusted = args.keys()?;
    let store = Store::open(&root(context)?)?.ok_or_else(|| not_installed(engine))?;
    let mut verified = Vec::new();
    for (name, entry) in &store.registry()?.engines {
        if engine.is_some_and(|engine| engine.as_str() != name) {
            continue;
        }
        for (id, record) in &entry.builds {
            if build.is_some_and(|build| build != id) {
                continue;
            }
            (context.progress)(Phase::Verifying, &format!("checking {name} {id}"));
            let dir = store.build_dir(name, &record.platform, id);
            let descriptor = store.verify(&dir, record)?;
            if !trusted.is_empty() {
                let path = dir.join(ENVELOPE_FILE);
                let envelope =
                    std::fs::read(&path).map_err(|error| store::io_error("read", &path, error))?;
                descriptor::verify(&envelope, &trusted)?;
            }
            verified.push(json!({
                "engine": name,
                "buildId": id,
                "files": descriptor.components.iter().map(|part| part.files.len()).sum::<usize>(),
                "sizeBytes": descriptor.expanded_bytes(),
                "keyId": record.key_id,
                // Without `--pubkey` only the files are checked, against what was
                // verified when installing.
                "signature": (!trusted.is_empty()).then_some(true),
            }));
        }
    }
    if verified.is_empty() {
        return Err(not_installed(engine).into());
    }
    Ok(json!({"verified": verified}))
}

fn remove(args: &Args, context: &mut Context<'_>) -> Outcome {
    let Some(engine) = args.engine()? else {
        return usage("remove needs the engine's name");
    };
    let build = args.one("--build")?;
    let root = root(context)?;
    let installed = match Store::open(&root)? {
        Some(store) => store.registry()?.engines.contains_key(engine.as_str()),
        None => false,
    };
    if !installed {
        return Err(not_installed(Some(engine)).into());
    }
    let what = build.map_or_else(String::new, |build| format!(" {build}"));
    confirm(
        args,
        context,
        &format!(
            "Remove {}{what} from {}? Profiles and settings are kept.",
            engine.as_str(),
            root.display()
        ),
    )?;
    let store = Store::create(&root)?;
    let report = install::remove(&store, engine.as_str(), build, &mut || {
        (context.progress)(
            Phase::Waiting,
            "waiting for another install or removal to finish",
        )
    })?;
    // A default naming an engine that is gone would stop Nautaz from starting. Preferences
    // that cannot be read are left as they are: removing must still work.
    let mut cleared = Vec::new();
    if report.active.is_none()
        && let Ok(path) = preferences_path(context)
        && let Ok(mut preferences) = Preferences::load(&path)
    {
        cleared = preferences.clear(engine);
        if !cleared.is_empty() {
            preferences.save(&path)?;
        }
    }
    let mut value = serde_json::to_value(report).expect("report serializes");
    value["clearedDefaults"] = json!(cleared);
    Ok(value)
}

fn default(args: &Args, context: &Context<'_>) -> Outcome {
    let engine = args.engine()?;
    let unset = args.has("--unset");
    if engine.is_some() && unset {
        return usage("name an engine or use --unset, not both");
    }
    let asked = match args.one("--mode")? {
        None => None,
        Some(text) => match Mode::parse(text) {
            Some(mode) => Some(mode),
            None => return usage("--mode must be headless or desktop"),
        },
    };
    let path = preferences_path(context)?;
    let loaded = Preferences::load(&path);
    if engine.is_none() && !unset {
        return Ok(json!({
            "path": path.display().to_string(),
            "defaults": defaults_json(&loaded?),
        }));
    }
    let mut modes = asked.map_or(Mode::ALL.to_vec(), |mode| vec![mode]);
    if let Some(engine) = engine {
        let candidates = match Store::open(&root(context)?)? {
            Some(store) => store.candidates(&context.host)?,
            None => Vec::new(),
        };
        // Spec 056 (M12): without `--mode`, the modes this engine has; one that was asked for
        // has to work.
        let (fit, mut refused): (Vec<_>, Vec<_>) = modes
            .iter()
            .map(|mode| choose(Some(engine), &candidates, *mode).map(|_| *mode))
            .partition(Result::is_ok);
        modes = fit.into_iter().flatten().collect();
        if modes.is_empty()
            && let Some(Err(error)) = refused.pop()
        {
            return Err(match error.code {
                ENGINE_NOT_INSTALLED => not_installed(Some(engine)).into(),
                _ => error.into(),
            });
        }
    }
    let unchanged: Vec<&str> = Mode::ALL
        .iter()
        .filter(|mode| asked.is_none() && !modes.contains(mode))
        .map(|mode| mode.as_str())
        .collect();
    let mut preferences = match loaded {
        Ok(preferences) => preferences,
        Err(_) => {
            // The user is choosing again: keep what was there and start clean.
            let copy = path.with_file_name(format!("{}.invalid", preferences::PREFERENCES_FILE));
            let bytes =
                std::fs::read(&path).map_err(|error| store::io_error("read", &path, error))?;
            files::write_atomic(&copy, &bytes)
                .map_err(|error| store::io_error("write", &copy, error))?;
            Preferences::default()
        }
    };
    for mode in modes {
        match engine {
            Some(engine) => preferences.set(mode, engine),
            None => {
                preferences.defaults.remove(mode.as_str());
            }
        }
    }
    preferences.save(&path)?;
    Ok(json!({
        "path": path.display().to_string(),
        "defaults": defaults_json(&preferences),
        // The engine does not have these modes: they keep the default they had.
        "unchanged": unchanged,
    }))
}

fn path(args: &Args, context: &Context<'_>) -> Outcome {
    let root = root(context)?;
    let Some(engine) = args.engine()? else {
        return Ok(json!({"dir": root.display().to_string()}));
    };
    let store = Store::open(&root)?.ok_or_else(|| not_installed(Some(engine)))?;
    let registry = store.registry()?;
    let active = registry
        .engines
        .get(engine.as_str())
        .and_then(|entry| entry.active.as_ref().map(|id| (id, entry.builds.get(id))));
    let Some((id, Some(record))) = active else {
        return Err(not_installed(Some(engine)).into());
    };
    Ok(json!({
        "engine": engine.as_str(),
        "buildId": id,
        "dir": store
            .build_dir(engine.as_str(), &record.platform, id)
            .display()
            .to_string(),
    }))
}

fn sign(args: &Args) -> Outcome {
    let Some(input) = args.positional.first().map(Path::new) else {
        return usage("sign needs a descriptor file");
    };
    let (key, out) = (args.required("--key")?, args.required("--out")?);
    let bytes = std::fs::read(input).map_err(|error| store::io_error("read", input, error))?;
    let key = keys::load_secret(Path::new(key))
        .map_err(|error| EngineError::new("ENGINE_KEY_INVALID", error.to_string()))?;
    let envelope = descriptor::sign(&bytes, &key)?;
    let text = serde_json::to_vec_pretty(&envelope).expect("envelope serializes");
    let out = Path::new(out);
    std::fs::write(out, text).map_err(|error| store::io_error("write", out, error))?;
    Ok(json!({"signed": out.display().to_string(), "keyId": envelope.key_id}))
}

/// Bytes this user can still write where the folder `path` is, or will be: its closest
/// existing parent is on the same volume.
pub fn free_bytes(path: &Path) -> Option<u64> {
    let path = path.ancestors().find(|dir| dir.is_dir())?;
    let path = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: `path` is a valid C string and `stat` a zeroed plain struct the call fills.
    let stat = unsafe {
        let mut stat: libc::statvfs = std::mem::zeroed();
        (libc::statvfs(path.as_ptr(), &mut stat) == 0).then_some(stat)?
    };
    #[allow(clippy::unnecessary_cast)] // The field types differ between Unix systems.
    Some((stat.f_bavail as u64).saturating_mul(stat.f_frsize as u64))
}

pub fn size(bytes: u64) -> String {
    match bytes {
        0..1_000 => format!("{bytes} B"),
        1_000..1_000_000 => format!("{} KB", bytes / 1_000),
        _ => format!("{} MB", bytes.div_ceil(1_000_000)),
    }
}

#[cfg(test)]
#[path = "cli_tests.rs"]
mod tests;
