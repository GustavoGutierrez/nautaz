//! Spec 052 (C03, C13): pure model of the «Credenciales» settings section, the panel's
//! «Sesión: <name>» chip, the space menu's credentials toggle and the sign-in activity
//! rows. The window only lays it out (`credentials_ui.rs`).
//!
//! Values never leave this model towards the screen: list rows carry names, origins and
//! flags; the form is seeded from a stored credential without its password nor its TOTP
//! secret, and an edit keeps the stored password unless a new one is typed. The typed
//! secrets are wiped when the form is dropped.

use crate::credentials_i18n::{CredKey, tr_cred, tr_cred_n};
use crate::i18n::{Key, Locale, tr, tr_n};
use nautaz_protocol::{
    Credential, CredentialSession, CredentialVault, MAX_SECRET_BYTES, MIN_SECRET_BYTES,
    OriginPattern, SecretText, TotpAlgorithm, TotpConfig, validate_credential_name,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use zeroize::Zeroize;

/// One row of the section (never a value).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CredentialRow {
    pub name: String,
    pub origins: Vec<String>,
    pub totp: bool,
    pub recipe: bool,
    pub last_used: Option<u64>,
}

/// The rows of a vault, in the vault's order (by name).
pub fn rows(vault: &CredentialVault, last_used: &BTreeMap<String, u64>) -> Vec<CredentialRow> {
    vault
        .credentials
        .iter()
        .map(|c| CredentialRow {
            name: c.name.clone(),
            origins: c.origins.clone(),
            totp: c.totp.is_some(),
            recipe: c.recipe.is_some(),
            last_used: last_used.get(&c.name).copied(),
        })
        .collect()
}

/// The second line of a row: «TOTP: sí · Receta: no · Último uso: hace 3 min».
pub fn row_detail(locale: Locale, row: &CredentialRow, now_ms: u64) -> String {
    let yes_no = |on: bool| tr_cred(locale, if on { CredKey::Yes } else { CredKey::No });
    let used = match row.last_used {
        Some(at) => tr_n(
            locale,
            Key::ProfilesLastUsed,
            crate::supervision_model::age(locale, now_ms, at),
        ),
        None => tr(locale, Key::ProfilesNeverUsed).to_owned(),
    };
    format!(
        "{}: {} · {}: {} · {used}",
        tr_cred(locale, CredKey::Totp),
        yes_no(row.totp),
        tr_cred(locale, CredKey::Recipe),
        yes_no(row.recipe),
    )
}

/// Adding a new credential or editing a stored one (its name does not change).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum FormMode {
    #[default]
    Add,
    Edit(String),
}

/// The add/edit form. `password` and `totp_secret` hold only what the person typed in
/// this form (an edit starts with both empty) and are wiped on drop.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Form {
    pub mode: FormMode,
    pub name: String,
    /// One origin per line (commas also split).
    pub origins: String,
    pub username: String,
    pub password: String,
    pub totp_secret: String,
    pub remove_totp: bool,
    pub note: String,
    /// What the stored credential has (edit only).
    pub has_totp: bool,
    pub has_recipe: bool,
}

impl std::fmt::Debug for Form {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Form")
            .field("mode", &self.mode)
            .field("name", &self.name)
            .field("password", &!self.password.is_empty())
            .field("totp_secret", &!self.totp_secret.is_empty())
            .finish_non_exhaustive()
    }
}

impl Drop for Form {
    fn drop(&mut self) {
        self.wipe_secrets();
    }
}

impl Form {
    pub fn add() -> Self {
        Self::default()
    }

    /// An edit form seeded from a stored credential, without its secrets.
    pub fn edit(credential: &Credential) -> Self {
        let mut form = Self::default();
        form.mode = FormMode::Edit(credential.name.clone());
        form.name = credential.name.clone();
        form.origins = credential.origins.join("\n");
        form.username = credential.username.clone();
        form.note = credential.note.clone().unwrap_or_default();
        form.has_totp = credential.totp.is_some();
        form.has_recipe = credential.recipe.is_some();
        form
    }

    pub fn editing(&self) -> bool {
        matches!(self.mode, FormMode::Edit(_))
    }

    /// The origins typed, trimmed, without empty entries.
    pub fn origin_list(&self) -> Vec<String> {
        self.origins
            .split(['\n', ','])
            .map(str::trim)
            .filter(|o| !o.is_empty())
            .map(str::to_owned)
            .collect()
    }

    /// Overwrites the typed secrets with zeros and empties them.
    pub fn wipe_secrets(&mut self) {
        self.password.zeroize();
        self.totp_secret.zeroize();
    }

