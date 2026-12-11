//! Spec 052 (C05–C10, C13): `login` and `fill {credential, field}`.
//!
//! The values of a stored credential only exist in this module and in the keyboard events
//! it sends. Order for every value: `policy credentials` → lease → vault lookup → the
//! field's frame origin and the top-level origin → origin check (C06) → the value becomes
//! a tracked secret of the space (C07) → the same input path as `fill`. Detection,
//! origin rules and the result shape are pure in `nautaz-protocol/src/credentials.rs`.

use super::expect::{bound_cross_origin_frames, expect_dom};
use super::*;
use nautaz_protocol::{
    Credential, CredentialField, CredentialSession, ExpectQuery, FormField, Locator, LoginFormStep,
    LoginOutcome, LoginQuery, LoginRecipe, LoginStep, LoginSuccess, check_credential_origin,
    credential_without_totp, credentials_allowed, detect_login_form_for, frame_id, frame_reference,
    login_not_verified, login_success_url_matches, login_verified_without_condition,
    pick_totp_field,
};
use zeroize::Zeroizing;

/// Between two looks at the page while waiting for the next step or the result.
const LOGIN_POLL: Duration = Duration::from_millis(150);
/// A submit with no navigation is judged only after this long.
const LOGIN_SETTLE: Duration = Duration::from_millis(500);
/// A new page error with the form still there fails the login after this long (or at
/// once after a navigation).
const LOGIN_ERROR_SETTLE: Duration = Duration::from_millis(1_500);
const LOGIN_PROBE_TIMEOUT: Duration = Duration::from_secs(3);

/// The origin of the document that owns a ref (`window.origin`: a sandboxed frame is
/// `null` and never matches).
const FIELD_ORIGIN_BODY: &str = r#"
const el = resolveRef(__REF__, __EXPECT__);
const view = el.ownerDocument ? el.ownerDocument.defaultView : null;
send({ origin: String(view ? view.origin : 'null') });
"#;

const TOP_ORIGIN_BODY: &str = "send({ origin: String(window.origin) });";

/// Inputs that could be part of a login (never their values), one-time-code candidates
/// apart, and the visible error texts of the page.
const FORM_PROBE_BODY: &str = r#"
const skip = new Set(['hidden','submit','button','checkbox','radio','image','reset','file','range','color']);
const otpHint = /one[-_ ]?time|\botp\b|totp|2fa|mfa|verification|authenticator|c[oó]digo|\bcode\b/i;
const formKeys = new Map();
const fields = [];
const otp = [];
let order = 0;
const roots = deepRoots(document);
for (const root of roots) {
  for (const el of root.querySelectorAll('input')) {
    if (fields.length + otp.length >= 200) break;
    const type = (el.getAttribute('type') || 'text').toLowerCase();
    if (skip.has(type) || el.disabled || el.readOnly) continue;
    const view = el.ownerDocument ? el.ownerDocument.defaultView : null;
    const field = {
      ref: refFor(el),
      type,
      visible: isVisible(el),
      order: order++,
      frameOrigin: String(view ? view.origin : 'null')
    };
    const autocomplete = el.getAttribute('autocomplete');
    if (autocomplete) field.autocomplete = autocomplete.slice(0, 100);
    if (el.form) {
      if (!formKeys.has(el.form)) formKeys.set(el.form, 'form' + formKeys.size);
      field.form = formKeys.get(el.form);
    }
    const name = el.getAttribute('name');
    if (name) field.name = name.slice(0, 100);
    if (el.id) field.id = el.id.slice(0, 100);
    const label = nameOf(el);
    if (label) field.label = label.slice(0, 100);
    const hint = [autocomplete, name, el.id, label, el.getAttribute('placeholder')].filter(Boolean).join(' ');
    const code = type !== 'password' && (/one-time-code/i.test(autocomplete || '') || otpHint.test(hint));
    (code ? otp : fields).push(field);
  }
}
const errors = [];
const errorSelector = '[role="alert"],[aria-live="assertive"],.error,.errors,.alert-danger,.alert-error,.form-error,[data-error]';
for (const root of roots) {
  for (const el of root.querySelectorAll(errorSelector)) {
    if (errors.length >= 3) break;
    if (!isVisible(el)) continue;
    const text = String(el.innerText || el.textContent || '').trim();
    if (text && !errors.includes(text)) errors.push(text.slice(0, 600));
  }
}
send({ fields, otp, errors });
"#;

