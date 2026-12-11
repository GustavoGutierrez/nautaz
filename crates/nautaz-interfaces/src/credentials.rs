//! Spec 052 (C03): `nautaz credentials add|edit|remove|list`, the user's own management of
//! the credential vault. It works on the sealed file directly (no daemon): nothing here is
//! a socket command, so no agent can add, change or read a credential.
//!
//! Values never travel on the command line (shell history, `ps`): the password and the
//! TOTP secret come from a no-echo terminal prompt or from standard input
//! (`--password-stdin`, `--totp-stdin`; with both, the password is the first line and the
//! TOTP secret the second). `list` shows names, origins, TOTP/recipe flags, the note and
//! the last use, never the username, the password or the TOTP secret.

use nautaz_import::credentials::CredentialStore;
use nautaz_protocol::{
    CommandError, Credential, Locator, LoginRecipe, LoginSuccess, SecretText, TotpAlgorithm,
    TotpConfig, credential_not_found, rfc3339_utc, validate_credential_name,
};
use serde_json::{Value, json};
use std::path::PathBuf;
use zeroize::Zeroizing;

pub const USAGE: &str = "usage:
  nautaz credentials add <name> --origin <url> [--origin <url>...] --username <user>
                         [--password-stdin] [--totp | --totp-stdin] [--totp-algorithm sha1|sha256|sha512]
                         [--totp-digits 6..8] [--totp-period <s>] [--recipe-file <json>]
                         [--username-field <loc>] [--next-button <loc>] [--password-field <loc>]
                         [--submit-button <loc>] [--totp-field <loc>] [--success-url <text> | --success-text <text>]
                         [--note <text>] [--json]
  nautaz credentials edit <name> [same options] [--password] [--no-totp] [--no-recipe] [--no-note]
  nautaz credentials remove <name> [--yes] [--json]
  nautaz credentials list [--json]

The password and the TOTP secret are asked without echo, or read from standard input with
--password-stdin / --totp-stdin (password first, then the TOTP secret). <loc> is a CSS
selector or a locator object such as '{\"role\":\"button\",\"name\":\"Sign in\"}'.";

/// Where a secret comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SecretInput {
    /// Not given (edit: keep it).
    #[default]
    Keep,
    Prompt,
    Stdin,
}

/// The TOTP change of an `add`/`edit`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TotpChange {
    #[default]
    Keep,
    Remove,
    Set(SecretInput),
}

/// Recipe locators and success condition given as flags.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RecipeFlags {
    pub username: Option<Locator>,
    pub next: Option<Locator>,
    pub password: Option<Locator>,
    pub submit: Option<Locator>,
    pub totp: Option<Locator>,
    pub success_url: Option<String>,
    pub success_text: Option<String>,
}
impl RecipeFlags {
    fn any(&self) -> bool {
        *self != Self::default()
    }
}

/// What `add` or `edit` changes.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Changes {
    pub name: String,
    pub origins: Option<Vec<String>>,
    pub username: Option<String>,
    pub password: SecretInput,
    pub totp: TotpChange,
    pub totp_algorithm: Option<TotpAlgorithm>,
    pub totp_digits: Option<u32>,
    pub totp_period: Option<u64>,
    pub recipe_file: Option<PathBuf>,
    pub no_recipe: bool,
    pub recipe: RecipeFlags,
    /// `Some(None)` = `--no-note`.
    pub note: Option<Option<String>>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Add(Box<Changes>),
    Edit(Box<Changes>),
    Remove { name: String, yes: bool },
    List,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CredentialsOptions {
    pub action: Action,
    pub json: bool,
}

/// The terminal side of the CLI (a fake in tests).
pub trait SecretIo {
    /// A value typed without echo.
    fn prompt_secret(&mut self, prompt: &str) -> Result<Zeroizing<String>, CommandError>;
    /// The next line of standard input.
    fn stdin_line(&mut self, what: &str) -> Result<Zeroizing<String>, CommandError>;
    /// A yes/no question on the terminal.
    fn confirm(&mut self, question: &str) -> Result<bool, CommandError>;
}