    /// Whether «Guardar» can be pressed (the full check runs on save).
    pub fn ready(&self) -> bool {
        !self.name.trim().is_empty()
            && !self.origin_list().is_empty()
            && !self.username.trim().is_empty()
            && (self.editing() || !self.password.is_empty())
    }

    /// What the `ui.credentials` hook reports of the form: never a value, only whether
    /// each secret field holds something.
    pub fn report(&self, locale: Locale, error: Option<&FormError>) -> Value {
        json!({
            "mode": if self.editing() { "edit" } else { "add" },
            "name": self.name,
            "origins": self.origin_list(),
            "usernameSet": !self.username.trim().is_empty(),
            "passwordSet": !self.password.is_empty(),
            "totpSet": !self.totp_secret.is_empty(),
            "removeTotp": self.remove_totp,
            "noteSet": !self.note.trim().is_empty(),
            "hasTotp": self.has_totp,
            "hasRecipe": self.has_recipe,
            "ready": self.ready(),
            "error": error.map(|e| e.text(locale)),
        })
    }
}

/// Why a form cannot be saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormError {
    NameInvalid,
    NameTaken,
    OriginsMissing,
    OriginInvalid(String),
    UsernameMissing,
    PasswordMissing,
    PasswordInvalid,
    TotpInvalid,
    /// The edited credential is gone (removed by the CLI meanwhile).
    NotFound(String),
    /// Anything else the vault rejects (its own English message).
    Other(String),
}

impl FormError {
    pub fn text(&self, locale: Locale) -> String {
        let t = |key| tr_cred(locale, key).to_owned();
        match self {
            FormError::NameInvalid => t(CredKey::ErrNameInvalid),
            FormError::NameTaken => t(CredKey::ErrNameTaken),
            FormError::OriginsMissing => t(CredKey::ErrOriginsMissing),
            FormError::OriginInvalid(origin) => {
                tr_cred_n(locale, CredKey::ErrOriginInvalid, origin)
            }
            FormError::UsernameMissing => t(CredKey::ErrUsernameMissing),
            FormError::PasswordMissing => t(CredKey::ErrPasswordMissing),
            FormError::PasswordInvalid => t(CredKey::ErrPasswordInvalid),
            FormError::TotpInvalid => t(CredKey::ErrTotpInvalid),
            FormError::NotFound(name) => {
                format!("CREDENTIAL_NOT_FOUND: {name}")
            }
            FormError::Other(message) => message.clone(),
        }
    }
}

fn password_ok(password: &str) -> bool {
    password.trim().len() >= MIN_SECRET_BYTES
        && password.len() <= MAX_SECRET_BYTES
        && !password.chars().any(char::is_control)
}

/// The credential to store from the form and the current vault: an add needs a free
/// name and a password; an edit keeps the stored password, TOTP and recipe unless the
/// form replaces (or removes) them.
pub fn build(form: &Form, vault: &CredentialVault) -> Result<Credential, FormError> {
    let name = form.name.trim();
    let existing = match &form.mode {
        FormMode::Add => {
            validate_credential_name(name).map_err(|_| FormError::NameInvalid)?;
            if vault.get(name).is_some() {
                return Err(FormError::NameTaken);
            }
            None
        }
        FormMode::Edit(stored) => Some(
            vault
                .get(stored)
                .ok_or_else(|| FormError::NotFound(stored.clone()))?,
        ),
    };
    let name = existing.map_or(name, |c| c.name.as_str()).to_owned();
    let origins = form.origin_list();
    if origins.is_empty() {
        return Err(FormError::OriginsMissing);
    }
    for origin in &origins {
        OriginPattern::parse(origin).map_err(|_| FormError::OriginInvalid(origin.clone()))?;
    }
    let username = form.username.trim();
    if username.is_empty() {
        return Err(FormError::UsernameMissing);
    }
    let password = if !form.password.is_empty() {
        if !password_ok(&form.password) {
            return Err(FormError::PasswordInvalid);
        }
        SecretText::new(form.password.as_str())
    } else if let Some(existing) = existing {
        existing.password.clone()
    } else {
        return Err(FormError::PasswordMissing);
    };
    let stored_totp = existing.and_then(|c| c.totp.clone());
    let totp = if !form.totp_secret.trim().is_empty() {
        let mut config = stored_totp.unwrap_or(TotpConfig {
            secret: SecretText::default(),
            algorithm: TotpAlgorithm::default(),
            digits: nautaz_protocol::DEFAULT_TOTP_DIGITS,
            period: nautaz_protocol::DEFAULT_TOTP_PERIOD,
        });
        config.secret = SecretText::new(form.totp_secret.trim());
        config.validate().map_err(|_| FormError::TotpInvalid)?;
        Some(config)
    } else if form.remove_totp {
        None
    } else {
        stored_totp
    };
    let note = Some(form.note.trim().to_owned()).filter(|n| !n.is_empty());
    let mut credential = Credential {
        name,
        origins,
        username: username.to_owned(),
        password,
        totp,
        recipe: existing.and_then(|c| c.recipe.clone()),
        note,
    };
    credential
        .validate()
        .map_err(|e| FormError::Other(e.message))?;
    credential
        .normalize_origins()
        .map_err(|e| FormError::Other(e.message))?;
    Ok(credential)
}

