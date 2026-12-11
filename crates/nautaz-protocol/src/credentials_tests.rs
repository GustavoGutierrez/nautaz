//! Spec 052 (C01, C03–C06, C08–C10): tests of the credential model, its validation,
//! the list view, origin binding, login form detection, the `login` result, the TOTP
//! parameters and the `credentials` policy.

use super::*;
use serde_json::{Value, json};

fn credential(value: Value) -> Result<Credential, CommandError> {
    let credential: Credential = serde_json::from_value(value)
        .map_err(|error| CommandError::invalid_argument(error.to_string()))?;
    credential.validate()?;
    Ok(credential)
}

fn staging() -> Credential {
    credential(json!({
        "name": "staging-admin",
        "origins": ["https://staging.example.com", "http://localhost:4200"],
        "username": "admin@example.com",
        "password": "s3cret-Pa55",
    }))
    .unwrap()
}

// ---- C01: name, origins, values, recipe ----

#[test]
fn c01_name_is_lowercase_digits_dashes_up_to_64() {
    for ok in ["a", "staging-admin", "qa-2", &"a".repeat(64)] {
        validate_credential_name(ok).unwrap_or_else(|e| panic!("{ok}: {}", e.message));
    }
    for bad in [
        "",
        "Staging",
        "staging_admin",
        "staging admin",
        "café",
        "a/b",
        "../x",
        &"a".repeat(65),
    ] {
        assert_eq!(
            validate_credential_name(bad).unwrap_err().code,
            "INVALID_ARGUMENT",
            "{bad}"
        );
    }
}

#[test]
fn c01_origins_are_mandatory_http_or_https() {
    let base = |origins: Value| {
        credential(json!({"name":"x","origins":origins,"username":"u","password":"pass1"}))
    };
    assert!(base(json!([])).is_err(), "at least one origin");
    for bad in [
        "ftp://example.com",
        "file:///etc/passwd",
        "javascript:alert(1)",
        "example.com",
        "https://",
        "https://example.com/login",
        "https://example.com?x=1",
        "https://user:pw@example.com",
        "*",
        "https://*",
        "https://*.com",
        "https://*.*.example.com",
        "https://a.*.example.com",
        "https://*example.com",
        "*://example.com",
    ] {
        let error = base(json!([bad])).unwrap_err();
        assert_eq!(error.code, "INVALID_ARGUMENT", "{bad}: {}", error.message);
    }
    for ok in [
        "https://staging.example.com",
        "http://localhost:4200",
        "https://*.example.com",
        "http://127.0.0.1:8080",
        "https://staging.example.com/",
        "HTTPS://Staging.Example.com",
    ] {
        base(json!([ok])).unwrap_or_else(|e| panic!("{ok}: {}", e.message));
    }
}

#[test]
fn c01_origin_pattern_normalizes_case_slash_and_default_port() {
    let pattern = OriginPattern::parse("HTTPS://Staging.Example.com:443/").unwrap();
    assert_eq!(pattern.to_string(), "https://staging.example.com");
    let pattern = OriginPattern::parse("http://localhost:80").unwrap();
    assert_eq!(pattern.to_string(), "http://localhost");
    let pattern = OriginPattern::parse("https://*.example.com:8443").unwrap();
    assert_eq!(pattern.to_string(), "https://*.example.com:8443");
}

#[test]
fn c01_values_are_bounded_and_password_long_enough_to_redact() {
    let with = |extra: Value| {
        let mut value =
            json!({"name":"x","origins":["https://a.test"],"username":"u","password":"pass1"});
        for (key, v) in extra.as_object().unwrap() {
            value[key] = v.clone();
        }
        credential(value)
    };
    with(json!({})).unwrap();
    // SecretValues ignores values shorter than MIN_SECRET_BYTES: they could not be redacted.
    assert!(with(json!({"password":"abc"})).is_err());
    assert!(with(json!({"password":"   abc  "})).is_err());
    assert!(with(json!({"password":"a".repeat(MAX_SECRET_BYTES + 1)})).is_err());
    assert!(with(json!({"username":""})).is_err());
    assert!(with(json!({"username":"a\nb"})).is_err());
    assert!(with(json!({"note":"n".repeat(MAX_CREDENTIAL_NOTE_CHARS + 1)})).is_err());
    with(json!({"note":"cuenta de QA"})).unwrap();
    assert!(with(json!({"extra":1})).is_err(), "unknown fields rejected");
}

#[test]
fn c01_recipe_needs_locators_without_refs_and_one_success_condition() {
    let with_recipe = |recipe: Value| {
        credential(
            json!({"name":"x","origins":["https://a.test"],"username":"u",
            "password":"pass1","recipe":recipe}),
        )
    };
    let full = with_recipe(json!({
        "username": {"role":"textbox","name":"Email"},
        "next": {"role":"button","name":"Next"},
        "password": {"selector":"#password"},
        "submit": {"role":"button","name":"Sign in"},
        "totp": {"selector":"input[name=otp]"},
        "success": {"url":"/dashboard"}
    }))
    .unwrap();
    let recipe = full.recipe.as_ref().unwrap();
    assert!(recipe.next.is_some() && recipe.totp.is_some());
    with_recipe(json!({"password":{"selector":"#p"},"success":{"text":"Welcome"}})).unwrap();
    with_recipe(json!({"password":{"selector":"#p"},
        "success":{"expect":{"kind":"url","url":"/home","match":"contains"}}}))
    .unwrap();
    with_recipe(json!({"password":{"selector":"#p"}})).unwrap();
    // A recipe always locates the password field.
    assert!(with_recipe(json!({"username":{"selector":"#u"}})).is_err());
    // Refs die with the page: a stored recipe cannot use them.
    assert!(with_recipe(json!({"password":{"ref":"r3"}})).is_err());
    // Exactly one success condition.
    assert!(
        with_recipe(json!({"password":{"selector":"#p"},"success":{"url":"/a","text":"b"}}))
            .is_err()
    );
    assert!(with_recipe(json!({"password":{"selector":"#p"},"success":{}})).is_err());
    // A screenshot assertion writes files: not a success condition.
    assert!(
        with_recipe(json!({"password":{"selector":"#p"},
            "success":{"expect":{"kind":"screenshot","baseline":"x"}}}))
        .is_err()
    );
    // An empty locator is rejected.
    assert!(with_recipe(json!({"password":{"selector":"  "}})).is_err());
    // An invalid locator is rejected (two strategies).
    assert!(with_recipe(json!({"password":{"selector":"#p","text":"x"}})).is_err());
}