fn usage(message: impl Into<String>) -> CommandError {
    CommandError::invalid_argument(message)
}

/// A locator flag: a JSON object (`{"role":"button","name":"Sign in"}`) or a CSS selector.
pub fn parse_locator_flag(flag: &str, value: &str) -> Result<Locator, CommandError> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(usage(format!(
            "{flag} needs a selector or a locator object"
        )));
    }
    let locator = if trimmed.starts_with('{') {
        serde_json::from_str::<Locator>(trimmed)
            .map_err(|error| usage(format!("{flag}: not a locator object ({error})")))?
    } else {
        Locator {
            selector: Some(trimmed.to_string()),
            ..Locator::default()
        }
    };
    locator
        .validate()
        .map_err(|error| usage(format!("{flag}: {}", error.message)))?;
    Ok(locator)
}

pub fn parse(args: &[String]) -> Result<CredentialsOptions, CommandError> {
    let Some(action) = args.first() else {
        return Err(usage(USAGE));
    };
    let mut json = false;
    let mut yes = false;
    let mut name: Option<String> = None;
    let mut changes = Changes::default();
    let editing = matches!(action.as_str(), "add" | "edit");
    let mut index = 1;
    while index < args.len() {
        let arg = &args[index];
        let (flag, inline) = match arg.split_once('=') {
            Some((flag, value)) if flag.starts_with("--") => (flag, Some(value.to_string())),
            _ => (arg.as_str(), None),
        };
        // Values never on the command line (shell history, `ps`).
        if matches!(flag, "--password" | "--totp" | "--totp-secret" | "--secret")
            && inline.is_some()
        {
            return Err(usage(format!(
                "{flag} never takes a value on the command line (it would stay in the shell history): leave it out to be asked without echo, or use {flag}-stdin"
            )));
        }
        let mut value = |label: &str| -> Result<String, CommandError> {
            if let Some(value) = inline.clone() {
                return Ok(value);
            }
            index += 1;
            args.get(index)
                .cloned()
                .ok_or_else(|| usage(format!("{label} needs a value")))
        };
        match flag {
            "--json" => json = true,
            "--yes" | "-y" if action == "remove" => yes = true,
            "--origin" if editing => changes
                .origins
                .get_or_insert_with(Vec::new)
                .push(value("--origin")?),
            "--username" if editing => changes.username = Some(value("--username")?),
            "--password" if action == "edit" => changes.password = SecretInput::Prompt,
            "--password-stdin" if editing => changes.password = SecretInput::Stdin,
            "--totp" if editing => changes.totp = TotpChange::Set(SecretInput::Prompt),
            "--totp-stdin" if editing => changes.totp = TotpChange::Set(SecretInput::Stdin),
            "--no-totp" if action == "edit" => changes.totp = TotpChange::Remove,
            "--totp-algorithm" if editing => {
                changes.totp_algorithm = Some(TotpAlgorithm::parse(&value("--totp-algorithm")?)?)
            }
            "--totp-digits" if editing => {
                changes.totp_digits = Some(
                    value("--totp-digits")?
                        .parse()
                        .map_err(|_| usage("--totp-digits must be a number"))?,
                )
            }
            "--totp-period" if editing => {
                changes.totp_period = Some(
                    value("--totp-period")?
                        .parse()
                        .map_err(|_| usage("--totp-period must be a number of seconds"))?,
                )
            }
            "--recipe-file" if editing => {
                changes.recipe_file = Some(PathBuf::from(value("--recipe-file")?))
            }
            "--no-recipe" if action == "edit" => changes.no_recipe = true,
            "--username-field" if editing => {
                changes.recipe.username = Some(parse_locator_flag(flag, &value(flag)?)?)
            }
            "--next-button" if editing => {
                changes.recipe.next = Some(parse_locator_flag(flag, &value(flag)?)?)
            }
            "--password-field" if editing => {
                changes.recipe.password = Some(parse_locator_flag(flag, &value(flag)?)?)
            }
            "--submit-button" if editing => {
                changes.recipe.submit = Some(parse_locator_flag(flag, &value(flag)?)?)
            }
            "--totp-field" if editing => {
                changes.recipe.totp = Some(parse_locator_flag(flag, &value(flag)?)?)
            }
            "--success-url" if editing => changes.recipe.success_url = Some(value(flag)?),
            "--success-text" if editing => changes.recipe.success_text = Some(value(flag)?),
            "--note" if editing => changes.note = Some(Some(value("--note")?)),
            "--no-note" if action == "edit" => changes.note = Some(None),
            other if other.starts_with('-') => {
                return Err(usage(format!(
                    "unknown option {other} for credentials {action}"
                )));
            }
            positional => {
                if name.is_some() || action == "list" {
                    // Not echoed: it could be a value typed by mistake.
                    return Err(usage(format!(
                        "unexpected extra argument for credentials {action} (values are never passed on the command line)"
                    )));
                }
                name = Some(positional.to_string());
            }
        }
        index += 1;
    }
    let need_name = |name: Option<String>| -> Result<String, CommandError> {
        let name = name.ok_or_else(|| usage(format!("credentials {action} needs a name")))?;
        validate_credential_name(&name)?;
        Ok(name)
    };
    if changes.recipe_file.is_some() && (changes.recipe.any() || changes.no_recipe) {
        return Err(usage(
            "--recipe-file replaces the whole recipe: do not combine it with recipe flags",
        ));
    }
    if changes.no_recipe && changes.recipe.any() {
        return Err(usage("--no-recipe cannot be combined with recipe flags"));
    }
    if changes.recipe.success_url.is_some() && changes.recipe.success_text.is_some() {
        return Err(usage("give one of --success-url or --success-text"));
    }
    let action = match action.as_str() {
        "add" => {
            changes.name = need_name(name)?;
            if changes.origins.is_none() {
                return Err(usage("credentials add needs at least one --origin"));
            }
            if changes.username.is_none() {
                return Err(usage("credentials add needs --username"));
            }
            if changes.password == SecretInput::Keep {
                changes.password = SecretInput::Prompt;
            }
            Action::Add(Box::new(changes))
        }
        "edit" => {
            changes.name = need_name(name)?;
            Action::Edit(Box::new(changes))
        }
        "remove" => Action::Remove {
            name: need_name(name)?,
            yes,
        },
        "list" => Action::List,
        "-h" | "--help" | "help" => return Err(usage(USAGE)),
        other => {
            return Err(usage(format!(
                "unknown credentials action {other:?}\n{USAGE}"
            )));
        }
    };
    Ok(CredentialsOptions { action, json })
}