/// The panel chip of the space's latest sign-in with a stored credential.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginChip {
    pub label: String,
    pub tooltip: String,
    pub verified: bool,
}

/// «Sesión: <name>» (or «Sin verificar: <name>»), with the origin, the result and when.
pub fn chip(locale: Locale, session: Option<&CredentialSession>, now_ms: u64) -> Option<LoginChip> {
    let session = session?;
    let label = tr_cred_n(
        locale,
        if session.verified {
            CredKey::ChipVerified
        } else {
            CredKey::ChipUnverified
        },
        &session.credential,
    );
    let tooltip = [
        tr_cred_n(locale, CredKey::ChipTooltip, &session.credential),
        tr_cred_n(locale, CredKey::TooltipOrigin, &session.origin),
        tr_cred(
            locale,
            if session.verified {
                CredKey::TooltipVerified
            } else {
                CredKey::TooltipUnverified
            },
        )
        .to_owned(),
        crate::supervision_model::age(locale, now_ms, session.at_ms),
    ]
    .join("\n");
    Some(LoginChip {
        label,
        tooltip,
        verified: session.verified,
    })
}

/// The space menu entry: what pressing it does, and the new policy value it sends.
pub fn menu_toggle(locale: Locale, allowed: bool) -> (&'static str, bool) {
    if allowed {
        (tr_cred(locale, CredKey::MenuDeny), false)
    } else {
        (tr_cred(locale, CredKey::MenuAllow), true)
    }
}

/// `policy` parameters of the toggle (the person's own action, `source:"ui"`).
pub fn policy_params(space: &str, allow: bool) -> Value {
    json!({"space": space, "credentials": if allow { "allow" } else { "deny" }})
}