#[test]
fn c01_vault_names_are_unique_and_bounded() {
    let mut vault = CredentialVault::default();
    vault.upsert(staging()).unwrap();
    assert_eq!(vault.credentials.len(), 1);
    // upsert replaces by name.
    let mut changed = staging();
    changed.username = "other".into();
    vault.upsert(changed).unwrap();
    assert_eq!(vault.credentials.len(), 1);
    assert_eq!(vault.get("staging-admin").unwrap().username, "other");
    let doubled = CredentialVault {
        credentials: vec![staging(), staging()],
    };
    assert!(doubled.validate().is_err());
    assert!(vault.remove("staging-admin"));
    assert!(!vault.remove("staging-admin"));
}

#[test]
fn c01_vault_document_round_trips() {
    let mut vault = CredentialVault::default();
    vault.upsert(staging()).unwrap();
    let bytes = vault.to_bytes();
    let back = parse_credential_vault(&bytes).unwrap();
    assert_eq!(
        back.get("staging-admin").unwrap().password.expose(),
        "s3cret-Pa55"
    );
    assert_eq!(
        parse_credential_vault(b"{}").unwrap_err().code,
        "CREDENTIALS_FILE_INVALID"
    );
    assert_eq!(
        parse_credential_vault(b"not json").unwrap_err().code,
        "CREDENTIALS_FILE_INVALID"
    );
}

#[test]
fn c01_debug_never_shows_values() {
    let mut credential = staging();
    credential.totp = Some(TotpConfig {
        secret: SecretText::new("GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ"),
        algorithm: TotpAlgorithm::Sha1,
        digits: 6,
        period: 30,
    });
    let debug = format!("{credential:?}");
    for value in ["s3cret-Pa55", "admin@example.com", "GEZDGNBV"] {
        assert!(!debug.contains(value), "{debug}");
    }
    assert!(debug.contains("staging-admin"));
}

// ---- C04: list view ----

#[test]
fn c04_list_view_has_no_values() {
    let mut vault = CredentialVault::default();
    let mut with_extras = staging();
    with_extras.totp = Some(TotpConfig {
        secret: SecretText::new("GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ"),
        algorithm: TotpAlgorithm::Sha1,
        digits: 6,
        period: 30,
    });
    with_extras.note = Some("cuenta de QA".into());
    vault.upsert(with_extras).unwrap();
    let usage =
        std::collections::BTreeMap::from([("staging-admin".to_string(), 1_700_000_000_000)]);
    let view = credentials_list_view(&vault, &usage);
    let item = &view["credentials"][0];
    assert_eq!(item["name"], "staging-admin");
    assert_eq!(
        item["origins"],
        json!(["https://staging.example.com", "http://localhost:4200"])
    );
    assert_eq!(item["totp"], true);
    assert_eq!(item["recipe"], false);
    assert_eq!(item["lastUsedMs"], 1_700_000_000_000u64);
    assert!(item.get("note").is_none(), "the note stays with the user");
    let text = view.to_string();
    for value in [
        "s3cret-Pa55",
        "admin@example.com",
        "GEZDGNBV",
        "username",
        "password",
        "cuenta de QA",
    ] {
        assert!(!text.contains(value), "{value} in {text}");
    }
    assert_eq!(view["count"], 1);
}

// ---- C03: management is CLI-only ----

#[test]
fn c03_only_list_is_a_daemon_action() {
    assert_eq!(CREDENTIALS_DAEMON_ACTIONS, ["list"]);
    for action in [
        "add", "edit", "remove", "set", "delete", "get", "export", "reveal",
    ] {
        assert!(!credentials_action_over_daemon(action), "{action}");
        let command: Command =
            serde_json::from_value(json!({"method":"credentials","params":{"action":action}}))
                .unwrap();
        let error = command.validate().unwrap_err();
        assert_eq!(error.code, "INVALID_ARGUMENT", "{action}");
        assert!(
            error.message.contains("nautaz credentials"),
            "{}",
            error.message
        );
    }
    let list: Command =
        serde_json::from_value(json!({"method":"credentials","params":{"action":"list"}})).unwrap();
    list.validate().unwrap();
    assert!(!list.requires_lease());
    // Nothing else can carry a value into the vault.
    for params in [
        json!({"action":"list","password":"x"}),
        json!({"action":"list","name":"x"}),
    ] {
        assert!(
            serde_json::from_value::<Command>(json!({"method":"credentials","params":params}))
                .is_err()
        );
    }
    for method in [
        "credentials.add",
        "credentials.edit",
        "credentials.remove",
        "credentialAdd",
    ] {
        assert!(
            serde_json::from_value::<Command>(json!({"method":method,"params":{}})).is_err(),
            "{method}"
        );
    }
}