fn read_secret(
    input: SecretInput,
    io: &mut dyn SecretIo,
    prompt: &str,
    what: &str,
) -> Result<Option<Zeroizing<String>>, CommandError> {
    let value = match input {
        SecretInput::Keep => return Ok(None),
        SecretInput::Prompt => io.prompt_secret(prompt)?,
        SecretInput::Stdin => io.stdin_line(what)?,
    };
    if value.is_empty() {
        return Err(usage(format!("the {what} is empty")));
    }
    Ok(Some(value))
}

fn apply_recipe(
    current: Option<LoginRecipe>,
    changes: &Changes,
) -> Result<Option<LoginRecipe>, CommandError> {
    if changes.no_recipe {
        return Ok(None);
    }
    if let Some(path) = &changes.recipe_file {
        let bytes = std::fs::read(path)
            .map_err(|error| usage(format!("cannot read {}: {error}", path.display())))?;
        let recipe: LoginRecipe = serde_json::from_slice(&bytes)
            .map_err(|error| usage(format!("{}: not a recipe ({error})", path.display())))?;
        return Ok(Some(recipe));
    }
    let flags = &changes.recipe;
    if !flags.any() {
        return Ok(current);
    }
    let mut recipe = current.unwrap_or_default();
    let set = |slot: &mut Option<Locator>, value: &Option<Locator>| {
        if let Some(value) = value {
            *slot = Some(value.clone());
        }
    };
    set(&mut recipe.username, &flags.username);
    set(&mut recipe.next, &flags.next);
    set(&mut recipe.submit, &flags.submit);
    set(&mut recipe.totp, &flags.totp);
    if let Some(password) = &flags.password {
        recipe.password = password.clone();
    }
    if recipe.password == Locator::default() {
        return Err(usage(
            "a recipe needs --password-field (the locator of the password input)",
        ));
    }
    if let Some(url) = &flags.success_url {
        recipe.success = Some(LoginSuccess {
            url: Some(url.clone()),
            ..LoginSuccess::default()
        });
    }
    if let Some(text) = &flags.success_text {
        recipe.success = Some(LoginSuccess {
            text: Some(text.clone()),
            ..LoginSuccess::default()
        });
    }
    Ok(Some(recipe))
}