/// What one look at the page found (every frame the probe reaches, plus the bound
/// cross-origin frames).
#[derive(Default)]
struct FormScan {
    fields: Vec<FormField>,
    otp: Vec<FormField>,
    errors: Vec<String>,
}

impl FormScan {
    fn own_password_visible(&self, credential: &Credential) -> bool {
        let Ok(patterns) = credential.origin_patterns() else {
            return false;
        };
        self.fields.iter().any(|field| {
            field.visible
                && field.input_type.eq_ignore_ascii_case("password")
                && field
                    .frame_origin
                    .as_deref()
                    .is_some_and(|origin| patterns.iter().any(|p| p.matches(origin)))
        })
    }
}

fn parse_fields(value: &Value, key: &str) -> Result<Vec<FormField>, CommandError> {
    match value.get(key) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(list) => serde_json::from_value(list.clone()).map_err(|error| {
            CommandError::probe_failed(format!("invalid login form probe {key}: {error}"))
        }),
    }
}

fn scan_frame(page: &Page, frame: &cef::Frame, scan: &mut FormScan, number: Option<u32>) {
    let Ok(value) = run_probe(&page.shared, frame, FORM_PROBE_BODY, LOGIN_PROBE_TIMEOUT) else {
        return;
    };
    if probe_error(&value).is_some() {
        return;
    }
    let base = scan.fields.len() + scan.otp.len();
    let qualify = |mut fields: Vec<FormField>| {
        for field in &mut fields {
            field.order = field.order.saturating_add(base as u32);
            if let Some(number) = number {
                field.reference = frame_reference(number, &field.reference);
                field.frame_id = Some(frame_id(number));
            }
        }
        fields
    };
    if let Ok(fields) = parse_fields(&value, "fields") {
        scan.fields.extend(qualify(fields));
    }
    if let Ok(otp) = parse_fields(&value, "otp") {
        scan.otp.extend(qualify(otp));
    }
    for error in value["errors"].as_array().into_iter().flatten() {
        if let Some(text) = error.as_str() {
            scan.errors.push(text.to_string());
        }
    }
}

fn scan_form(page: &Page, tried: &mut Option<Vec<u32>>) -> Result<FormScan, CommandError> {
    let main = page.browser.main_frame().ok_or("Missing frame")?;
    let mut scan = FormScan::default();
    scan_frame(page, &main, &mut scan, None);
    // C06: fields of cross-origin frames are seen (and then refused unless listed).
    for number in bound_cross_origin_frames(page, tried) {
        if let Ok(frame) = frame_by_number(page, number) {
            scan_frame(page, &frame, &mut scan, Some(number));
        }
    }
    Ok(scan)
}

fn probe_origin(page: &Page, frame: &cef::Frame, body: &str) -> Result<String, CommandError> {
    let value = run_probe(&page.shared, frame, body, LOGIN_PROBE_TIMEOUT)?;
    if let Some(error) = probe_error(&value) {
        return Err(error);
    }
    Ok(value["origin"].as_str().unwrap_or("null").to_string())
}

/// The origin of the document that owns `reference` and the top-level origin.
fn field_origins(
    page: &Page,
    reference: &str,
    revision: Option<u64>,
) -> Result<(String, String), CommandError> {
    check_ref(page, reference, revision)?;
    let target = ref_target(page, reference, revision)?;
    let body = FIELD_ORIGIN_BODY
        .replace("__REF__", &target.literal())
        .replace("__EXPECT__", &target.expect());
    let field = probe_origin(page, &target.frame, &body)?;
    let main = page.browser.main_frame().ok_or("Missing frame")?;
    let top = probe_origin(page, &main, TOP_ORIGIN_BODY)?;
    Ok((field, top))
}