/// Summary and detail of a `login` activity row (names and codes only).
pub fn activity_row(
    locale: Locale,
    credential: &str,
    origin: Option<&str>,
    verified: bool,
    code: Option<&str>,
) -> (String, String) {
    let summary = match origin {
        Some(origin) if !origin.is_empty() => format!("{credential} · {origin}"),
        _ => credential.to_owned(),
    };
    let detail = if verified {
        tr_cred(locale, CredKey::ActivityVerified).to_owned()
    } else {
        match code {
            Some(code) => code.to_owned(),
            None => tr_cred(locale, CredKey::ActivityNotVerified).to_owned(),
        }
    };
    (summary, detail)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PASSWORD: &str = "s3cret-Pa55";
    const TOTP: &str = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";

    fn stored() -> Credential {
        Credential {
            name: "staging-admin".into(),
            origins: vec!["https://staging.example.com".into()],
            username: "admin@example.com".into(),
            password: SecretText::new(PASSWORD),
            totp: Some(TotpConfig {
                secret: SecretText::new(TOTP),
                algorithm: TotpAlgorithm::Sha256,
                digits: 8,
                period: 60,
            }),
            recipe: Some(nautaz_protocol::LoginRecipe {
                password: nautaz_protocol::Locator {
                    selector: Some("#pw".into()),
                    ..Default::default()
                },
                ..Default::default()
            }),
            note: Some("QA team".into()),
        }
    }

    fn vault() -> CredentialVault {
        let mut vault = CredentialVault::default();
        vault.upsert(stored()).unwrap();
        vault
    }

    fn add_form() -> Form {
        let mut form = Form::add();
        form.name = "local-user".into();
        form.origins = "http://localhost:4200\n https://*.example.com ,".into();
        form.username = "user".into();
        form.password = "hunter22".into();
        form
    }

    #[test]
    fn spec052_rows_show_names_origins_flags_and_last_use_never_values() {
        let mut last = BTreeMap::new();
        last.insert("staging-admin".to_owned(), 1_000);
        let rows = rows(&vault(), &last);
        assert_eq!(
            rows,
            [CredentialRow {
                name: "staging-admin".into(),
                origins: vec!["https://staging.example.com".into()],
                totp: true,
                recipe: true,
                last_used: Some(1_000),
            }]
        );
        let detail = row_detail(Locale::Es, &rows[0], 181_000);
        assert_eq!(detail, "TOTP: sí · Receta: sí · Último uso: hace 3 min");
        let never = CredentialRow {
            last_used: None,
            totp: false,
            ..rows[0].clone()
        };
        assert_eq!(
            row_detail(Locale::En, &never, 0),
            "TOTP: no · Recipe: yes · Never used"
        );
        for text in [detail, format!("{rows:?}")] {
            assert!(!text.contains(PASSWORD) && !text.contains(TOTP));
            assert!(!text.contains("admin@example.com"));
        }
    }

    #[test]
    fn spec052_edit_form_is_seeded_without_secrets() {
        let form = Form::edit(&stored());
        assert_eq!(form.mode, FormMode::Edit("staging-admin".into()));
        assert_eq!(form.origins, "https://staging.example.com");
        assert_eq!(form.username, "admin@example.com");
        assert!(form.password.is_empty() && form.totp_secret.is_empty());
        assert!(form.has_totp && form.has_recipe);
        assert_eq!(form.note, "QA team");
        // Ready without typing a password: the stored one stays.
        assert!(form.ready());
        let debug = format!("{form:?}");
        assert!(!debug.contains(PASSWORD));
    }

    #[test]
    fn spec052_form_report_never_carries_values() {
        let mut form = add_form();
        form.totp_secret = TOTP.into();
        let report = form.report(Locale::Es, None).to_string();
        assert!(!report.contains("hunter22") && !report.contains(TOTP));
        assert!(!report.contains("\"user\""));
        let report = form.report(Locale::Es, None);
        assert_eq!(report["passwordSet"], true);
        assert_eq!(report["totpSet"], true);
        assert_eq!(report["usernameSet"], true);
        assert_eq!(
            report["origins"],
            json!(["http://localhost:4200", "https://*.example.com"])
        );
        assert_eq!(report["mode"], "add");
        assert_eq!(report["ready"], true);
    }

    #[test]
    fn spec052_add_builds_a_normalized_credential() {
        let credential = build(&add_form(), &vault()).unwrap();
        assert_eq!(credential.name, "local-user");
        assert_eq!(
            credential.origins,
            ["http://localhost:4200", "https://*.example.com"]
        );
        assert_eq!(credential.password.expose(), "hunter22");
        assert!(credential.totp.is_none() && credential.recipe.is_none());
        assert!(credential.note.is_none());
    }

    #[test]
    fn spec052_add_rejects_bad_input_with_a_reason() {
        type Change = Box<dyn Fn(&mut Form)>;
        let cases: Vec<(Change, FormError)> = vec![
            (
                Box::new(|f| f.name = "Bad Name".into()),
                FormError::NameInvalid,
            ),
            (
                Box::new(|f| f.name = "staging-admin".into()),
                FormError::NameTaken,
            ),
            (
                Box::new(|f| f.origins = " \n".into()),
                FormError::OriginsMissing,
            ),
            (
                Box::new(|f| f.origins = "*".into()),
                FormError::OriginInvalid("*".into()),
            ),
            (
                Box::new(|f| f.origins = "ftp://example.com".into()),
                FormError::OriginInvalid("ftp://example.com".into()),
            ),
            (
                Box::new(|f| f.username = "  ".into()),
                FormError::UsernameMissing,
            ),
            (Box::new(|f| f.password.clear()), FormError::PasswordMissing),
            (
                Box::new(|f| f.password = "ab".into()),
                FormError::PasswordInvalid,
            ),
            (
                Box::new(|f| f.password = "abc\u{7}def".into()),
                FormError::PasswordInvalid,
            ),
            (
                Box::new(|f| f.totp_secret = "not base32!".into()),
                FormError::TotpInvalid,
            ),
            (
                Box::new(|f| f.totp_secret = "GEZDG".into()),
                FormError::TotpInvalid,
            ),
        ];
        for (change, expected) in cases {
            let mut form = add_form();
            change(&mut form);
            assert_eq!(build(&form, &vault()).unwrap_err(), expected);
        }
        // Errors are translated and never echo a secret.
        let mut form = add_form();
        form.password = "ab".into();
        let text = build(&form, &vault()).unwrap_err().text(Locale::Es);
        assert!(text.contains("4096") && !text.contains("ab\""));
    }

    #[test]
    fn spec052_edit_keeps_the_stored_password_totp_and_recipe_unless_replaced() {
        let mut form = Form::edit(&stored());
        form.origins = "https://staging.example.com\nhttps://qa.example.com".into();
        form.note.clear();
        let edited = build(&form, &vault()).unwrap();
        assert_eq!(edited.password.expose(), PASSWORD);
        let totp = edited.totp.as_ref().unwrap();
        assert_eq!(totp.secret.expose(), TOTP);
        assert_eq!((totp.digits, totp.period), (8, 60));
        assert!(edited.recipe.is_some());
        assert_eq!(edited.origins.len(), 2);
        assert!(edited.note.is_none());

        // A typed password replaces; a typed TOTP secret keeps the tuning.
        form.password = "new-password".into();
        form.totp_secret = "JBSWY3DPEHPK3PXPJBSWY3DPEHPK3PXP".into();
        let edited = build(&form, &vault()).unwrap();
        assert_eq!(edited.password.expose(), "new-password");
        let totp = edited.totp.unwrap();
        assert_eq!(totp.secret.expose(), "JBSWY3DPEHPK3PXPJBSWY3DPEHPK3PXP");
        assert_eq!(totp.algorithm, TotpAlgorithm::Sha256);

        // Removing the TOTP.
        let mut form = Form::edit(&stored());
        form.remove_totp = true;
        assert!(build(&form, &vault()).unwrap().totp.is_none());

        // The name of an edit never changes, and a vanished credential is reported.
        let mut form = Form::edit(&stored());
        form.name = "other".into();
        assert_eq!(build(&form, &vault()).unwrap().name, "staging-admin");
        assert_eq!(
            build(&form, &CredentialVault::default()).unwrap_err(),
            FormError::NotFound("staging-admin".into())
        );
    }

    #[test]
    fn spec052_ready_needs_the_required_fields() {
        assert!(add_form().ready());
        let mut form = add_form();
        form.password.clear();
        assert!(!form.ready());
        let mut form = add_form();
        form.origins = ",".into();
        assert!(!form.ready());
        assert!(!Form::add().ready());
    }

    #[test]
    fn spec052_wipe_clears_the_typed_secrets() {
        let mut form = add_form();
        form.totp_secret = TOTP.into();
        form.wipe_secrets();
        assert!(form.password.is_empty() && form.totp_secret.is_empty());
        assert_eq!(form.username, "user");
    }

    #[test]
    fn spec052_chip_names_the_credential_and_the_result() {
        assert_eq!(chip(Locale::Es, None, 0), None);
        let session = CredentialSession {
            credential: "staging-admin".into(),
            origin: "https://staging.example.com".into(),
            verified: true,
            at_ms: 0,
        };
        let c = chip(Locale::Es, Some(&session), 30_000).unwrap();
        assert_eq!(c.label, "Sesión: staging-admin");
        assert!(c.verified);
        assert_eq!(
            c.tooltip,
            "Inicio de sesión con la credencial guardada «staging-admin»\nOrigen: https://staging.example.com\nVerificado: se cumplió la condición de éxito\nhace 30 s"
        );
        let unverified = CredentialSession {
            verified: false,
            ..session
        };
        let c = chip(Locale::En, Some(&unverified), 0).unwrap();
        assert_eq!(c.label, "Unverified: staging-admin");
        assert!(c.tooltip.contains("did not hold"));
    }

    #[test]
    fn spec052_menu_toggle_sends_the_opposite_policy() {
        assert_eq!(
            menu_toggle(Locale::Es, false),
            ("Permitir iniciar sesión con credenciales", true)
        );
        assert_eq!(
            menu_toggle(Locale::En, true),
            ("Stop allowing credentials", false)
        );
        assert_eq!(
            policy_params("s1", true),
            json!({"space": "s1", "credentials": "allow"})
        );
        assert_eq!(policy_params("s1", false)["credentials"], "deny");
    }

    #[test]
    fn spec052_activity_rows_read_name_origin_and_result() {
        assert_eq!(
            activity_row(
                Locale::Es,
                "staging-admin",
                Some("https://staging.example.com"),
                true,
                None
            ),
            (
                "staging-admin · https://staging.example.com".to_owned(),
                "verificado".to_owned()
            )
        );
        assert_eq!(
            activity_row(Locale::En, "a", None, false, Some("LOGIN_NOT_VERIFIED")),
            ("a".to_owned(), "LOGIN_NOT_VERIFIED".to_owned())
        );
        assert_eq!(
            activity_row(Locale::En, "a", Some(""), false, None).1,
            "unverified"
        );
    }
}