fn apply_totp(
    current: Option<TotpConfig>,
    changes: &Changes,
    secret: Option<Zeroizing<String>>,
) -> Result<Option<TotpConfig>, CommandError> {
    let tuning = changes.totp_algorithm.is_some()
        || changes.totp_digits.is_some()
        || changes.totp_period.is_some();
    let mut totp = match (changes.totp, secret) {
        (TotpChange::Remove, _) => {
            if tuning {
                return Err(usage("--no-totp cannot be combined with TOTP options"));
            }
            return Ok(None);
        }
        (TotpChange::Set(_), Some(secret)) => {
            let mut config = current.unwrap_or(TotpConfig {
                secret: SecretText::default(),
                algorithm: TotpAlgorithm::default(),
                digits: nautaz_protocol::DEFAULT_TOTP_DIGITS,
                period: nautaz_protocol::DEFAULT_TOTP_PERIOD,
            });
            config.secret = SecretText::new(secret.as_str());
            config
        }
        _ => match current {
            Some(config) => config,
            None if tuning => {
                return Err(usage(
                    "TOTP options need a TOTP secret (--totp or --totp-stdin)",
                ));
            }
            None => return Ok(None),
        },
    };
    if let Some(algorithm) = changes.totp_algorithm {
        totp.algorithm = algorithm;
    }
    if let Some(digits) = changes.totp_digits {
        totp.digits = digits;
    }
    if let Some(period) = changes.totp_period {
        totp.period = period;
    }
    Ok(Some(totp))
}

fn add_or_edit(
    store: &CredentialStore,
    changes: &Changes,
    adding: bool,
    io: &mut dyn SecretIo,
) -> Result<Value, CommandError> {
    let mut vault = store.load()?;
    let existing = vault.get(&changes.name).cloned();
    if adding && existing.is_some() {
        return Err(CommandError::new(
            "CREDENTIAL_EXISTS",
            format!(
                "the credential {} already exists; change it with `nautaz credentials edit`",
                changes.name
            ),
        ));
    }
    if !adding && existing.is_none() {
        return Err(credential_not_found(&changes.name));
    }
    // Secrets in a fixed order: the password, then the TOTP secret.
    let password = read_secret(
        changes.password,
        io,
        &format!("Password for {}: ", changes.name),
        "password",
    )?;
    let totp_secret = match changes.totp {
        TotpChange::Set(input) => read_secret(
            input,
            io,
            &format!("TOTP secret (base32) for {}: ", changes.name),
            "TOTP secret",
        )?,
        _ => None,
    };
    let credential = Credential {
        name: changes.name.clone(),
        origins: changes
            .origins
            .clone()
            .or_else(|| existing.as_ref().map(|c| c.origins.clone()))
            .unwrap_or_default(),
        username: changes
            .username
            .clone()
            .or_else(|| existing.as_ref().map(|c| c.username.clone()))
            .unwrap_or_default(),
        password: match (&password, &existing) {
            (Some(password), _) => SecretText::new(password.as_str()),
            (None, Some(existing)) => existing.password.clone(),
            (None, None) => SecretText::default(),
        },
        totp: apply_totp(
            existing.as_ref().and_then(|c| c.totp.clone()),
            changes,
            totp_secret,
        )?,
        recipe: apply_recipe(existing.as_ref().and_then(|c| c.recipe.clone()), changes)?,
        note: match &changes.note {
            Some(note) => note.clone().filter(|note| !note.trim().is_empty()),
            None => existing.as_ref().and_then(|c| c.note.clone()),
        },
    };
    vault.upsert(credential)?;
    store.save(&vault)?;
    let saved = vault.get(&changes.name).expect("just saved");
    Ok(json!({
        "action": if adding { "add" } else { "edit" },
        "name": saved.name,
        "origins": saved.origins,
        "totp": saved.totp.is_some(),
        "recipe": saved.recipe.is_some(),
    }))
}