#[test]
fn c03_plan_steps_cannot_manage_the_vault() {
    for step in [
        json!({"op":"credentials","action":"add"}),
        json!({"op":"credentials","action":"list"}),
    ] {
        assert!(
            serde_json::from_value::<PlanStep>(step.clone()).is_err(),
            "{step}"
        );
    }
}

// ---- C06: origin binding ----

#[test]
fn c06_exact_origin_matches_with_default_ports() {
    let pattern = OriginPattern::parse("https://staging.example.com").unwrap();
    assert!(pattern.matches("https://staging.example.com"));
    assert!(pattern.matches("https://staging.example.com:443"));
    assert!(pattern.matches("https://STAGING.example.com"));
    assert!(!pattern.matches("https://staging.example.com:8443"));
    assert!(!pattern.matches("https://example.com"));
    assert!(!pattern.matches("https://evil-staging.example.com"));
    assert!(!pattern.matches("https://staging.example.com.attacker.test"));
    let local = OriginPattern::parse("http://localhost:4200").unwrap();
    assert!(local.matches("http://localhost:4200"));
    assert!(!local.matches("http://localhost:4201"));
    assert!(!local.matches("http://localhost"));
    // Opaque and non-HTTP origins never match.
    assert!(!pattern.matches("null"));
    assert!(!pattern.matches("about:blank"));
    assert!(!pattern.matches("data:text/html,x"));
}

#[test]
fn c06_scheme_mismatch_never_matches() {
    let https = OriginPattern::parse("https://staging.example.com").unwrap();
    assert!(!https.matches("http://staging.example.com"));
    let http = OriginPattern::parse("http://staging.example.com").unwrap();
    assert!(!http.matches("https://staging.example.com"));
}

#[test]
fn c06_wildcard_matches_exactly_one_subdomain_label() {
    let pattern = OriginPattern::parse("https://*.example.com").unwrap();
    assert!(pattern.matches("https://staging.example.com"));
    assert!(pattern.matches("https://qa-2.example.com"));
    assert!(!pattern.matches("https://example.com"));
    assert!(!pattern.matches("https://a.b.example.com"));
    assert!(!pattern.matches("https://staging.example.com.evil.test"));
    assert!(!pattern.matches("https://staging-example.com"));
    assert!(!pattern.matches("http://staging.example.com"));
    assert!(!pattern.matches("https://staging.example.com:8443"));
}

#[test]
fn c06_field_frame_and_top_document_must_be_listed() {
    let credential = staging();
    // The field in the top document of staging.
    let matched = check_credential_origin(
        &credential,
        "https://staging.example.com",
        "https://staging.example.com",
    )
    .unwrap();
    assert_eq!(matched, "https://staging.example.com");
    // A foreign site.
    let error = check_credential_origin(
        &credential,
        "https://attacker.test",
        "https://attacker.test",
    )
    .unwrap_err();
    assert_eq!(error.code, "CREDENTIAL_ORIGIN_MISMATCH");
    assert_eq!(
        error.details.as_ref().unwrap()["credential"],
        "staging-admin"
    );
    assert_eq!(
        error.details.as_ref().unwrap()["origin"],
        "https://attacker.test"
    );
    // A foreign iframe inside staging.
    let error = check_credential_origin(
        &credential,
        "https://ads.attacker.test",
        "https://staging.example.com",
    )
    .unwrap_err();
    assert_eq!(error.code, "CREDENTIAL_ORIGIN_MISMATCH");
    assert_eq!(error.details.as_ref().unwrap()["frame"], "field");
    // Staging framed by a foreign page.
    let error = check_credential_origin(
        &credential,
        "https://staging.example.com",
        "https://attacker.test",
    )
    .unwrap_err();
    assert_eq!(error.code, "CREDENTIAL_ORIGIN_MISMATCH");
    assert_eq!(error.details.as_ref().unwrap()["frame"], "top");
    // An iframe whose origin is listed is fine (SSO widget of a listed origin).
    check_credential_origin(
        &credential,
        "http://localhost:4200",
        "https://staging.example.com",
    )
    .unwrap();
    // The mismatch message never carries a value.
    assert!(!error.message.contains("s3cret"));
}

// ---- C05: form detection ----

fn field(reference: &str, kind: &str, order: u32) -> FormField {
    FormField {
        reference: reference.into(),
        input_type: kind.into(),
        order,
        visible: true,
        ..FormField::default()
    }
}

#[test]
fn c05_one_page_form_finds_password_and_previous_username() {
    let mut user = field("r1", "text", 1);
    user.autocomplete = Some("username".into());
    let fields = vec![
        field("r0", "search", 0),
        user,
        field("r2", "password", 2),
        field("r3", "checkbox", 3),
    ];
    let form = detect_login_form(&fields).unwrap();
    assert_eq!(
        form,
        DetectedLoginForm {
            username: Some("r1".into()),
            password: Some("r2".into()),
        }
    );
    assert_eq!(form.step(), LoginFormStep::Complete);
}

#[test]
fn c05_username_by_email_type_then_previous_text_input() {
    let fields = vec![field("r1", "email", 1), field("r2", "password", 2)];
    assert_eq!(
        detect_login_form(&fields).unwrap().username.as_deref(),
        Some("r1")
    );
    // Without autocomplete or email, the text input right before the password.
    let fields = vec![
        field("r1", "text", 1),
        field("r5", "text", 5),
        field("r6", "password", 6),
    ];
    assert_eq!(
        detect_login_form(&fields).unwrap().username.as_deref(),
        Some("r5")
    );
    // `autocomplete="username"` wins over a closer text input.
    let mut user = field("r1", "text", 1);
    user.autocomplete = Some("email username".into());
    let fields = vec![user, field("r5", "text", 5), field("r6", "password", 6)];
    assert_eq!(
        detect_login_form(&fields).unwrap().username.as_deref(),
        Some("r1")
    );
    // A field after the password is never the username.
    let fields = vec![field("r6", "password", 6), field("r7", "email", 7)];
    let form = detect_login_form(&fields).unwrap();
    assert_eq!(form.username, None);
    assert_eq!(form.step(), LoginFormStep::PasswordOnly);
}

