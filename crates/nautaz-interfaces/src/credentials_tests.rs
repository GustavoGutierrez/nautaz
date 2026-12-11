//! Spec 052 (C03, C04): the user's `nautaz credentials` CLI.

use super::*;
use nautaz_import::state_key::test_keyring::FolderStateKeys;
use std::collections::VecDeque;
use std::path::Path;

const PASSWORD: &str = "CLI-PASSWORD-VALUE";
const NEW_PASSWORD: &str = "CHANGED-PASSWORD-VALUE";
const USERNAME: &str = "qa-admin@example.test";
const TOTP: &str = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";

fn args(text: &str) -> Vec<String> {
    text.split_whitespace().map(str::to_string).collect()
}

#[derive(Default)]
struct FakeIo {
    prompts: VecDeque<String>,
    stdin: VecDeque<String>,
    confirm: bool,
    asked: Vec<String>,
}
impl SecretIo for FakeIo {
    fn prompt_secret(&mut self, prompt: &str) -> Result<Zeroizing<String>, CommandError> {
        self.asked.push(prompt.to_string());
        self.prompts
            .pop_front()
            .map(Zeroizing::new)
            .ok_or_else(|| CommandError::invalid_argument("no terminal"))
    }
    fn stdin_line(&mut self, what: &str) -> Result<Zeroizing<String>, CommandError> {
        self.stdin
            .pop_front()
            .map(Zeroizing::new)
            .ok_or_else(|| CommandError::invalid_argument(format!("stdin ended before {what}")))
    }
    fn confirm(&mut self, question: &str) -> Result<bool, CommandError> {
        self.asked.push(question.to_string());
        Ok(self.confirm)
    }
}