/// Run one parsed command against the vault.
pub fn execute(
    options: &CredentialsOptions,
    store: &CredentialStore,
    io: &mut dyn SecretIo,
) -> Result<Value, CommandError> {
    match &options.action {
        Action::Add(changes) => add_or_edit(store, changes, true, io),
        Action::Edit(changes) => add_or_edit(store, changes, false, io),
        Action::Remove { name, yes } => {
            let mut vault = store.load()?;
            if vault.get(name).is_none() {
                return Err(credential_not_found(name));
            }
            if !yes && !io.confirm(&format!("Remove the credential {name}? [y/N] "))? {
                return Err(CommandError::new(
                    "CANCELLED",
                    "nothing removed (confirm with y, or pass --yes)",
                ));
            }
            vault.remove(name);
            store.save(&vault)?;
            store.forget_use(name)?;
            Ok(json!({"action": "remove", "name": name}))
        }
        Action::List => {
            let vault = store.load()?;
            let mut view = nautaz_protocol::credentials_list_view(&vault, &store.last_used());
            // The CLI is the user: it also shows the note (never a value).
            if let Some(items) = view["credentials"].as_array_mut() {
                for (item, credential) in items.iter_mut().zip(&vault.credentials) {
                    item["note"] = json!(credential.note);
                }
            }
            view["path"] = json!(store.path().display().to_string());
            Ok(view)
        }
    }
}