#[test]
fn c05_hidden_fields_are_ignored() {
    let mut hidden = field("r9", "password", 9);
    hidden.visible = false;
    let fields = vec![field("r1", "email", 1), field("r2", "password", 2), hidden];
    assert_eq!(
        detect_login_form(&fields).unwrap().password.as_deref(),
        Some("r2")
    );
}

#[test]
fn c05_two_step_page_with_only_the_username() {
    let mut user = field("r1", "email", 1);
    user.autocomplete = Some("username".into());
    let form = detect_login_form(&[field("r0", "search", 0), user]).unwrap();
    assert_eq!(
        form,
        DetectedLoginForm {
            username: Some("r1".into()),
            password: None,
        }
    );
    assert_eq!(form.step(), LoginFormStep::UsernameOnly);
    // A lone text input is the username step too.
    let form = detect_login_form(&[field("r4", "text", 4)]).unwrap();
    assert_eq!(form.username.as_deref(), Some("r4"));
}

#[test]
fn c05_ambiguous_forms_fail_with_candidates_and_fill_nothing() {
    // Two visible passwords (a sign-up form next to the login).
    let fields = vec![
        field("r1", "email", 1),
        field("r2", "password", 2),
        field("r3", "password", 3),
    ];
    let error = detect_login_form(&fields).unwrap_err();
    assert_eq!(error.code, "LOGIN_FORM_AMBIGUOUS");
    let details = error.details.unwrap();
    assert_eq!(details["reason"], "multiplePasswords");
    assert_eq!(details["candidates"].as_array().unwrap().len(), 2);
    assert_eq!(details["candidates"][0]["ref"], "r2");
    // ... unless exactly one is the current password.
    let mut current = field("r2", "password", 2);
    current.autocomplete = Some("current-password".into());
    let mut new = field("r3", "password", 3);
    new.autocomplete = Some("new-password".into());
    let form = detect_login_form(&[field("r1", "email", 1), current.clone(), new]).unwrap();
    assert_eq!(form.password.as_deref(), Some("r2"));
    // Two current passwords (two login forms) stay ambiguous.
    let mut other = current.clone();
    other.reference = "r9".into();
    other.order = 9;
    let error = detect_login_form(&[field("r1", "email", 1), current, other]).unwrap_err();
    assert_eq!(error.details.unwrap()["reason"], "multiplePasswords");
    // Two username-marked fields before the password.
    let mut a = field("r1", "text", 1);
    a.autocomplete = Some("username".into());
    let mut b = field("r2", "text", 2);
    b.autocomplete = Some("username".into());
    let error = detect_login_form(&[a, b, field("r3", "password", 3)]).unwrap_err();
    assert_eq!(error.details.unwrap()["reason"], "multipleUsernames");
    // No password and several text inputs: no idea which is the username.
    let error = detect_login_form(&[field("r1", "text", 1), field("r2", "text", 2)]).unwrap_err();
    assert_eq!(error.code, "LOGIN_FORM_AMBIGUOUS");
    assert_eq!(error.details.unwrap()["reason"], "multipleUsernames");
    // Nothing that looks like a login.
    let error = detect_login_form(&[field("r1", "checkbox", 1)]).unwrap_err();
    assert_eq!(error.code, "LOGIN_FORM_AMBIGUOUS");
    assert_eq!(error.details.unwrap()["reason"], "notFound");
}

#[test]
fn c05_form_fields_parse_from_the_probe_json() {
    let fields: Vec<FormField> = serde_json::from_value(json!([
        {"ref":"f1:r2","type":"password","visible":true,"order":3,
         "autocomplete":"current-password","frameId":"f1",
         "frameOrigin":"https://staging.example.com","form":"login","name":"pw","id":"pw",
         "label":"Contraseña"}
    ]))
    .unwrap();
    assert_eq!(fields[0].reference, "f1:r2");
    assert_eq!(
        fields[0].frame_origin.as_deref(),
        Some("https://staging.example.com")
    );
    // Candidates in errors carry no values (the probe never sends them).
    assert!(
        serde_json::from_value::<Vec<FormField>>(json!([
            {"ref":"r1","type":"text","visible":true,"order":0,"value":"secret"}
        ]))
        .is_err()
    );
}

// ---- C08: login result ----

#[test]
fn c08_login_result_shape() {
    let outcome = LoginOutcome {
        credential: "staging-admin".into(),
        origin: "https://staging.example.com".into(),
        steps: vec![
            LoginStep::fill(CredentialField::Username, "r1"),
            LoginStep::fill(CredentialField::Password, "r2"),
            LoginStep::click("r3"),
        ],
        verified: true,
        url: "https://staging.example.com/dashboard".into(),
    };
    assert_eq!(
        outcome.to_json(),
        json!({
            "credential": "staging-admin",
            "origin": "https://staging.example.com",
            "steps": [
                {"action":"fill","field":"username","ref":"r1"},
                {"action":"fill","field":"password","ref":"r2"},
                {"action":"click","ref":"r3"}
            ],
            "verified": true,
            "url": "https://staging.example.com/dashboard"
        })
    );
}