/// The value of one field of the credential at this instant (TOTP: RFC 6238 now).
fn credential_value(
    credential: &Credential,
    field: CredentialField,
) -> Result<Zeroizing<String>, CommandError> {
    match field {
        CredentialField::Totp => {
            let config = credential
                .totp
                .as_ref()
                .ok_or_else(|| credential_without_totp(&credential.name))?;
            nautaz_import::credentials::totp_code(config, unix_time_ms() / 1_000)
        }
        other => Ok(Zeroizing::new(
            credential
                .field_value(other)
                .unwrap_or_default()
                .to_string(),
        )),
    }
}

/// C06 + C07: check both origins, track the secret, then write through `fill`'s path.
/// Returns the `fill` answer and the field's origin.
fn write_value(
    page: &Page,
    credential: &Credential,
    field: CredentialField,
    reference: &str,
    revision: Option<u64>,
) -> Result<(Value, String), CommandError> {
    let (field_origin, top_origin) = field_origins(page, reference, revision)?;
    let origin = check_credential_origin(credential, &field_origin, &top_origin)?;
    let value = credential_value(credential, field)?;
    if field != CredentialField::Username {
        page.shared.lock().unwrap().state.secrets.remember(&value);
    }
    let result = fill_into(page, &value, Some(reference), revision, true)?;
    Ok((result, origin))
}

fn open_store() -> Result<nautaz_import::credentials::CredentialStore, CommandError> {
    nautaz_import::credentials::CredentialStore::open_default(
        &|name| std::env::var(name).ok(),
        report::product_version(),
    )
}

/// The keyring is D-Bus: off the UI thread when running as a cooperative task.
fn lookup(name: &str) -> Result<Credential, CommandError> {
    let name = name.to_string();
    nautaz_runtime::cooperative::offload(move || open_store()?.lookup(&name))
}

fn record_use(name: &str) {
    let name = name.to_string();
    let recorded = nautaz_runtime::cooperative::offload(move || {
        open_store()?.record_use(&name, unix_time_ms())
    });
    if let Err(error) = recorded {
        tracing::warn!(code = %error.code, "could not record the use of a credential");
    }
}

/// C04: `credentials list` (names, origins, flags, last use; never a value).
pub(super) fn credentials_list() -> Result<Value, CommandError> {
    nautaz_runtime::cooperative::offload(|| open_store()?.list_view())
}

/// How a wait after a submit ended.
enum Settled {
    Success,
    /// The ref of the field that takes the next value (password or TOTP).
    Field(String),
    Failed(Option<String>),
}

struct LoginRun<'a> {
    page: &'a Page,
    credential: &'a Credential,
    cancel: CancelContext,
    deadline: Instant,
    steps: Vec<LoginStep>,
    origin: Option<String>,
    wrote: bool,
    tried: Option<Vec<u32>>,
}