/// Human text of a result.
pub fn render_text(result: &Value) -> String {
    match result["action"].as_str() {
        Some("add") => format!(
            "Added credential {}.",
            result["name"].as_str().unwrap_or("")
        ),
        Some("edit") => format!(
            "Updated credential {}.",
            result["name"].as_str().unwrap_or("")
        ),
        Some("remove") => format!(
            "Removed credential {}.",
            result["name"].as_str().unwrap_or("")
        ),
        _ => {
            let items = result["credentials"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            if items.is_empty() {
                return "No credentials. Add one with `nautaz credentials add <name> --origin <url> --username <user>`.".into();
            }
            let mut lines = vec![format!(
                "{:<24} {:<40} {:<5} {:<7} LAST USED",
                "NAME", "ORIGINS", "TOTP", "RECIPE"
            )];
            for item in items {
                let origins: Vec<&str> = item["origins"]
                    .as_array()
                    .map(|list| list.iter().filter_map(Value::as_str).collect())
                    .unwrap_or_default();
                let flag = |key: &str| if item[key] == true { "yes" } else { "no" };
                let last = item["lastUsedMs"]
                    .as_u64()
                    .map(rfc3339_utc)
                    .unwrap_or_else(|| "never".into());
                lines.push(format!(
                    "{:<24} {:<40} {:<5} {:<7} {last}",
                    item["name"].as_str().unwrap_or(""),
                    origins.join(", "),
                    flag("totp"),
                    flag("recipe"),
                ));
                if let Some(note) = item["note"].as_str() {
                    lines.push(format!("{:<24} note: {note}", ""));
                }
            }
            lines.join("\n")
        }
    }
}

/// The real terminal: `/dev/tty` without echo for prompts, standard input for `-stdin`.
pub struct TerminalIo {
    stdin: std::io::Lines<std::io::StdinLock<'static>>,
}
impl Default for TerminalIo {
    fn default() -> Self {
        use std::io::BufRead;
        Self {
            stdin: std::io::stdin().lock().lines(),
        }
    }
}
impl SecretIo for TerminalIo {
    fn prompt_secret(&mut self, prompt: &str) -> Result<Zeroizing<String>, CommandError> {
        tty::read_no_echo(prompt).map_err(|error| {
            usage(format!(
                "cannot ask on the terminal ({error}); use --password-stdin / --totp-stdin"
            ))
        })
    }
    fn stdin_line(&mut self, what: &str) -> Result<Zeroizing<String>, CommandError> {
        match self.stdin.next() {
            Some(Ok(line)) => {
                let line = Zeroizing::new(line);
                Ok(Zeroizing::new(line.trim_end_matches('\r').to_string()))
            }
            Some(Err(error)) => Err(usage(format!("cannot read the {what} from stdin: {error}"))),
            None => Err(usage(format!("standard input ended before the {what}"))),
        }
    }
    fn confirm(&mut self, question: &str) -> Result<bool, CommandError> {
        let answer = tty::read_line(question).map_err(|error| {
            usage(format!(
                "cannot ask for confirmation ({error}); pass --yes to remove without asking"
            ))
        })?;
        Ok(matches!(
            answer.trim().to_ascii_lowercase().as_str(),
            "y" | "yes" | "s" | "si" | "sí"
        ))
    }
}

#[cfg(unix)]
mod tty {
    use std::io::{BufRead, BufReader, Write};
    use std::os::fd::AsRawFd;
    use std::sync::atomic::{AtomicI32, Ordering};
    use zeroize::Zeroizing;

    fn open() -> std::io::Result<std::fs::File> {
        std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/tty")
    }

    fn line(tty: &std::fs::File) -> std::io::Result<Zeroizing<String>> {
        let mut text = Zeroizing::new(String::new());
        BufReader::new(tty).read_line(&mut text)?;
        let trimmed = text.trim_end_matches(['\n', '\r']).to_string();
        Ok(Zeroizing::new(trimmed))
    }

    pub fn read_line(prompt: &str) -> std::io::Result<Zeroizing<String>> {
        let mut tty = open()?;
        tty.write_all(prompt.as_bytes())?;
        tty.flush()?;
        line(&tty)
    }

    /// Signals that end the process while a value is typed; each restores the terminal
    /// first (spec 052: Ctrl+C at the prompt must not leave the shell without echo).
    pub(super) const RESTORE_SIGNALS: [libc::c_int; 4] =
        [libc::SIGINT, libc::SIGTERM, libc::SIGHUP, libc::SIGQUIT];

    static SAVED_FD: AtomicI32 = AtomicI32::new(-1);
    /// Written before `SAVED_FD` is set and read only while it is: the handler never
    /// sees a half-written value.
    static mut SAVED_TERM: std::mem::MaybeUninit<libc::termios> = std::mem::MaybeUninit::uninit();

    extern "C" fn restore_and_reraise(signal: libc::c_int) {
        let fd = SAVED_FD.load(Ordering::SeqCst);
        if fd >= 0 {
            // SAFETY: `tcsetattr`, `signal` and `raise` are async-signal-safe; the saved
            // termios was fully written before `SAVED_FD` became valid.
            unsafe {
                libc::tcsetattr(
                    fd,
                    libc::TCSANOW,
                    (*std::ptr::addr_of!(SAVED_TERM)).as_ptr(),
                );
            }
        }
        // SAFETY: back to the default action, then the same signal ends the process as
        // it would have without the prompt.
        unsafe {
            libc::signal(signal, libc::SIG_DFL);
            libc::raise(signal);
        }
    }

    /// While alive: the terminal's settings are restored if a signal ends the process.
    pub(super) struct RestoreOnSignal {
        previous: Vec<(libc::c_int, libc::sigaction)>,
    }

    impl RestoreOnSignal {
        pub(super) fn install(fd: libc::c_int, original: &libc::termios) -> Self {
            // SAFETY: no handler is installed yet, so nothing reads SAVED_TERM now.
            unsafe { (*std::ptr::addr_of_mut!(SAVED_TERM)).write(*original) };
            SAVED_FD.store(fd, Ordering::SeqCst);
            let mut previous = Vec::new();
            for signal in RESTORE_SIGNALS {
                // SAFETY: plain sigaction setup with a valid extern "C" handler.
                unsafe {
                    let mut action: libc::sigaction = std::mem::zeroed();
                    action.sa_sigaction = restore_and_reraise as *const () as libc::sighandler_t;
                    libc::sigemptyset(&mut action.sa_mask);
                    let mut old: libc::sigaction = std::mem::zeroed();
                    if libc::sigaction(signal, &action, &mut old) == 0 {
                        previous.push((signal, old));
                    }
                }
            }
            Self { previous }
        }
    }

    impl Drop for RestoreOnSignal {
        fn drop(&mut self) {
            for (signal, old) in &self.previous {
                // SAFETY: puts back the action read at install.
                unsafe { libc::sigaction(*signal, old, std::ptr::null_mut()) };
            }
            SAVED_FD.store(-1, Ordering::SeqCst);
        }
    }

    /// Echo off (newline still echoed) while the user types; restored afterwards, also
    /// when Ctrl+C (or another ending signal) interrupts the prompt.
    pub fn read_no_echo(prompt: &str) -> std::io::Result<Zeroizing<String>> {
        let mut tty = open()?;
        let fd = tty.as_raw_fd();
        // SAFETY: `termios` is plain data; `tcgetattr` fills it for a valid open fd.
        let mut term: libc::termios = unsafe { std::mem::zeroed() };
        if unsafe { libc::tcgetattr(fd, &mut term) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        let original = term;
        term.c_lflag &= !libc::ECHO;
        term.c_lflag |= libc::ECHONL;
        let guard = RestoreOnSignal::install(fd, &original);
        // SAFETY: valid fd and a termios obtained from tcgetattr.
        if unsafe { libc::tcsetattr(fd, libc::TCSAFLUSH, &term) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        let result = tty
            .write_all(prompt.as_bytes())
            .and_then(|_| tty.flush())
            .and_then(|_| line(&tty));
        // SAFETY: restores the settings read above on the same fd.
        unsafe { libc::tcsetattr(fd, libc::TCSAFLUSH, &original) };
        drop(guard);
        result
    }
}

#[cfg(not(unix))]
mod tty {
    use zeroize::Zeroizing;

    pub fn read_line(_prompt: &str) -> std::io::Result<Zeroizing<String>> {
        Err(std::io::Error::other("no terminal prompt on this platform"))
    }
    pub fn read_no_echo(_prompt: &str) -> std::io::Result<Zeroizing<String>> {
        Err(std::io::Error::other("no terminal prompt on this platform"))
    }
}

/// `nautaz credentials …`: exit 0 on success, 1 when the vault refused, 2 on usage errors.
pub fn run(args: &[String], version: &str) -> i32 {
    let options = match parse(args) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("{}", error.message);
            return 2;
        }
    };
    let store = match CredentialStore::open_default(&|name| std::env::var(name).ok(), version) {
        Ok(store) => store,
        Err(error) => return report_error(&error, options.json),
    };
    let mut io = TerminalIo::default();
    match execute(&options, &store, &mut io) {
        Ok(result) => {
            if options.json {
                println!("{}", json!({"ok": true, "result": result}));
            } else {
                println!("{}", render_text(&result));
            }
            0
        }
        Err(error) => report_error(&error, options.json),
    }
}

fn report_error(error: &CommandError, json_output: bool) -> i32 {
    if json_output {
        println!("{}", json!({"ok": false, "error": error}));
    } else {
        eprintln!("{}: {}", error.code, error.message);
    }
    if error.code == "INVALID_ARGUMENT" {
        2
    } else {
        1
    }
}

#[cfg(test)]
#[path = "credentials_tests.rs"]
mod tests;