#[test]
fn c08_not_verified_carries_url_and_redacted_page_error() {
    let mut secrets = SecretValues::default();
    secrets.remember("s3cret-Pa55");
    let error = login_not_verified(
        "staging-admin",
        "https://staging.example.com/login?token=abc",
        Some("Wrong password s3cret-Pa55 for admin"),
        &secrets,
    );
    assert_eq!(error.code, "LOGIN_NOT_VERIFIED");
    let details = error.details.unwrap();
    assert_eq!(details["credential"], "staging-admin");
    assert_eq!(details["pageError"], "Wrong password [redacted] for admin");
    assert!(
        !details["url"].as_str().unwrap().contains("abc"),
        "{details}"
    );
    assert!(!error.message.contains("s3cret"));
    let long = "x".repeat(2_000);
    let error = login_not_verified("a", "https://a.test/", Some(&long), &secrets);
    assert!(
        error.details.unwrap()["pageError"]
            .as_str()
            .unwrap()
            .chars()
            .count()
            <= MAX_LOGIN_PAGE_ERROR_CHARS + 1
    );
}

#[test]
fn c08_success_by_url_and_default_rule() {
    assert!(login_success_url_matches(
        "/dashboard",
        "https://a.test/dashboard?x=1"
    ));
    assert!(!login_success_url_matches(
        "/dashboard",
        "https://a.test/login"
    ));
    // Without a success condition: verified only when no password field is left.
    assert!(login_verified_without_condition(false));
    assert!(!login_verified_without_condition(true));
}

// ---- C09: TOTP parameters and base32 ----

#[test]
fn c09_base32_decodes_rfc4648_case_and_spaces() {
    assert_eq!(
        decode_base32("GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ").unwrap(),
        b"12345678901234567890"
    );
    assert_eq!(
        decode_base32("gezd gnbv gy3t qojq gezd gnbv gy3t qojq").unwrap(),
        b"12345678901234567890"
    );
    assert_eq!(decode_base32("MZXW6YQ=").unwrap(), b"foob");
    assert_eq!(decode_base32("MZXW6YTBOI======").unwrap(), b"foobar");
    assert!(decode_base32("MZXW1").is_err(), "1 is not base32");
    assert!(decode_base32("").is_err());
}

#[test]
fn c09_totp_config_defaults_and_bounds() {
    let config: TotpConfig =
        serde_json::from_value(json!({"secret":"GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ"})).unwrap();
    config.validate().unwrap();
    assert_eq!(
        (config.algorithm, config.digits, config.period),
        (TotpAlgorithm::Sha1, 6, 30)
    );
    for bad in [
        json!({"secret":"GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ","digits":5}),
        json!({"secret":"GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ","digits":9}),
        json!({"secret":"GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ","period":0}),
        json!({"secret":"GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ","algorithm":"md5"}),
        json!({"secret":"GEZDGNBV"}),
        json!({"secret":"not base32!"}),
    ] {
        let result = serde_json::from_value::<TotpConfig>(bad.clone())
            .map_err(|e| e.to_string())
            .and_then(|c| c.validate().map_err(|e| e.message));
        assert!(result.is_err(), "{bad}");
    }
    let config: TotpConfig = serde_json::from_value(
        json!({"secret":"GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ","algorithm":"sha512","digits":8,"period":60}),
    )
    .unwrap();
    config.validate().unwrap();
    assert_eq!(config.algorithm, TotpAlgorithm::Sha512);
}

#[test]
fn c09_totp_counter_is_time_over_period() {
    assert_eq!(totp_counter(59, 30), 1);
    assert_eq!(totp_counter(1_111_111_109, 30), 37_037_036);
    assert_eq!(totp_counter(20_000_000_000, 30), 666_666_666);
    assert_eq!(totp_counter(119, 60), 1);
}

#[test]
fn c09_hotp_truncation_follows_rfc4226() {
    // RFC 4226 §5.4 example: the HMAC-SHA-1 value and its dynamic truncation.
    let mac: [u8; 20] = [
        0x1f, 0x86, 0x98, 0x69, 0x0e, 0x02, 0xca, 0x16, 0x61, 0x85, 0x50, 0xef, 0x7f, 0x19, 0xda,
        0x8e, 0x94, 0x5b, 0x55, 0x5a,
    ];
    assert_eq!(hotp_truncate(&mac, 6), "872921");
    assert_eq!(hotp_truncate(&mac, 8), "57872921");
}

// ---- C10: policy ----

#[test]
fn c10_policy_is_deny_by_default_and_parses() {
    assert_eq!(PagePolicies::default().credentials, CredentialsPolicy::Deny);
    assert_eq!(
        CredentialsPolicy::parse("allow").unwrap(),
        CredentialsPolicy::Allow
    );
    assert_eq!(
        CredentialsPolicy::parse("deny").unwrap(),
        CredentialsPolicy::Deny
    );
    assert!(CredentialsPolicy::parse("yes").is_err());
    let error = credentials_allowed(CredentialsPolicy::Deny).unwrap_err();
    assert_eq!(error.code, "POLICY_DENY");
    assert!(
        error.message.contains("nautaz cli policy"),
        "{}",
        error.message
    );
    credentials_allowed(CredentialsPolicy::Allow).unwrap();
    assert_eq!(
        serde_json::to_value(PagePolicies::default()).unwrap()["credentials"],
        "deny"
    );
}

#[test]
fn c10_policy_key_is_never_settable_over_mcp() {
    assert!(MCP_FORBIDDEN_POLICY_KEYS.contains(&"credentials"));
    assert!(!policy_key_allowed_over_mcp("credentials"));
    let command: Command = serde_json::from_value(
        json!({"method":"policy","params":{"space":"s","credentials":"allow"}}),
    )
    .unwrap();
    command.validate().unwrap();
    let bad: Command = serde_json::from_value(
        json!({"method":"policy","params":{"space":"s","credentials":"maybe"}}),
    )
    .unwrap();
    assert!(bad.validate().is_err());
}