impl LoginRun<'_> {
    fn check(&self) -> Result<(), CommandError> {
        self.cancel.check("login", self.wrote)?;
        if let Some(error) = self.page.shared.lock().unwrap().state.renderer_crashed() {
            return Err(error);
        }
        Ok(())
    }

    fn scan(&mut self) -> FormScan {
        scan_form(self.page, &mut self.tried).unwrap_or_default()
    }

    fn url(&self) -> String {
        self.page
            .browser
            .main_frame()
            .map(|frame| cef_text(&frame.url()))
            .unwrap_or_default()
    }

    fn navigation_id(&self) -> u64 {
        self.page.shared.lock().unwrap().state.navigation_id
    }

    fn loaded(&self) -> bool {
        matches!(
            self.page.shared.lock().unwrap().state.phase,
            nautaz_protocol::Phase::Loaded
        )
    }

    fn fill(&mut self, field: CredentialField, reference: &str) -> Result<(), CommandError> {
        self.check()?;
        let (_, origin) = write_value(self.page, self.credential, field, reference, None)?;
        self.wrote = true;
        self.origin.get_or_insert(origin);
        self.steps.push(LoginStep::fill(field, reference));
        Ok(())
    }

    /// Enter in the field that has the focus (the one just filled), or a recipe button.
    fn submit(&mut self, button: Option<&Locator>, field: &str) -> Result<(), CommandError> {
        self.check()?;
        match button {
            Some(locator) => {
                let reference = self.locate(locator, false)?;
                perform_click(
                    self.page,
                    None,
                    None,
                    Some(&reference),
                    None,
                    ClickOptions {
                        button: MouseButton::Left,
                        click_count: 1,
                        modifiers: KeyModifiers::default(),
                    },
                )?;
                self.steps.push(LoginStep::click(&reference));
            }
            None => {
                perform_press(self.page, "Enter")?;
                self.steps.push(LoginStep {
                    action: "press",
                    field: None,
                    reference: field.to_string(),
                });
            }
        }
        Ok(())
    }

    /// A recipe locator's ref; with `wait`, retried until the deadline while not found.
    fn locate(&mut self, locator: &Locator, wait: bool) -> Result<String, CommandError> {
        loop {
            self.check()?;
            match find::locate_target(self.page, locator) {
                Ok(reference) => return Ok(reference),
                Err(error)
                    if wait
                        && Instant::now() < self.deadline
                        && matches!(
                            error.code.as_str(),
                            "ELEMENT_NOT_FOUND" | "PROBE_FAILED" | "STALE_REFERENCE"
                        ) =>
                {
                    crate::pump::wait_pump();
                    crate::pump::pause(LOGIN_POLL);
                }
                Err(error) => return Err(error),
            }
        }
    }

    fn not_verified(&self, page_error: Option<&str>) -> CommandError {
        let secrets = self.page.shared.lock().unwrap().state.secrets.clone();
        login_not_verified(&self.credential.name, &self.url(), page_error, &secrets)
    }

    /// One look at the success condition.
    fn succeeded(&self, success: Option<&LoginSuccess>, scan: &FormScan, judged: bool) -> bool {
        match success {
            Some(LoginSuccess { url: Some(url), .. }) => {
                login_success_url_matches(url, &self.url())
            }
            Some(LoginSuccess {
                text: Some(text), ..
            }) => self.expect_once(json!({"kind": "text", "text": text, "match": "contains"})),
            Some(LoginSuccess {
                expect: Some(assertion),
                ..
            }) => serde_json::to_value(assertion).is_ok_and(|a| self.expect_once(a)),
            _ => {
                judged
                    && self.loaded()
                    && login_verified_without_condition(scan.own_password_visible(self.credential))
            }
        }
    }

    fn expect_once(&self, assertion: Value) -> bool {
        let space = self.page.shared.lock().unwrap().state.id.clone();
        let Ok(query) = serde_json::from_value::<ExpectQuery>(
            json!({"space": space, "assert": assertion, "timeoutMs": 0}),
        ) else {
            return false;
        };
        let cancel = CancelContext::new(self.cancel.registry.clone(), &space);
        expect_dom(self.page, &query, &cancel).is_ok()
    }

    /// After a submit: wait for the success condition, the next field (`next`: password
    /// or TOTP), or a new error of the page with the form still there.
    fn settle(
        &mut self,
        success: Option<&LoginSuccess>,
        next: Next<'_>,
        errors_before: &[String],
    ) -> Result<Settled, CommandError> {
        let started = Instant::now();
        let navigation = self.navigation_id();
        let mut last_error = None;
        loop {
            self.check()?;
            crate::pump::wait_pump();
            let scan = self.scan();
            let navigated = self.navigation_id() != navigation;
            let judged = navigated || started.elapsed() >= LOGIN_SETTLE;
            match &next {
                Next::Password(locator) => {
                    if let Some(reference) = self.next_password(*locator, &scan)? {
                        return Ok(Settled::Field(reference));
                    }
                }
                Next::Totp(locator) => {
                    if let Some(reference) = self.next_totp(*locator, &scan)? {
                        return Ok(Settled::Field(reference));
                    }
                    if judged && self.succeeded(success, &scan, judged) {
                        return Ok(Settled::Success);
                    }
                }
                Next::Result => {
                    if self.succeeded(success, &scan, judged) {
                        return Ok(Settled::Success);
                    }
                }
            }
            let new_error = scan
                .errors
                .iter()
                .find(|error| !errors_before.contains(error))
                .cloned();
            if new_error.is_some() {
                last_error = new_error.clone();
            }
            let form_still_there = match next {
                Next::Password(_) => true,
                _ => scan.own_password_visible(self.credential) || !scan.otp.is_empty(),
            };
            if new_error.is_some()
                && form_still_there
                && self.loaded()
                && (navigated || started.elapsed() >= LOGIN_ERROR_SETTLE)
            {
                return Ok(Settled::Failed(new_error));
            }
            if Instant::now() >= self.deadline {
                return Ok(Settled::Failed(
                    last_error.or_else(|| scan.errors.first().cloned()),
                ));
            }
            crate::pump::pause(LOGIN_POLL);
        }
    }

    fn next_password(
        &mut self,
        locator: Option<&Locator>,
        scan: &FormScan,
    ) -> Result<Option<String>, CommandError> {
        if let Some(locator) = locator {
            return match find::locate_target(self.page, locator) {
                Ok(reference) => Ok(Some(reference)),
                Err(error) if error.code == "AMBIGUOUS_ELEMENT" => Err(error),
                Err(_) => Ok(None),
            };
        }
        let top = self.url();
        match detect_login_form_for(self.credential, &scan.fields, &top) {
            Ok(form) if form.step() != LoginFormStep::UsernameOnly => Ok(form.password),
            Ok(_) => Ok(None),
            Err(error) if error.code == "CREDENTIAL_ORIGIN_MISMATCH" => Err(error),
            Err(_) => Ok(None),
        }
    }

    fn next_totp(
        &mut self,
        locator: Option<&Locator>,
        scan: &FormScan,
    ) -> Result<Option<String>, CommandError> {
        if let Some(locator) = locator {
            return match find::locate_target(self.page, locator) {
                Ok(reference) => Ok(Some(reference)),
                Err(error) if error.code == "AMBIGUOUS_ELEMENT" => Err(error),
                Err(_) => Ok(None),
            };
        }
        pick_totp_field(self.credential, &scan.otp)
    }

    fn run(&mut self, verify: bool) -> Result<bool, CommandError> {
        let recipe = self.credential.recipe.clone();
        let success = recipe.as_ref().and_then(|r| r.success.clone());
        let totp = self.credential.totp.is_some();
        let errors = self.scan().errors;
        let password_field = match &recipe {
            Some(recipe) => self.recipe_first_steps(recipe)?,
            None => self.detected_first_steps()?,
        };
        let (password_field, errors) = match password_field {
            Some(reference) => (reference, errors),
            None => {
                // Two-step login: the username was submitted; wait for the password.
                let locator = recipe.as_ref().map(|r| &r.password);
                match self.settle(None, Next::Password(locator), &errors)? {
                    Settled::Field(reference) => (reference, self.scan().errors),
                    Settled::Failed(error) => return Err(self.not_verified(error.as_deref())),
                    Settled::Success => unreachable!("a password wait has no success"),
                }
            }
        };
        self.fill(CredentialField::Password, &password_field)?;
        let totp_locator = recipe.as_ref().and_then(|r| r.totp.as_ref());
        // A code field on the same page as the password is filled before submitting.
        let mut last_field = password_field;
        if totp {
            let scan = self.scan();
            if let Some(reference) = self.next_totp(totp_locator, &scan)? {
                self.fill(CredentialField::Totp, &reference)?;
                last_field = reference;
                self.submit(recipe.as_ref().and_then(|r| r.submit.as_ref()), &last_field)?;
                return self.finish(verify, success.as_ref(), &errors, None);
            }
        }
        self.submit(recipe.as_ref().and_then(|r| r.submit.as_ref()), &last_field)?;
        self.finish(
            verify,
            success.as_ref(),
            &errors,
            totp.then_some(totp_locator),
        )
    }

    /// The result after the last submit; with TOTP expected, its field may come first.
    fn finish(
        &mut self,
        verify: bool,
        success: Option<&LoginSuccess>,
        errors: &[String],
        totp: Option<Option<&Locator>>,
    ) -> Result<bool, CommandError> {
        if let Some(locator) = totp {
            if !verify {
                // Still answer a code prompt; without one there is nothing to judge.
                let started = Instant::now();
                while started.elapsed() < LOGIN_SETTLE * 4 && Instant::now() < self.deadline {
                    self.check()?;
                    crate::pump::wait_pump();
                    let scan = self.scan();
                    if let Some(reference) = self.next_totp(locator, &scan)? {
                        self.fill(CredentialField::Totp, &reference)?;
                        self.submit(
                            self.credential
                                .recipe
                                .as_ref()
                                .and_then(|r| r.submit.as_ref())
                                .cloned()
                                .as_ref(),
                            &reference,
                        )?;
                        break;
                    }
                    crate::pump::pause(LOGIN_POLL);
                }
                return Ok(false);
            }
            match self.settle(success, Next::Totp(locator), errors)? {
                Settled::Success => return Ok(true),
                Settled::Failed(error) => return Err(self.not_verified(error.as_deref())),
                Settled::Field(reference) => {
                    let errors = self.scan().errors;
                    self.fill(CredentialField::Totp, &reference)?;
                    let submit = self
                        .credential
                        .recipe
                        .as_ref()
                        .and_then(|r| r.submit.clone());
                    self.submit(submit.as_ref(), &reference)?;
                    return self.finish(verify, success, &errors, None);
                }
            }
        }
        if !verify {
            return Ok(false);
        }
        match self.settle(success, Next::Result, errors)? {
            Settled::Success => Ok(true),
            Settled::Failed(error) => Err(self.not_verified(error.as_deref())),
            Settled::Field(_) => unreachable!("a result wait has no field"),
        }
    }

    /// Recipe: username (when it has one), then `next` for a two-step form. Returns the
    /// password field when it is already on the page.
    fn recipe_first_steps(&mut self, recipe: &LoginRecipe) -> Result<Option<String>, CommandError> {
        // C06: nothing is written on a page of another origin.
        let top = self.url();
        if let Err(error) = detect_login_form_for(self.credential, &[], &top)
            && error.code == "CREDENTIAL_ORIGIN_MISMATCH"
        {
            return Err(error);
        }
        let username = match &recipe.username {
            Some(locator) => Some(self.locate(locator, true)?),
            None => None,
        };
        let password = if recipe.next.is_some() {
            None
        } else {
            Some(self.locate(&recipe.password, true)?)
        };
        if let (Some(username), Some(password)) = (&username, &password) {
            // Both fields are checked before the first value is written.
            for reference in [username, password] {
                let (field, top) = field_origins(self.page, reference, None)?;
                check_credential_origin(self.credential, &field, &top)?;
            }
        }
        if let Some(username) = &username {
            self.fill(CredentialField::Username, username)?;
        }
        if let Some(next) = &recipe.next {
            let field = username.unwrap_or_default();
            self.submit(Some(next), &field)?;
        }
        Ok(password)
    }

    /// Detection: one-page form, or the first step (username only) submitted with Enter.
    fn detected_first_steps(&mut self) -> Result<Option<String>, CommandError> {
        let scan = self.scan();
        let top = self.url();
        let form = detect_login_form_for(self.credential, &scan.fields, &top)?;
        // Both fields are checked before the first value is written.
        for reference in [&form.username, &form.password].into_iter().flatten() {
            let (field, top) = field_origins(self.page, reference, None)?;
            check_credential_origin(self.credential, &field, &top)?;
        }
        match form.step() {
            LoginFormStep::Complete | LoginFormStep::PasswordOnly => {
                if let Some(username) = &form.username {
                    self.fill(CredentialField::Username, username)?;
                }
                Ok(form.password)
            }
            LoginFormStep::UsernameOnly => {
                let username = form.username.unwrap_or_default();
                self.fill(CredentialField::Username, &username)?;
                self.submit(None, &username)?;
                Ok(None)
            }
        }
    }
}