struct Fixture {
    root: PathBuf,
    store: CredentialStore,
}
impl Fixture {
    fn new(label: &str) -> Self {
        let root = std::env::temp_dir().join(format!(
            "nautaz-cli-credentials-{label}-{}-{}",
            std::process::id(),
            nautaz_protocol::unix_time_ms()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let store = CredentialStore::with_keys(
            root.join("config"),
            Box::new(FolderStateKeys {
                dir: root.join("keyring"),
            }),
            "0.9.0",
        );
        Self { root, store }
    }
    fn run(&self, text: &str, io: &mut FakeIo) -> Result<Value, CommandError> {
        execute(&parse(&args(text))?, &self.store, io)
    }
    fn file(&self) -> String {
        std::fs::read_to_string(self.store.path()).unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn prompts(values: &[&str]) -> FakeIo {
    FakeIo {
        prompts: values.iter().map(|v| v.to_string()).collect(),
        ..FakeIo::default()
    }
}

#[test]
fn c03_add_needs_name_origin_and_username() {
    for bad in [
        "add",
        "add Bad_Name --origin https://a.test --username u",
        "add qa --username u",
        "add qa --origin https://a.test",
        "add qa extra --origin https://a.test --username u",
        "add qa --origin https://a.test --username u --unknown",
        "remove",
        "list extra",
        "frobnicate",
    ] {
        assert!(parse(&args(bad)).is_err(), "{bad}");
    }
    let options = parse(&args(
        "add qa --origin https://a.test --origin http://localhost:4200 --username u --note hola --json",
    ))
    .unwrap();
    assert!(options.json);
    let Action::Add(changes) = options.action else {
        panic!("add")
    };
    assert_eq!(changes.name, "qa");
    assert_eq!(
        changes.origins.as_deref(),
        Some(
            &[
                "https://a.test".to_string(),
                "http://localhost:4200".to_string()
            ][..]
        )
    );
    // add asks for the password unless it comes from stdin.
    assert_eq!(changes.password, SecretInput::Prompt);
    assert_eq!(changes.note, Some(Some("hola".into())));
}

#[test]
fn c03_values_never_on_the_command_line() {
    for bad in [
        "add qa --origin https://a.test --username u --password=hunter22",
        "edit qa --password=hunter22",
        "add qa --origin https://a.test --username u --totp=GEZDGNBV",
        // `--password` takes no value: a value after it is an unexpected argument.
        "edit qa --password hunter22",
    ] {
        let error = parse(&args(bad)).unwrap_err();
        assert_eq!(error.code, "INVALID_ARGUMENT", "{bad}");
        assert!(!error.message.contains("hunter22"), "{}", error.message);
    }
}

#[test]
fn c03_locator_flags_take_a_selector_or_an_object() {
    assert_eq!(
        parse_locator_flag("--password-field", "#pw")
            .unwrap()
            .selector
            .as_deref(),
        Some("#pw")
    );
    let locator =
        parse_locator_flag("--submit-button", r#"{"role":"button","name":"Entrar"}"#).unwrap();
    assert_eq!(locator.role.as_deref(), Some("button"));
    assert!(parse_locator_flag("--x", r#"{"role":"button","bogus":1}"#).is_err());
    assert!(parse_locator_flag("--x", "  ").is_err());
}

#[test]
fn c03_add_seals_the_values_and_list_shows_none() {
    let fixture = Fixture::new("add");
    let mut io = prompts(&[PASSWORD, TOTP]);
    let added = fixture
        .run(
            &format!(
                "add staging-admin --origin HTTPS://Staging.Example.test/ --username {USERNAME} --totp --password-field #pw --submit-button #go --success-url /home --note cuenta-QA"
            ),
            &mut io,
        )
        .unwrap();
    assert_eq!(added["action"], "add");
    assert_eq!(added["origins"], json!(["https://staging.example.test"]));
    assert_eq!(added["totp"], true);
    assert_eq!(added["recipe"], true);
    assert_eq!(io.asked.len(), 2, "password then TOTP, without echo");
    assert!(io.asked[0].starts_with("Password"));
    let file = fixture.file();
    for value in [
        PASSWORD,
        USERNAME,
        TOTP,
        "staging-admin",
        "cuenta-QA",
        "#pw",
    ] {
        assert!(!file.contains(value), "{value} in the vault file");
    }
    let credential = fixture.store.lookup("staging-admin").unwrap();
    assert_eq!(credential.password.expose(), PASSWORD);
    assert_eq!(credential.username, USERNAME);
    let recipe = credential.recipe.unwrap();
    assert_eq!(recipe.password.selector.as_deref(), Some("#pw"));
    assert_eq!(recipe.success.unwrap().url.as_deref(), Some("/home"));

    let list = fixture.run("list --json", &mut FakeIo::default()).unwrap();
    assert_eq!(list["credentials"][0]["name"], "staging-admin");
    assert_eq!(list["credentials"][0]["note"], "cuenta-QA");
    let text = format!("{list} {}", render_text(&list));
    for value in [PASSWORD, USERNAME, TOTP] {
        assert!(!text.contains(value), "{value} in list");
    }
    assert!(render_text(&list).contains("staging-admin"));

    // A second add with the same name is refused.
    let error = fixture
        .run(
            &format!("add staging-admin --origin https://a.test --username {USERNAME}"),
            &mut prompts(&[PASSWORD]),
        )
        .unwrap_err();
    assert_eq!(error.code, "CREDENTIAL_EXISTS");
}

#[test]
fn c03_password_and_totp_from_stdin_in_order() {
    let fixture = Fixture::new("stdin");
    let mut io = FakeIo {
        stdin: [PASSWORD, TOTP].iter().map(|v| v.to_string()).collect(),
        ..FakeIo::default()
    };
    fixture
        .run(
            &format!(
                "add qa --origin https://a.test --username {USERNAME} --password-stdin --totp-stdin --totp-digits 8"
            ),
            &mut io,
        )
        .unwrap();
    assert!(io.asked.is_empty(), "no prompt with -stdin");
    let credential = fixture.store.lookup("qa").unwrap();
    assert_eq!(credential.password.expose(), PASSWORD);
    let totp = credential.totp.unwrap();
    assert_eq!((totp.secret.expose(), totp.digits), (TOTP, 8));
    // A missing line fails before anything is written.
    let fixture = Fixture::new("stdin-short");
    let mut io = FakeIo::default();
    assert!(
        fixture
            .run(
                &format!("add qa --origin https://a.test --username {USERNAME} --password-stdin"),
                &mut io,
            )
            .is_err()
    );
    assert!(!fixture.store.path().exists());
    // Invalid values are refused (a too-short password could not be redacted).
    let mut io = prompts(&["abc"]);
    assert!(
        fixture
            .run(
                &format!("add qa --origin https://a.test --username {USERNAME}"),
                &mut io,
            )
            .is_err()
    );
    assert!(!fixture.store.path().exists());
}

#[test]
fn c03_edit_changes_only_what_is_given() {
    let fixture = Fixture::new("edit");
    fixture
        .run(
            &format!("add qa --origin https://a.test --username {USERNAME} --totp --note n1"),
            &mut prompts(&[PASSWORD, TOTP]),
        )
        .unwrap();
    // Origins and note, nothing asked.
    let mut io = FakeIo::default();
    fixture
        .run("edit qa --origin https://b.test --no-note", &mut io)
        .unwrap();
    assert!(io.asked.is_empty());
    let credential = fixture.store.lookup("qa").unwrap();
    assert_eq!(credential.origins, vec!["https://b.test"]);
    assert_eq!(credential.password.expose(), PASSWORD);
    assert!(credential.totp.is_some());
    assert!(credential.note.is_none());
    // New password by prompt; TOTP removed.
    fixture
        .run(
            "edit qa --password --no-totp",
            &mut prompts(&[NEW_PASSWORD]),
        )
        .unwrap();
    let credential = fixture.store.lookup("qa").unwrap();
    assert_eq!(credential.password.expose(), NEW_PASSWORD);
    assert!(credential.totp.is_none());
    // Recipe flags need a password locator; --no-recipe removes it.
    assert!(
        fixture
            .run("edit qa --submit-button #go", &mut FakeIo::default())
            .is_err()
    );
    fixture
        .run(
            "edit qa --password-field #pw --success-text Bienvenido",
            &mut FakeIo::default(),
        )
        .unwrap();
    assert!(fixture.store.lookup("qa").unwrap().recipe.is_some());
    fixture
        .run("edit qa --no-recipe", &mut FakeIo::default())
        .unwrap();
    assert!(fixture.store.lookup("qa").unwrap().recipe.is_none());
    // TOTP options without a secret.
    assert!(
        fixture
            .run("edit qa --totp-digits 8", &mut FakeIo::default())
            .is_err()
    );
    // Unknown credential.
    assert_eq!(
        fixture
            .run("edit nope --note x", &mut FakeIo::default())
            .unwrap_err()
            .code,
        "CREDENTIAL_NOT_FOUND"
    );
}

#[test]
fn c03_recipe_file_replaces_the_recipe() {
    let fixture = Fixture::new("recipe");
    let path = fixture.root.join("recipe.json");
    std::fs::create_dir_all(&fixture.root).unwrap();
    std::fs::write(
        &path,
        r##"{"username":{"role":"textbox","name":"Email"},"next":{"role":"button","name":"Next"},
            "password":{"selector":"#pw"},"success":{"text":"Hola"}}"##,
    )
    .unwrap();
    fixture
        .run(
            &format!(
                "add qa --origin https://a.test --username {USERNAME} --recipe-file {}",
                path.display()
            ),
            &mut prompts(&[PASSWORD]),
        )
        .unwrap();
    let recipe = fixture.store.lookup("qa").unwrap().recipe.unwrap();
    assert!(recipe.next.is_some());
    assert!(
        parse(&args(&format!(
            "edit qa --recipe-file {} --submit-button #go",
            path.display()
        )))
        .is_err()
    );
    // A recipe with a ref is refused.
    std::fs::write(&path, r#"{"password":{"ref":"r2"}}"#).unwrap();
    assert!(
        fixture
            .run(
                &format!("edit qa --recipe-file {}", path.display()),
                &mut FakeIo::default()
            )
            .is_err()
    );
}

#[test]
fn c03_remove_needs_confirmation() {
    let fixture = Fixture::new("remove");
    fixture
        .run(
            &format!("add qa --origin https://a.test --username {USERNAME}"),
            &mut prompts(&[PASSWORD]),
        )
        .unwrap();
    fixture.store.record_use("qa", 1).unwrap();
    let mut io = FakeIo::default();
    let error = fixture.run("remove qa", &mut io).unwrap_err();
    assert_eq!(error.code, "CANCELLED");
    assert_eq!(io.asked.len(), 1);
    assert!(fixture.store.lookup("qa").is_ok());
    let mut io = FakeIo {
        confirm: true,
        ..FakeIo::default()
    };
    fixture.run("remove qa", &mut io).unwrap();
    assert_eq!(
        fixture.store.lookup("qa").unwrap_err().code,
        "CREDENTIAL_NOT_FOUND"
    );
    assert!(fixture.store.last_used().is_empty(), "usage forgotten");
    // --yes skips the question.
    fixture
        .run(
            &format!("add qb --origin https://a.test --username {USERNAME}"),
            &mut prompts(&[PASSWORD]),
        )
        .unwrap();
    let mut io = FakeIo::default();
    fixture.run("remove qb --yes", &mut io).unwrap();
    assert!(io.asked.is_empty());
    assert_eq!(
        fixture.run("remove qb --yes", &mut io).unwrap_err().code,
        "CREDENTIAL_NOT_FOUND"
    );
}

#[test]
fn c03_list_of_an_empty_vault() {
    let fixture = Fixture::new("empty");
    let list = fixture.run("list", &mut FakeIo::default()).unwrap();
    assert_eq!(list["count"], 0);
    assert!(render_text(&list).contains("No credentials"));
    assert!(!Path::new(&fixture.store.path()).exists());
}

#[cfg(unix)]
#[test]
fn c03_no_echo_prompt_restores_the_terminal_if_a_signal_ends_it() {
    use super::tty::{RESTORE_SIGNALS, RestoreOnSignal};
    let handler = |signal: libc::c_int| {
        // SAFETY: a query only (null new action).
        unsafe {
            let mut current: libc::sigaction = std::mem::zeroed();
            libc::sigaction(signal, std::ptr::null(), &mut current);
            current.sa_sigaction
        }
    };
    let before: Vec<_> = RESTORE_SIGNALS.iter().map(|s| handler(*s)).collect();
    // SAFETY: plain data; the guard only stores it.
    let term: libc::termios = unsafe { std::mem::zeroed() };
    let guard = RestoreOnSignal::install(-1, &term);
    for (signal, old) in RESTORE_SIGNALS.iter().zip(&before) {
        assert_ne!(
            handler(*signal),
            *old,
            "signal {signal} restores the terminal"
        );
    }
    drop(guard);
    let after: Vec<_> = RESTORE_SIGNALS.iter().map(|s| handler(*s)).collect();
    assert_eq!(
        before, after,
        "the previous actions come back after the prompt"
    );
}