// ---- Commands: login, fill {credential}, credentials ----

#[test]
fn c10_login_command_validates_and_needs_a_lease() {
    let command: Command = serde_json::from_value(
        json!({"method":"login","params":{"space":"s","credential":"staging-admin","lease":"L"}}),
    )
    .unwrap();
    command.validate().unwrap();
    assert!(command.requires_lease());
    assert_eq!(command.lease_token(), Some("L"));
    assert_eq!(content_command_space(&command), Some("s"));
    let Command::Login(query) = &command else {
        panic!("login");
    };
    assert!(query.verify());
    assert_eq!(query.timeout_ms(), DEFAULT_LOGIN_TIMEOUT_MS);
    for params in [
        json!({"space":"s","credential":"Bad_Name"}),
        json!({"space":"","credential":"a"}),
        json!({"space":"s","credential":"a","timeoutMs":10}),
        json!({"space":"s","credential":"a","timeoutMs":MAX_LOGIN_TIMEOUT_MS + 1}),
    ] {
        let command: Command =
            serde_json::from_value(json!({"method":"login","params":params})).unwrap();
        assert_eq!(
            command.validate().unwrap_err().code,
            "INVALID_ARGUMENT",
            "{params}"
        );
    }
    // Never a raw value.
    for params in [
        json!({"space":"s","credential":"a","password":"x"}),
        json!({"space":"s","credential":"a","username":"x"}),
    ] {
        assert!(
            serde_json::from_value::<Command>(json!({"method":"login","params":params})).is_err()
        );
    }
}

#[test]
fn c06_fill_by_credential_never_takes_a_raw_value() {
    let ok: Command = serde_json::from_value(json!({"method":"fill","params":
        {"space":"s","credential":"staging-admin","field":"password","ref":"r2"}}))
    .unwrap();
    ok.validate().unwrap();
    assert!(ok.requires_lease());
    let Command::Fill {
        credential,
        field,
        text,
        ..
    } = &ok
    else {
        panic!("fill");
    };
    assert_eq!(credential.as_deref(), Some("staging-admin"));
    assert_eq!(*field, Some(CredentialField::Password));
    assert!(text.is_none());
    for params in [
        // text and credential together
        json!({"space":"s","credential":"a","field":"password","text":"x","ref":"r1"}),
        // credential without field
        json!({"space":"s","credential":"a","ref":"r1"}),
        // field without credential
        json!({"space":"s","field":"password","text":"x"}),
        // neither text nor credential
        json!({"space":"s"}),
        // bad name
        json!({"space":"s","credential":"A","field":"password","ref":"r1"}),
        // a credential is written into an element, never the focused one
        json!({"space":"s","credential":"a","field":"password"}),
    ] {
        let command: Command =
            serde_json::from_value(json!({"method":"fill","params":params})).unwrap();
        assert!(command.validate().is_err(), "{params}");
    }
    assert!(
        serde_json::from_value::<Command>(json!({"method":"fill","params":
            {"space":"s","credential":"a","field":"secret","ref":"r1"}}))
        .is_err()
    );
}

#[test]
fn c04_capability_describes_the_vault() {
    let capability = credentials_capability();
    assert_eq!(capability["actions"], json!(["list"]));
    assert_eq!(capability["policy"]["default"], "deny");
    assert_eq!(capability["policy"]["mcp"], false);
    assert_eq!(capability["format"], CREDENTIALS_FORMAT);
    assert_eq!(
        capability["totp"]["algorithms"],
        json!(["sha1", "sha256", "sha512"])
    );
}

// ---- Phase B: detection bound to the credential (C05/C06), TOTP field (C09) ----

fn framed(reference: &str, kind: &str, order: u32, origin: &str) -> FormField {
    FormField {
        frame_origin: Some(origin.into()),
        ..field(reference, kind, order)
    }
}

#[test]
fn c05_c06_detection_keeps_the_page_form_and_ignores_foreign_frames() {
    let fields = vec![
        framed("r1", "email", 0, "https://staging.example.com"),
        framed("r2", "password", 1, "https://staging.example.com"),
        // A foreign widget with its own password field: never a candidate.
        framed("f1:r1", "text", 2, "https://ads.test"),
        framed("f1:r2", "password", 3, "https://ads.test"),
    ];
    let form =
        detect_login_form_for(&staging(), &fields, "https://staging.example.com/login").unwrap();
    assert_eq!(form.username.as_deref(), Some("r1"));
    assert_eq!(form.password.as_deref(), Some("r2"));
}

#[test]
fn c06_detection_on_a_foreign_page_or_foreign_frame_form_is_a_mismatch() {
    let page = vec![
        framed("r1", "text", 0, "https://attacker.test"),
        framed("r2", "password", 1, "https://attacker.test"),
    ];
    let error = detect_login_form_for(&staging(), &page, "https://attacker.test/").unwrap_err();
    assert_eq!(error.code, "CREDENTIAL_ORIGIN_MISMATCH");
    assert_eq!(error.details.as_ref().unwrap()["frame"], "top");
    // The only login form is inside a foreign iframe of a staging page.
    let framed_only = vec![
        framed("f1:r1", "text", 0, "https://attacker.test"),
        framed("f1:r2", "password", 1, "https://attacker.test"),
    ];
    let error = detect_login_form_for(&staging(), &framed_only, "https://staging.example.com/")
        .unwrap_err();
    assert_eq!(error.code, "CREDENTIAL_ORIGIN_MISMATCH");
    assert_eq!(error.details.as_ref().unwrap()["frame"], "field");
    assert_eq!(
        error.details.as_ref().unwrap()["origin"],
        "https://attacker.test"
    );
    // A field whose frame origin is unknown is foreign too.
    let unknown = vec![field("r1", "text", 0), field("r2", "password", 1)];
    let error =
        detect_login_form_for(&staging(), &unknown, "https://staging.example.com/").unwrap_err();
    assert_eq!(error.code, "CREDENTIAL_ORIGIN_MISMATCH");
    // Nothing at all: still the ambiguity error with notFound.
    let error = detect_login_form_for(&staging(), &[], "https://staging.example.com/").unwrap_err();
    assert_eq!(error.code, "LOGIN_FORM_AMBIGUOUS");
}