/// What a wait after a submit looks for besides the result.
enum Next<'a> {
    Password(Option<&'a Locator>),
    Totp(Option<&'a Locator>),
    Result,
}

impl Engine {
    fn credential_gate(&self, space: &str, lease: Option<&str>) -> Result<Page, CommandError> {
        let page = self.pages.get(space).ok_or("Unknown space")?.clone();
        {
            let mut surface = page.shared.lock().unwrap();
            // C10: the policy comes first: no lookup at all without it.
            credentials_allowed(surface.state.policies.credentials)?;
            surface.state.check_lease(lease, unix_time_ms())?;
            if let Some(error) = surface.state.renderer_crashed() {
                return Err(error);
            }
        }
        Ok(page)
    }

    /// `fill {credential, field, ref}`: one value into one known element.
    pub(super) fn execute_credential_fill(
        &mut self,
        space: &str,
        name: &str,
        field: Option<CredentialField>,
        reference: Option<&str>,
        revision: Option<u64>,
        lease: Option<&str>,
    ) -> Result<Value, CommandError> {
        let page = self.credential_gate(space, lease)?;
        let credential = lookup(name)?;
        let field = field.ok_or_else(|| CommandError::invalid_argument("field is required"))?;
        let reference = reference
            .ok_or_else(|| CommandError::invalid_argument("fill with a credential needs a ref"))?;
        let (mut result, origin) = write_value(&page, &credential, field, reference, revision)?;
        record_use(name);
        result["credential"] = json!(name);
        result["field"] = json!(field.as_str());
        result["origin"] = json!(origin);
        Ok(result)
    }

    /// `login {space, credential}`: fill and submit the form, then verify (C05–C09).
    pub(super) fn execute_login(&mut self, query: LoginQuery) -> Result<Value, CommandError> {
        let page = self.credential_gate(&query.space, query.lease.as_deref())?;
        let credential = lookup(&query.credential)?;
        let mut run = LoginRun {
            page: &page,
            credential: &credential,
            cancel: CancelContext::new(self.cancel.clone(), &query.space),
            deadline: Instant::now() + Duration::from_millis(query.timeout_ms()),
            steps: Vec::new(),
            origin: None,
            wrote: false,
            tried: None,
        };
        let verified = run.run(query.verify());
        if !run.wrote {
            return verified.map(|_| Value::Null);
        }
        record_use(&credential.name);
        let outcome = LoginOutcome {
            credential: credential.name.clone(),
            origin: run.origin.clone().unwrap_or_default(),
            steps: std::mem::take(&mut run.steps),
            verified: *verified.as_ref().unwrap_or(&false),
            url: redact_display_url(&run.url()),
        };
        // C13: the window's «Sesión: <name>» chip and the status marker.
        page.shared.lock().unwrap().state.credential_session =
            Some(outcome.session(unix_time_ms()));
        let session: CredentialSession = outcome.session(unix_time_ms());
        match verified {
            Ok(_) => Ok(outcome.to_json()),
            Err(mut error) => {
                if let Some(details) = error.details.as_mut() {
                    details["origin"] = json!(session.origin);
                    details["steps"] = json!(
                        outcome
                            .steps
                            .iter()
                            .map(LoginStep::to_json)
                            .collect::<Vec<_>>()
                    );
                }
                Err(error)
            }
        }
    }
}