#[test]
fn c09_totp_field_is_the_one_visible_code_field_on_an_own_origin() {
    let credential = staging();
    assert_eq!(pick_totp_field(&credential, &[]).unwrap(), None);
    let own = framed("r7", "text", 4, "https://staging.example.com");
    let hidden = FormField {
        visible: false,
        ..framed("r8", "text", 5, "https://staging.example.com")
    };
    let foreign = framed("f1:r1", "text", 6, "https://attacker.test");
    assert_eq!(
        pick_totp_field(&credential, &[own.clone(), hidden, foreign]).unwrap(),
        Some("r7".into())
    );
    let second = framed("r9", "text", 7, "https://staging.example.com");
    let error = pick_totp_field(&credential, &[own, second]).unwrap_err();
    assert_eq!(error.code, "LOGIN_FORM_AMBIGUOUS");
    assert_eq!(error.details.as_ref().unwrap()["reason"], "multipleCodes");
}

// ---- Phase B: status marker (C13), plan steps (C11) ----

#[test]
fn c13_credential_session_is_name_origin_and_result_only() {
    let outcome = LoginOutcome {
        credential: "staging-admin".into(),
        origin: "https://staging.example.com".into(),
        steps: vec![LoginStep::fill(CredentialField::Password, "r2")],
        verified: true,
        url: "https://staging.example.com/home".into(),
    };
    let session = serde_json::to_value(outcome.session(1_700)).unwrap();
    assert_eq!(
        session,
        json!({"credential": "staging-admin", "origin": "https://staging.example.com",
               "verified": true, "atMs": 1_700})
    );
}

#[test]
fn c11_plan_login_step_runs_login_with_the_plan_space_and_lease() {
    let step: PlanStep = serde_json::from_value(
        json!({"op": "login", "credential": "staging-admin", "timeoutMs": 5000, "as": "l"}),
    )
    .unwrap();
    step.validate().unwrap();
    assert_eq!(step.op_name(), "login");
    assert_eq!(step.as_var(), Some("l"));
    assert!(plan_step_has_effects(&step));
    let Command::Login(query) = step.to_command("s1", Some("L"), 60_000).unwrap() else {
        panic!("login step is a login command");
    };
    assert_eq!(query.space, "s1");
    assert_eq!(query.lease.as_deref(), Some("L"));
    assert_eq!(query.credential, "staging-admin");
    assert_eq!(query.timeout_ms(), 5000);
    for bad in [
        json!({"op": "login", "credential": "Not Valid"}),
        json!({"op": "login", "credential": "a", "timeoutMs": 10}),
        json!({"op": "login", "credential": "a", "space": "s"}),
        json!({"op": "login"}),
    ] {
        let parsed = serde_json::from_value::<PlanStep>(bad.clone());
        assert!(
            parsed.is_err() || parsed.unwrap().validate().is_err(),
            "{bad}"
        );
    }
}

#[test]
fn c11_plan_fill_step_takes_a_credential_and_never_both_sources() {
    let step: PlanStep = serde_json::from_value(
        json!({"op": "fill", "ref": "${user}", "credential": "staging-admin", "field": "username"}),
    )
    .unwrap();
    step.validate().unwrap();
    let mut variables = std::collections::BTreeMap::new();
    variables.insert("user".to_string(), "r4".to_string());
    let Command::Fill {
        text,
        credential,
        field,
        reference,
        ..
    } = step
        .interpolate(&variables)
        .unwrap()
        .to_command("s1", None, 60_000)
        .unwrap()
    else {
        panic!("fill step is a fill command");
    };
    assert_eq!(text, None);
    assert_eq!(credential.as_deref(), Some("staging-admin"));
    assert_eq!(field, Some(CredentialField::Username));
    assert_eq!(reference.as_deref(), Some("r4"));
    for bad in [
        json!({"op": "fill", "ref": "r1", "credential": "a", "field": "password", "text": "x"}),
        json!({"op": "fill", "credential": "a", "field": "password"}),
        json!({"op": "fill", "ref": "r1", "credential": "a"}),
    ] {
        let step: PlanStep = serde_json::from_value(bad.clone()).unwrap();
        assert!(step.validate().is_err(), "{bad}");
    }
    // The text form is unchanged.
    let text: PlanStep = serde_json::from_value(json!({"op": "fill", "text": "hola"})).unwrap();
    text.validate().unwrap();
}

// ---- Phase B: evidence, re-execution, promotion and Playwright (C12/C13) ----

fn command_entry(seq: u64, op: &str, args: Value, data: Option<Value>) -> EvidenceEntry {
    EvidenceEntry {
        seq,
        t_ms: seq * 10,
        at_ms: 1_000 + seq,
        kind: "command".into(),
        op: Some(op.into()),
        args: Some(args),
        ok: Some(true),
        code: Some("OK".into()),
        duration_ms: Some(30),
        effects: Some(true),
        navigation_id: Some(2),
        frame: None,
        data,
        snapshot: None,
    }
}

fn login_entry(seq: u64) -> EvidenceEntry {
    command_entry(
        seq,
        "login",
        json!({"space": "s1", "credential": "staging-admin"}),
        Some(
            json!({"credential": "staging-admin", "origin": "https://staging.example.com", "verified": true}),
        ),
    )
}

#[test]
fn c13_evidence_keeps_name_origin_and_result_of_a_login() {
    let result = json!({
        "credential": "staging-admin", "origin": "https://staging.example.com",
        "steps": [{"action": "fill", "field": "password", "ref": "r2"}],
        "verified": true, "url": "https://staging.example.com/home"
    });
    assert_eq!(
        evidence_result_data("login", &result).unwrap(),
        json!({"credential": "staging-admin", "origin": "https://staging.example.com", "verified": true})
    );
    assert!(evidence_command_has_effects("login", &json!({})));
}

#[test]
fn c11_reexecution_replays_login_and_credential_fills_by_name() {
    let fill = command_entry(
        2,
        "fill",
        json!({"space": "s1", "ref": "r4", "credential": "staging-admin", "field": "totp"}),
        None,
    );
    let plan = derive_reexecution_plan(&[login_entry(1), fill]);
    let steps = plan["plan"]["steps"]
        .as_array()
        .or_else(|| plan["steps"].as_array())
        .cloned()
        .unwrap_or_default();
    assert_eq!(
        steps,
        vec![
            json!({"op": "login", "credential": "staging-admin"}),
            json!({"op": "fill", "credential": "staging-admin", "field": "totp", "ref": "r4"}),
        ],
        "{plan}"
    );
    assert_eq!(plan["secrets"], json!([]), "no value to supply again");
}

#[test]
fn c12_promote_turns_a_login_into_the_registry_step() {
    let timeline = json!({"schema": EVIDENCE_SCHEMA, "session": "abcdef12-0000", "space": "s1",
        "startedAt": 1_000, "entries": [
        {"seq": 1, "tMs": 10, "atMs": 1_001, "kind": "command", "op": "navigate",
         "args": {"url": "http://127.0.0.1:8080/login"}, "ok": true, "code": "OK",
         "durationMs": 5, "effects": true, "navigationId": 1},
        serde_json::to_value(login_entry(2)).unwrap(),
        {"seq": 3, "tMs": 30, "atMs": 1_003, "kind": "command", "op": "fill",
         "args": {"ref": "r9", "credential": "staging-admin", "field": "totp"}, "ok": true,
         "code": "OK", "durationMs": 5, "effects": true, "navigationId": 2,
         "data": {"target": {"role": "textbox", "name": "Code", "tag": "input"}}}
    ]});
    let case = promote_case(&timeline, &PromoteOptions::default()).unwrap();
    let en = case_feature(&case, ReportLocale::En);
    assert!(
        en.contains("Given I navigate to \"http://127.0.0.1:8080/login\""),
        "{en}"
    );
    assert!(
        en.contains("And I am logged in as \"staging-admin\""),
        "{en}"
    );
    assert!(
        en.contains("When I fill \"Code\" with the TOTP code of credential \"staging-admin\""),
        "{en}"
    );
    let es = case_feature(&case, ReportLocale::Es);
    assert!(
        es.contains("Y que inicié sesión como \"staging-admin\""),
        "{es}"
    );
    assert!(
        es.contains(
            "completo el campo \"Code\" con el código TOTP de la credencial \"staging-admin\""
        ),
        "{es}"
    );
    assert_eq!(
        case["secrets"],
        json!([]),
        "a credential is never a case secret"
    );
    assert_eq!(
        case["plan"]["steps"][1],
        json!({"op": "login", "credential": "staging-admin"})
    );
    for id in [
        "login",
        "fill.credential.username",
        "fill.credential.password",
        "fill.credential.totp",
    ] {
        assert!(
            CASE_PHRASES.iter().any(|(phrase, ..)| *phrase == id),
            "{id}"
        );
    }
    // The Playwright file never carries a credential: login and the fill are fixme gaps.
    let export = case_playwright(&case);
    assert!(export.fixme, "{}", export.text);
    assert!(
        !export.text.contains("staging-admin\");"),
        "{}",
        export.text
    );
    let reasons: Vec<&str> = export
        .unsupported
        .iter()
        .filter_map(|gap| gap["reason"].as_str())
        .collect();
    assert!(reasons.contains(&"credentialLogin"), "{reasons:?}");
}

#[test]
fn c13_activity_records_login_name_origin_and_result_never_values() {
    let mut log = ActivityLog::default();
    let ok: Result<Value, CommandError> = Ok(json!({
        "credential": "staging-admin", "origin": "https://staging.example.com",
        "steps": [], "verified": true, "url": "https://staging.example.com/home"
    }));
    log.record_login("s1", 10, &ok);
    let failed: Result<Value, CommandError> = Err(login_not_verified(
        "staging-admin",
        "https://staging.example.com/login",
        Some("Wrong password"),
        &SecretValues::default(),
    ));
    log.record_login("s1", 20, &failed);
    let refused: Result<Value, CommandError> = Err(CommandError::new("POLICY_DENY", "off"));
    log.record_login("s1", 30, &refused);
    let query = ActivityQuery::new(None, None, Some(vec!["login".into()])).unwrap();
    let view = log.query("s1", &query);
    let entries = view["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 2, "{view}");
    assert_eq!(entries[0]["kind"], "login");
    assert_eq!(entries[0]["credential"], "staging-admin");
    assert_eq!(entries[0]["origin"], "https://staging.example.com");
    assert_eq!(entries[0]["verified"], true);
    assert_eq!(entries[1]["verified"], false);
    assert_eq!(entries[1]["code"], "LOGIN_NOT_VERIFIED");
    assert!(ACTIVITY_KINDS.contains(&"login"));
}
