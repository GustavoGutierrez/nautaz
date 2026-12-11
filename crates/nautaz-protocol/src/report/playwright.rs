//! Spec 050 (P01–P09): a promoted case (`nautaz.case/v1`) as a `@playwright/test` file.
//!
//! [`case_playwright`] walks the case steps in order and writes each one's typed plan steps
//! as Playwright TypeScript: one `test()`, importing only `@playwright/test`, `test.use` for
//! the base URL and the context options, secrets read from `NAUTAZ_SECRET_<NAME>` (the
//! variables `nautaz gherkin` reads) and never written as values. A step Playwright cannot
//! express stays as a `// nautaz: … has no equivalent (…)` comment, plus `test.fixme` when
//! skipping it would change what the test checks; it is listed in
//! [`PlaywrightExport::unsupported`] and never dropped.
//!
//! [`PLAYWRIGHT_MAPPINGS`] and [`PLAYWRIGHT_GAPS`] are the one list the generator, the tests
//! (every plan op has one or the other) and the documentation table
//! ([`playwright_mapping_table`]) share. Output is deterministic: two-space indent, single
//! quotes, semicolons.

use super::super::*;

use serde_json::{Value, json};

/// One op Playwright can express (fully or with the note's limits).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlaywrightMapping {
    pub op: &'static str,
    pub playwright: &'static str,
    pub note: &'static str,
}

/// One op Playwright cannot express: a comment, and `test.fixme` when `breaks_flow`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlaywrightGap {
    pub op: &'static str,
    pub reason: &'static str,
    pub text: &'static str,
    pub breaks_flow: bool,
}

pub const PLAYWRIGHT_MAPPINGS: [PlaywrightMapping; 17] = [
    PlaywrightMapping {
        op: "navigate",
        playwright: "`page.goto(url)`",
        note: "URLs under `--base-url` become relative and the base goes to `test.use({ baseURL })`",
    },
    PlaywrightMapping {
        op: "click",
        playwright: "`locator.click()`, `dblclick()`",
        note: "`button`, `clickCount` and `modifiers` as options; coordinates → `page.mouse.click(x, y)`",
    },
    PlaywrightMapping {
        op: "hover",
        playwright: "`locator.hover()`",
        note: "coordinates → `page.mouse.move(x, y)`",
    },
    PlaywrightMapping {
        op: "fill",
        playwright: "`locator.fill(value)`",
        note: "the field of the promoted step; a plan `fill` without a ref fills the focused element",
    },
    PlaywrightMapping {
        op: "type",
        playwright: "`locator.pressSequentially(value)`",
        note: "without a field: `page.keyboard.type(value)`",
    },
    PlaywrightMapping {
        op: "clear",
        playwright: "`locator.fill('')`",
        note: "without a ref: the focused element",
    },
    PlaywrightMapping {
        op: "press",
        playwright: "`page.keyboard.press(key)`",
        note: "same key names (`Enter`, `Shift+Tab`)",
    },
    PlaywrightMapping {
        op: "select",
        playwright: "`page.getByLabel(field, { exact: true }).selectOption(…)`",
        note: "by `label` or `value`; the field is the accessible name of the promoted step",
    },
    PlaywrightMapping {
        op: "upload",
        playwright: "`page.getByLabel(field, { exact: true }).setInputFiles(path.join(NAUTAZ_UPLOADS, file))`",
        note: "the path is joined to `NAUTAZ_UPLOADS`, the same uploads folder Nautaz reads",
    },
    PlaywrightMapping {
        op: "drag",
        playwright: "`from.dragTo(to)`",
        note: "two coordinates → `page.mouse` move/down/move/up with `steps`",
    },
    PlaywrightMapping {
        op: "scrollTo",
        playwright: "`locator.scrollIntoViewIfNeeded()`",
        note: "coordinates and edges → `window.scrollTo` through `page.evaluate`",
    },
    PlaywrightMapping {
        op: "scrollBy",
        playwright: "`window.scrollBy(dx, dy)` through `page.evaluate`",
        note: "",
    },
    PlaywrightMapping {
        op: "touch",
        playwright: "`page.touchscreen.tap(x, y)`",
        note: "`tap` by coordinates only, with `hasTouch: true`; other gestures → `test.fixme`",
    },
    PlaywrightMapping {
        op: "wait",
        playwright: "`waitForLoadState`, `waitForURL`, `expect(…).toBeVisible()`",
        note: "`load`/`domReady`/`url`; `text`/`selector`/`role` wait for a visible match; `networkQuiet` → `networkidle` (different rule, commented); `all` one after another",
    },
    PlaywrightMapping {
        op: "expect",
        playwright: "`toContainText`, `toHaveText`, `toHaveURL`, `toHaveTitle`, `toHaveCount`, `toBeVisible`…, `toHaveValue`, `toHaveAttribute`, `toHaveScreenshot`",
        note: "`not` → `.not`; `min`/`max` → `expect.poll`; Nautaz screenshot baselines are not reused: create Playwright's with `--update-snapshots`",
    },
    PlaywrightMapping {
        op: "route",
        playwright: "`page.route(…)` with `abort`/`fulfill`/`continue`, `page.unrouteAll()`",
        note: "globs as anchored regular expressions; Nautaz applies the first matching rule, Playwright the last one added",
    },
    PlaywrightMapping {
        op: "emulation",
        playwright: "`page.emulateMedia`, `test.use({ deviceScaleFactor, userAgent, locale, timezoneId, hasTouch })`, `context.setGeolocation`, `grantPermissions`, `setOffline`",
        note: "context options apply to the whole test; CPU, network throttling profiles and review simulations → `test.fixme`",
    },
];

pub const PLAYWRIGHT_GAPS: [PlaywrightGap; 26] = [
    gap("snapshot", "readOnly", READ_ONLY, false),
    gap("text", "readOnly", READ_ONLY, false),
    gap("find", "readOnly", READ_ONLY, false),
    gap("html", "readOnly", READ_ONLY, false),
    gap("meta", "readOnly", READ_ONLY, false),
    gap("pdf", "readOnly", READ_ONLY, false),
    gap("screenshot", "readOnly", READ_ONLY, false),
    gap("insights", "readOnly", READ_ONLY, false),
    gap(
        "layout",
        "desktopLayout",
        "layout of the Nautaz window",
        false,
    ),
    gap(
        "canopy",
        "designOverlay",
        "Canopy design tools draw and measure, nothing to replay",
        false,
    ),
    gap("record", "recording", "Nautaz screen recording", false),
    gap(
        "audit",
        "auditFinding",
        "audit rules run in Nautaz: check it with the audit command",
        true,
    ),
    gap(
        "evaluate",
        "evaluate",
        "restricted evaluate: its code is not kept in the evidence",
        true,
    ),
    gap(
        "group",
        "group",
        "responsive groups of spaces: use Playwright projects per viewport",
        true,
    ),
    gap(
        "state",
        "stateFile",
        "Nautaz state files: use Playwright storageState",
        true,
    ),
    gap(
        "cookies",
        "cookieImport",
        "cookies imported from an installed browser",
        true,
    ),
    gap("storage", "storage", "Nautaz storage command", true),
    gap("consent", "consent", "Nautaz consent command", true),
    gap(
        "policy",
        "policy",
        "space policies (dialogs, popups, downloads)",
        true,
    ),
    gap(
        "dialog",
        "dialog",
        "answer to a dialog: use page.on('dialog')",
        true,
    ),
    gap(
        "handoff",
        "personHandoff",
        "a person takes over the page (Nautaz handoff): page.pause() is the closest, for a local run",
        true,
    ),
    gap(
        "login",
        "credentialLogin",
        "sign-in with a stored Nautaz credential: fill the form from NAUTAZ_SECRET_* variables or reuse storageState",
        true,
    ),
    gap(
        "fill credential",
        "credentialFill",
        "a value of a stored Nautaz credential: read it from a NAUTAZ_SECRET_* variable",
        true,
    ),
    gap("ref", "refOnly", REF_ONLY, true),
    gap("f<n>:r<m>", "crossOriginFrameRef", FRAME_REF, true),
    gap(
        "touch gesture",
        "touchGesture",
        "touch gestures other than tap (longPress, swipe, pinch)",
        true,
    ),
];

const READ_ONLY: &str = "read-only observation, not replayed";
const REF_ONLY: &str = "element known only by a ref of the recorded session";
const FRAME_REF: &str =
    "element in a cross-origin frame known only by its ref: use frameLocator with a locator";

const fn gap(
    op: &'static str,
    reason: &'static str,
    text: &'static str,
    breaks_flow: bool,
) -> PlaywrightGap {
    PlaywrightGap {
        op,
        reason,
        text,
        breaks_flow,
    }
}

/// The uploads folder variable, the same one `nautaz serve` reads.
const UPLOADS_VAR: &str = "NAUTAZ_UPLOADS";

/// The generated file and what it could not express.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PlaywrightExport {
    pub text: String,
    /// `{seq, op, reason, text}` of every step written as a `nautaz:` no-equivalent comment.
    pub unsupported: Vec<Value>,
    /// Environment variables the file reads (`NAUTAZ_SECRET_<NAME>`, `NAUTAZ_UPLOADS`), in header order.
    pub env: Vec<String>,
    /// Whether some step became `test.fixme`.
    pub fixme: bool,
    /// Executable statements written (`await …`).
    pub statements: usize,
}

/// Markdown table of [`PLAYWRIGHT_MAPPINGS`] and [`PLAYWRIGHT_GAPS`] (the documentation's).
pub fn playwright_mapping_table() -> String {
    let cell = |text: &str| text.replace('|', "\\|");
    let mut out = String::from("| Nautaz | Playwright | Notes |\n| --- | --- | --- |\n");
    for m in PLAYWRIGHT_MAPPINGS {
        out.push_str(&format!(
            "| `{}` | {} | {} |\n",
            m.op,
            cell(m.playwright),
            cell(m.note)
        ));
    }
    for g in PLAYWRIGHT_GAPS {
        let what = if g.breaks_flow {
            "no equivalent: comment + `test.fixme`"
        } else {
            "no equivalent: comment"
        };
        out.push_str(&format!("| `{}` | {what} | {} |\n", g.op, cell(g.text)));
    }
    out
}

/// A step Playwright cannot express.
#[derive(Debug, Clone)]
struct Gap {
    reason: String,
    text: String,
    breaks_flow: bool,
}

impl Gap {
    fn of(key: &str) -> Self {
        match PLAYWRIGHT_GAPS.iter().find(|g| g.op == key) {
            Some(g) => Self::new(g.reason, g.text, g.breaks_flow),
            None => Self::new(
                "noEquivalent",
                "Playwright has no counterpart for this step",
                true,
            ),
        }
    }
    fn new(reason: &str, text: &str, breaks_flow: bool) -> Self {
        Self {
            reason: reason.to_string(),
            text: text.to_string(),
            breaks_flow,
        }
    }
    fn reference(reference: &str) -> Self {
        if reference.contains(':') {
            Self::of("f<n>:r<m>")
        } else {
            Self::of("ref")
        }
    }
}

/// Single-quoted TypeScript string literal.
fn quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('\'');
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("\\'"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('\'');
    out
}

/// A regular expression literal matching `text` literally (a substring search).
fn regex_literal(text: &str) -> String {
    let mut out = String::from("/");
    for c in text.chars() {
        match c {
            '\\' | '^' | '$' | '.' | '|' | '?' | '*' | '+' | '(' | ')' | '[' | ']' | '{' | '}'
            | '/' => {
                out.push('\\');
                out.push(c);
            }
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() || c == '\u{2028}' || c == '\u{2029}' => {
                out.push_str(&format!("\\u{:04x}", c as u32))
            }
            c => out.push(c),
        }
    }
    out.push('/');
    out
}

/// Nautaz route glob (whole URL, `*`/`**` = any run of characters) as an anchored regex.
fn glob_regex(glob: &str) -> String {
    let mut out = String::from("/^");
    let mut star = false;
    for c in glob.chars() {
        if c == '*' {
            if !star {
                out.push_str(".*");
            }
            star = true;
            continue;
        }
        star = false;
        let one = regex_literal(&c.to_string());
        out.push_str(&one[1..one.len() - 1]);
    }
    out.push_str("$/");
    out
}

fn number(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e15 {
        format!("{}", value as i64)
    } else {
        format!("{value}")
    }
}

/// `{ a: b, c: d }` or empty.
fn object(pairs: &[(String, String)]) -> String {
    if pairs.is_empty() {
        return String::new();
    }
    let inner: Vec<String> = pairs.iter().map(|(k, v)| format!("{k}: {v}")).collect();
    format!("{{ {} }}", inner.join(", "))
}

/// Arguments of a call: positional values then an options object when it has entries.
fn args(values: &[String], options: &[(String, String)]) -> String {
    let mut all: Vec<String> = values.to_vec();
    let opts = object(options);
    if !opts.is_empty() {
        all.push(opts);
    }
    all.join(", ")
}

fn opt(key: &str, value: impl Into<String>) -> (String, String) {
    (key.to_string(), value.into())
}

fn timeout_opts(timeout_ms: Option<u64>) -> Vec<(String, String)> {
    timeout_ms
        .map(|ms| vec![opt("timeout", ms.to_string())])
        .unwrap_or_default()
}

fn modifier_names(modifiers: &KeyModifiers) -> Vec<&'static str> {
    let mut names = Vec::new();
    if modifiers.shift {
        names.push("Shift");
    }
    if modifiers.control {
        names.push("Control");
    }
    if modifiers.alt {
        names.push("Alt");
    }
    if modifiers.meta {
        names.push("Meta");
    }
    names
}

fn button_name(button: MouseButton) -> Option<&'static str> {
    match button {
        MouseButton::Left => None,
        MouseButton::Right => Some("right"),
        MouseButton::Middle => Some("middle"),
    }
}

/// Where a name-only locator is used: an element (by visible text) or a form field (by label).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ctx {
    Element,
    Field,
}

/// Playwright resource types of a Nautaz (CEF) one.
fn resource_types(kind: &str) -> Option<&'static [&'static str]> {
    Some(match kind {
        "main_frame" | "sub_frame" => &["document"],
        "stylesheet" => &["stylesheet"],
        "script" => &["script"],
        "image" | "favicon" => &["image"],
        "font" => &["font"],
        "media" => &["media"],
        "xhr" => &["xhr", "fetch"],
        "other" => &["other"],
        _ => return None,
    })
}

struct Gen<'a> {
    case: &'a Value,
    base: Option<String>,
    body: Vec<String>,
    uses: Vec<(String, String)>,
    env: Vec<String>,
    unsupported: Vec<Value>,
    fixme: bool,
    context: bool,
    statements: usize,
}

impl Gen<'_> {
    fn use_option(&mut self, key: &str, value: String) {
        match self.uses.iter_mut().find(|(k, _)| k == key) {
            Some(entry) => entry.1 = value,
            None => self.uses.push((key.to_string(), value)),
        }
    }

    /// A Nautaz uploads path (relative to its uploads folder) resolved under the same
    /// `NAUTAZ_UPLOADS` folder at run time, so the file runs unedited.
    fn uploads_path(&mut self, file: &str) -> String {
        if !self.env.iter().any(|v| v == UPLOADS_VAR) {
            self.env.push(UPLOADS_VAR.to_string());
        }
        format!("path.join({UPLOADS_VAR}, {})", quote(file))
    }

    fn secret(&mut self, name: &str) -> String {
        let var = format!("NAUTAZ_SECRET_{name}");
        if !self.env.contains(&var) {
            self.env.push(var.clone());
        }
        var
    }

    /// A Nautaz string (with `${baseUrl}`/`${secret_NAME}` placeholders) as a TS expression.
    fn expr(&mut self, text: &str) -> Result<String, Gap> {
        let mut pieces: Vec<String> = Vec::new();
        let mut rest = text;
        let mut first = true;
        while let Some(open) = rest.find("${") {
            let Some(close) = rest[open..].find('}').map(|c| c + open) else {
                break;
            };
            if open > 0 {
                pieces.push(quote(&rest[..open]));
            }
            let name = &rest[open + 2..close];
            if name == "baseUrl" && first && open == 0 && self.base.is_some() {
                // Relative to `baseURL`: the next literal carries the path.
                if rest[close + 1..].is_empty() {
                    pieces.push(quote("/"));
                }
            } else if let Some(secret) = name.strip_prefix("secret_") {
                pieces.push(self.secret(secret));
            } else {
                return Err(Gap::new(
                    "planVariable",
                    &format!("uses the plan variable {name}, which the case does not define"),
                    true,
                ));
            }
            first = false;
            rest = &rest[close + 1..];
        }
        if !rest.is_empty() {
            pieces.push(quote(rest));
        }
        Ok(if pieces.is_empty() {
            quote("")
        } else {
            pieces.join(" + ")
        })
    }

    /// An absolute URL under the base as a path, for `toHaveURL`/`waitForURL`.
    fn relative_url(&self, url: &str) -> String {
        let Some(base) = self.base.as_deref() else {
            return url.to_string();
        };
        match url.strip_prefix(base) {
            Some("") => "/".into(),
            Some(rest) if rest.starts_with(['/', '?', '#']) => rest.to_string(),
            _ => url.to_string(),
        }
    }

    fn locator(&mut self, locator: &Locator, ctx: Ctx) -> Result<String, Gap> {
        let strategy = locator
            .strategy()
            .map_err(|e| Gap::new("notRepresentable", &e.message, true))?;
        Ok(match strategy {
            LocatorStrategy::Ref { reference, .. } => return Err(Gap::reference(reference)),
            LocatorStrategy::Role { role, name, exact } => match name {
                None => format!("page.getByRole({})", quote(role)),
                Some(name) => {
                    let name = self.expr(name)?;
                    let mut options = vec![opt("name", name)];
                    if exact {
                        options.push(opt("exact", "true"));
                    }
                    format!("page.getByRole({})", args(&[quote(role)], &options))
                }
            },
            LocatorStrategy::Name { name, exact } => {
                let name = self.expr(name)?;
                let options = if exact {
                    vec![opt("exact", "true")]
                } else {
                    Vec::new()
                };
                let method = match ctx {
                    Ctx::Element => "getByText",
                    Ctx::Field => "getByLabel",
                };
                format!("page.{method}({})", args(&[name], &options))
            }
            LocatorStrategy::Text { text, exact } => {
                let text = self.expr(text)?;
                let options = if exact {
                    vec![opt("exact", "true")]
                } else {
                    Vec::new()
                };
                format!("page.getByText({})", args(&[text], &options))
            }
            LocatorStrategy::Selector(selector) => {
                format!("page.locator({})", self.expr(selector)?)
            }
        })
    }

    /// `ref`/`locator`/`x`,`y` target of a pointer step.
    fn pointer(
        &mut self,
        locator: &Option<Locator>,
        reference: &Option<String>,
        x: Option<i32>,
        y: Option<i32>,
    ) -> Result<Result<String, (i32, i32)>, Gap> {
        if let Some(locator) = locator {
            return self.locator(locator, Ctx::Element).map(Ok);
        }
        if let Some(reference) = reference {
            return Err(Gap::reference(reference));
        }
        match (x, y) {
            (Some(x), Some(y)) => Ok(Err((x, y))),
            _ => Err(Gap::new(
                "coordinatesOnly",
                "no locator and no coordinates",
                true,
            )),
        }
    }

    /// Code lines of one plan step, or why Playwright cannot say it.
    fn step(&mut self, seq: u64, step: &PlanStep) -> Result<Vec<String>, Gap> {
        let mut lines = Vec::new();
        match step {
            PlanStep::Navigate { url, .. } => {
                lines.push(format!("await page.goto({});", self.expr(url)?));
            }
            PlanStep::Click {
                x,
                y,
                reference,
                button,
                click_count,
                modifiers,
                locator,
                ..
            } => {
                let target = self.pointer(locator, reference, *x, *y)?;
                let mut options = Vec::new();
                if let Some(name) = button_name(*button) {
                    options.push(opt("button", quote(name)));
                }
                let mods = modifier_names(modifiers);
                match target {
                    Ok(loc) => {
                        let method = if *click_count == 2 {
                            "dblclick"
                        } else {
                            "click"
                        };
                        if *click_count > 2 {
                            options.push(opt("clickCount", click_count.to_string()));
                        }
                        if !mods.is_empty() {
                            let list: Vec<String> = mods.iter().map(|m| quote(m)).collect();
                            options.push(opt("modifiers", format!("[{}]", list.join(", "))));
                        }
                        lines.push(format!("await {loc}.{method}({});", args(&[], &options)));
                    }
                    Err((x, y)) => {
                        if *click_count > 1 {
                            options.push(opt("clickCount", click_count.to_string()));
                        }
                        for m in &mods {
                            lines.push(format!("await page.keyboard.down({});", quote(m)));
                        }
                        lines.push(format!(
                            "await page.mouse.click({});",
                            args(&[x.to_string(), y.to_string()], &options)
                        ));
                        for m in mods.iter().rev() {
                            lines.push(format!("await page.keyboard.up({});", quote(m)));
                        }
                    }
                }
            }
            PlanStep::Hover {
                x,
                y,
                reference,
                locator,
                ..
            } => match self.pointer(locator, reference, *x, *y)? {
                Ok(loc) => lines.push(format!("await {loc}.hover();")),
                Err((x, y)) => lines.push(format!("await page.mouse.move({x}, {y});")),
            },
            PlanStep::Type {
                text, reference, ..
            } => {
                if let Some(reference) = reference {
                    return Err(Gap::reference(reference));
                }
                lines.push(format!("await page.keyboard.type({});", self.expr(text)?));
            }
            PlanStep::Fill {
                text,
                credential,
                reference,
                ..
            } => {
                // Spec 052: a value of the Nautaz vault never reaches the file.
                if credential.is_some() {
                    return Err(Gap::of("fill credential"));
                }
                if let Some(reference) = reference {
                    return Err(Gap::reference(reference));
                }
                lines.push(format!(
                    "await page.locator(':focus').fill({});",
                    self.expr(text.as_deref().unwrap_or_default())?
                ));
            }
            PlanStep::Clear { reference, .. } => {
                if let Some(reference) = reference {
                    return Err(Gap::reference(reference));
                }
                lines.push("await page.locator(':focus').fill('');".into());
            }
            PlanStep::Press { key, .. } => {
                lines.push(format!("await page.keyboard.press({});", self.expr(key)?));
            }
            PlanStep::Select { reference, .. } => return Err(Gap::reference(reference)),
            PlanStep::Drag {
                from,
                to,
                steps,
                button,
                modifiers,
                ..
            } => {
                for point in [from, to] {
                    if let Some(reference) = &point.reference {
                        return Err(Gap::reference(reference));
                    }
                }
                match (&from.locator, &to.locator, from.x, from.y, to.x, to.y) {
                    (Some(a), Some(b), ..) => {
                        let a = self.locator(a, Ctx::Element)?;
                        let b = self.locator(b, Ctx::Element)?;
                        lines.push(format!("await {a}.dragTo({b});"));
                    }
                    (None, None, Some(x1), Some(y1), Some(x2), Some(y2)) => {
                        let button = button_name(*button)
                            .map(|b| object(&[opt("button", quote(b))]))
                            .unwrap_or_default();
                        let mods = modifier_names(modifiers);
                        for m in &mods {
                            lines.push(format!("await page.keyboard.down({});", quote(m)));
                        }
                        lines.push(format!("await page.mouse.move({x1}, {y1});"));
                        lines.push(format!("await page.mouse.down({button});"));
                        lines.push(format!(
                            "await page.mouse.move({x2}, {y2}, {{ steps: {steps} }});"
                        ));
                        lines.push(format!("await page.mouse.up({button});"));
                        for m in mods.iter().rev() {
                            lines.push(format!("await page.keyboard.up({});", quote(m)));
                        }
                    }
                    _ => {
                        return Err(Gap::new(
                            "dragEndpoints",
                            "drag between a locator and coordinates",
                            true,
                        ));
                    }
                }
            }
            PlanStep::ScrollTo {
                x,
                y,
                reference,
                edge,
                locator,
                ..
            } => {
                if let Some(locator) = locator {
                    let loc = self.locator(locator, Ctx::Element)?;
                    lines.push(format!("await {loc}.scrollIntoViewIfNeeded();"));
                } else if let Some(reference) = reference {
                    return Err(Gap::reference(reference));
                } else if let Some(edge) = edge {
                    let (left, top) = match edge {
                        ScrollEdge::Top => ("window.scrollX", "0"),
                        ScrollEdge::Bottom => {
                            ("window.scrollX", "document.documentElement.scrollHeight")
                        }
                        ScrollEdge::Left => ("0", "window.scrollY"),
                        ScrollEdge::Right => {
                            ("document.documentElement.scrollWidth", "window.scrollY")
                        }
                    };
                    lines.push(format!(
                        "await page.evaluate(() => window.scrollTo({left}, {top}));"
                    ));
                } else {
                    lines.push(format!(
                        "await page.evaluate(([x, y]) => window.scrollTo(x, y), [{}, {}]);",
                        x.unwrap_or(0),
                        y.unwrap_or(0)
                    ));
                }
            }
            PlanStep::ScrollBy { dx, dy, .. } => lines.push(format!(
                "await page.evaluate(([dx, dy]) => window.scrollBy(dx, dy), [{dx}, {dy}]);"
            )),
            PlanStep::Touch { gesture, .. } => match gesture {
                TouchGesture::Tap {
                    x: Some(x),
                    y: Some(y),
                    reference: None,
                    ..
                } => {
                    self.use_option("hasTouch", "true".into());
                    lines.push(format!("await page.touchscreen.tap({x}, {y});"));
                }
                TouchGesture::Tap {
                    reference: Some(reference),
                    ..
                } => return Err(Gap::reference(reference)),
                _ => return Err(Gap::of("touch gesture")),
            },
            PlanStep::Wait {
                condition,
                timeout_ms,
                ..
            } => self.wait(condition, *timeout_ms, &mut lines)?,
            PlanStep::Expect(query) => self.expect(query, &mut lines)?,
            PlanStep::Route(query) => self.route(query, &mut lines)?,
            PlanStep::Emulation(emulation) => return self.emulation(seq, emulation),
            other => return Err(Gap::of(other.op_name())),
        }
        Ok(lines)
    }

    fn wait(
        &mut self,
        condition: &WaitCondition,
        timeout_ms: Option<u64>,
        lines: &mut Vec<String>,
    ) -> Result<(), Gap> {
        let timeout = timeout_opts(timeout_ms);
        match condition {
            WaitCondition::Load => lines.push(format!(
                "await page.waitForLoadState({});",
                args(&[quote("load")], &timeout)
            )),
            WaitCondition::DomReady => lines.push(format!(
                "await page.waitForLoadState({});",
                args(&[quote("domcontentloaded")], &timeout)
            )),
            WaitCondition::NetworkQuiet { .. } => {
                lines.push(
                    "// nautaz: networkQuiet waits for idleMs without requests; Playwright's networkidle waits 500 ms with none (the rules differ)."
                        .into(),
                );
                lines.push(format!(
                    "await page.waitForLoadState({});",
                    args(&[quote("networkidle")], &timeout)
                ));
            }
            WaitCondition::Url { url, mode } => {
                let matcher = match mode {
                    UrlMatchMode::Contains => regex_literal(url),
                    UrlMatchMode::Equals => quote(&self.relative_url(url)),
                };
                lines.push(format!(
                    "await page.waitForURL({});",
                    args(&[matcher], &timeout)
                ));
            }
            WaitCondition::Text { text } => {
                let text = self.expr(text)?;
                lines.push(format!(
                    "await expect(page.getByText({text}).first()).toBeVisible({});",
                    args(&[], &timeout)
                ));
            }
            WaitCondition::Selector { selector } => {
                let selector = self.expr(selector)?;
                lines.push(format!(
                    "await expect(page.locator({selector}).first()).toBeVisible({});",
                    args(&[], &timeout)
                ));
            }
            WaitCondition::Role { role, name } => {
                let loc = match name {
                    Some(name) => {
                        let name = self.expr(name)?;
                        format!(
                            "page.getByRole({})",
                            args(&[quote(role)], &[opt("name", name)])
                        )
                    }
                    None => format!("page.getByRole({})", quote(role)),
                };
                lines.push(format!(
                    "await expect({loc}.first()).toBeVisible({});",
                    args(&[], &timeout)
                ));
            }
            WaitCondition::All { conditions } => {
                lines.push(
                    "// nautaz: wait all: the conditions are awaited one after another.".into(),
                );
                for condition in conditions {
                    self.wait(condition, timeout_ms, lines)?;
                }
            }
            WaitCondition::Handoff => {
                return Err(Gap::new(
                    "handoffWait",
                    "a wait for a person (handoff): page.pause() is the closest, for a local run",
                    true,
                ));
            }
            WaitCondition::Response { .. } => {
                return Err(Gap::new(
                    "responseWait",
                    "wait for a response: use page.waitForResponse before the action",
                    true,
                ));
            }
        }
        Ok(())
    }

    /// A string matcher for `toHaveText`-like assertions.
    fn string_matcher(
        &mut self,
        text: &str,
        mode: MatchMode,
        ignore_case: bool,
    ) -> Result<String, Gap> {
        Ok(match mode {
            MatchMode::Regex => {
                let flags = if ignore_case { ", 'i'" } else { "" };
                format!("new RegExp({}{flags})", quote(text))
            }
            MatchMode::Contains => {
                if text.contains("${") {
                    return Err(Gap::new(
                        "secretInPattern",
                        "a secret inside a partial match",
                        true,
                    ));
                }
                let literal = regex_literal(text);
                if ignore_case {
                    format!("{literal}i")
                } else {
                    literal
                }
            }
            MatchMode::Exact | MatchMode::Equals => self.expr(text)?,
        })
    }

    fn expect(&mut self, query: &ExpectQuery, lines: &mut Vec<String>) -> Result<(), Gap> {
        let not = if query.not { ".not" } else { "" };
        let timeout = timeout_opts(query.timeout_ms);
        if query.cross_origin_frames {
            lines.push(
                "// nautaz: crossOriginFrames: elements inside cross-origin iframes need page.frameLocator(…) in Playwright."
                    .into(),
            );
        }
        match &query.assertion {
            Assertion::Text {
                text,
                mode,
                ignore_case,
                locator,
            } => {
                let target = match locator {
                    Some(locator) => self.locator(locator, Ctx::Element)?,
                    None => "page.locator('body')".into(),
                };
                let mut options = Vec::new();
                let (matcher, value) = match mode.unwrap_or(MatchMode::Contains) {
                    MatchMode::Contains => ("toContainText", self.expr(text)?),
                    MatchMode::Regex => (
                        "toHaveText",
                        self.string_matcher(text, MatchMode::Regex, *ignore_case)?,
                    ),
                    _ => ("toHaveText", self.expr(text)?),
                };
                if *ignore_case && mode.unwrap_or(MatchMode::Contains) != MatchMode::Regex {
                    options.push(opt("ignoreCase", "true"));
                }
                options.extend(timeout.clone());
                lines.push(format!(
                    "await expect({target}){not}.{matcher}({});",
                    args(&[value], &options)
                ));
            }
            Assertion::Url { url, mode } => {
                let matcher = match mode.unwrap_or(MatchMode::Contains) {
                    MatchMode::Exact | MatchMode::Equals => quote(&self.relative_url(url)),
                    other => self.string_matcher(url, other, false)?,
                };
                lines.push(format!(
                    "await expect(page){not}.toHaveURL({});",
                    args(&[matcher], &timeout)
                ));
            }
            Assertion::Title { title, mode } => {
                let matcher =
                    self.string_matcher(title, mode.unwrap_or(MatchMode::Contains), false)?;
                lines.push(format!(
                    "await expect(page){not}.toHaveTitle({});",
                    args(&[matcher], &timeout)
                ));
            }
            Assertion::Count {
                locator,
                equals,
                min,
                max,
            } => {
                let loc = self.locator(locator, Ctx::Element)?;
                if let Some(n) = equals {
                    lines.push(format!(
                        "await expect({loc}){not}.toHaveCount({});",
                        args(&[n.to_string()], &timeout)
                    ));
                }
                let poll = |bound: u32, matcher: &str| {
                    format!(
                        "await expect.poll({}){not}.{matcher}({bound});",
                        args(&[format!("() => {loc}.count()")], &timeout)
                    )
                };
                if let Some(min) = min {
                    lines.push(poll(*min, "toBeGreaterThanOrEqual"));
                }
                if let Some(max) = max {
                    lines.push(poll(*max, "toBeLessThanOrEqual"));
                }
            }
            Assertion::State { locator, state } => {
                let loc = self.locator(locator, Ctx::Element)?;
                let (negate, matcher) = match state {
                    ElementState::Visible => (false, "toBeVisible"),
                    ElementState::Hidden => (false, "toBeHidden"),
                    ElementState::Enabled => (false, "toBeEnabled"),
                    ElementState::Disabled => (false, "toBeDisabled"),
                    ElementState::Checked => (false, "toBeChecked"),
                    ElementState::Unchecked => (true, "toBeChecked"),
                    ElementState::Focused => (false, "toBeFocused"),
                    ElementState::Editable => (false, "toBeEditable"),
                };
                let not = if negate != query.not { ".not" } else { "" };
                lines.push(format!(
                    "await expect({loc}){not}.{matcher}({});",
                    args(&[], &timeout)
                ));
            }
            Assertion::Value {
                locator,
                value,
                mode,
            } => {
                let loc = self.locator(locator, Ctx::Field)?;
                let matcher =
                    self.string_matcher(value, mode.unwrap_or(MatchMode::Exact), false)?;
                lines.push(format!(
                    "await expect({loc}){not}.toHaveValue({});",
                    args(&[matcher], &timeout)
                ));
            }
            Assertion::Attribute {
                locator,
                name,
                value,
                mode,
            } => {
                let loc = self.locator(locator, Ctx::Element)?;
                let mut values = vec![self.expr(name)?];
                if let Some(value) = value {
                    values.push(self.string_matcher(
                        value,
                        mode.unwrap_or(MatchMode::Exact),
                        false,
                    )?);
                }
                lines.push(format!(
                    "await expect({loc}){not}.toHaveAttribute({});",
                    args(&values, &timeout)
                ));
            }
            Assertion::Screenshot {
                baseline,
                mode,
                reference,
                clip,
                threshold,
                max_diff_pixels,
                max_diff_ratio,
                mask,
                ..
            } => {
                if let Some(reference) = reference {
                    return Err(Gap::reference(reference));
                }
                let mut options = Vec::new();
                match mode {
                    Some(CaptureMode::FullPage) => options.push(opt("fullPage", "true")),
                    Some(CaptureMode::Element) => {
                        return Err(Gap::of("ref"));
                    }
                    _ => {}
                }
                if let Some(clip) = clip {
                    options.push(opt(
                        "clip",
                        object(&[
                            opt("x", clip.x.to_string()),
                            opt("y", clip.y.to_string()),
                            opt("width", clip.width.to_string()),
                            opt("height", clip.height.to_string()),
                        ]),
                    ));
                }
                if let Some(threshold) = threshold {
                    options.push(opt("threshold", number(*threshold)));
                }
                if let Some(pixels) = max_diff_pixels {
                    options.push(opt("maxDiffPixels", pixels.to_string()));
                }
                if let Some(ratio) = max_diff_ratio {
                    options.push(opt("maxDiffPixelRatio", number(*ratio)));
                }
                options.extend(timeout);
                lines.push(
                    "// nautaz: Nautaz baselines are not interchangeable: create this one with `npx playwright test --update-snapshots`."
                        .into(),
                );
                if !mask.is_empty() {
                    lines.push(
                        "// nautaz: the Nautaz masks (refs or rectangles) are not carried over: add mask locators if needed."
                            .into(),
                    );
                }
                lines.push(format!(
                    "await expect(page){not}.toHaveScreenshot({});",
                    args(&[quote(&format!("{baseline}.png"))], &options)
                ));
            }
        }
        Ok(())
    }

    fn route(&mut self, query: &RouteQuery, lines: &mut Vec<String>) -> Result<(), Gap> {
        match query.action.as_str() {
            "clear" => {
                lines.push("await page.unrouteAll({ behavior: 'ignoreErrors' });".into());
                return Ok(());
            }
            "add" => {}
            _ => {
                return Err(Gap::new(
                    "routeRuleId",
                    "removes a route rule by its id in the recorded session",
                    true,
                ));
            }
        }
        let Some(rule) = &query.rule else {
            return Err(Gap::new(
                "notRepresentable",
                "route add without a rule",
                true,
            ));
        };
        let matcher = match (&rule.url, &rule.url_regex) {
            (Some(url), _) if !url.contains("${") => glob_regex(url),
            (None, Some(regex)) => format!("new RegExp({})", quote(regex)),
            (None, None) => "/.*/".into(),
            _ => {
                return Err(Gap::new(
                    "secretInPattern",
                    "a plan variable inside a route pattern",
                    true,
                ));
            }
        };
        let mut handler = Vec::new();
        if let Some(method) = &rule.method {
            handler.push(format!(
                "if (route.request().method() !== {}) return route.fallback();",
                quote(&method.to_ascii_uppercase())
            ));
        }
        if let Some(kind) = &rule.resource_type {
            let Some(types) = resource_types(kind) else {
                return Err(Gap::new(
                    "resourceType",
                    &format!("resource type {kind} has no Playwright counterpart"),
                    true,
                ));
            };
            let list: Vec<String> = types.iter().map(|t| quote(t)).collect();
            handler.push(format!(
                "if (![{}].includes(route.request().resourceType())) return route.fallback();",
                list.join(", ")
            ));
        }
        if let Some(reason) = &rule.abort {
            handler.push(format!("await route.abort({});", quote(reason)));
        } else if let Some(fulfill) = &rule.fulfill {
            let mut options = Vec::new();
            if let Some(status) = fulfill.status {
                options.push(opt("status", status.to_string()));
            }
            if !fulfill.headers.is_empty() {
                let mut headers = Vec::new();
                for (k, v) in &fulfill.headers {
                    headers.push(opt(&quote(k), self.expr(v)?));
                }
                options.push(opt("headers", object(&headers)));
            }
            if let Some(kind) = &fulfill.content_type {
                options.push(opt("contentType", quote(kind)));
            }
            if let Some(body) = &fulfill.body {
                options.push(opt("body", quote(body)));
            } else if let Some(body) = &fulfill.body_base64 {
                options.push(opt(
                    "body",
                    format!("Buffer.from({}, 'base64')", quote(body)),
                ));
            } else if let Some(file) = &fulfill.body_file {
                let resolved = self.uploads_path(file);
                options.push(opt("path", resolved));
            }
            handler.push(format!("await route.fulfill({});", args(&[], &options)));
        } else {
            let headers = rule
                .continue_with
                .as_ref()
                .map(|c| c.headers.clone())
                .unwrap_or_default();
            if headers.is_empty() {
                handler.push("await route.continue();".into());
            } else {
                let mut pairs = vec![("...route.request().headers()".to_string(), String::new())];
                for (k, v) in &headers {
                    pairs.push((quote(k), self.expr(v)?));
                }
                let inner: Vec<String> = pairs
                    .iter()
                    .map(|(k, v)| {
                        if v.is_empty() {
                            k.clone()
                        } else {
                            format!("{k}: {v}")
                        }
                    })
                    .collect();
                handler.push(format!(
                    "await route.continue({{ headers: {{ {} }} }});",
                    inner.join(", ")
                ));
            }
        }
        lines.push(format!("await page.route({matcher}, async (route) => {{"));
        for line in handler {
            lines.push(format!("  {line}"));
        }
        match rule.times {
            Some(times) => lines.push(format!("}}, {{ times: {times} }});")),
            None => lines.push("});".into()),
        }
        Ok(())
    }

    /// Emulation: media inline, context options hoisted to `test.use`, the rest a gap.
    fn emulation(&mut self, seq: u64, e: &EmulationStep) -> Result<Vec<String>, Gap> {
        let mut lines = Vec::new();
        if e.reset {
            lines.push(
                "// nautaz: emulation reset: test.use options stay for the whole test.".into(),
            );
            lines.push(
                "await page.emulateMedia({ colorScheme: null, reducedMotion: null });".into(),
            );
            lines.push("await context.setOffline(false);".into());
        }
        let mut media = Vec::new();
        if let Some(scheme) = &e.color_scheme {
            media.push(opt("colorScheme", quote(scheme)));
        }
        if let Some(motion) = &e.reduced_motion {
            media.push(opt("reducedMotion", quote(motion)));
        }
        if !media.is_empty() {
            lines.push(format!("await page.emulateMedia({});", object(&media)));
        }
        let mut hoisted = Vec::new();
        if let Some(dpr) = e.dpr {
            self.use_option("deviceScaleFactor", number(dpr));
            hoisted.push("dpr");
        }
        if let Some(agent) = &e.user_agent {
            self.use_option("userAgent", quote(agent));
            hoisted.push("userAgent");
        }
        if let Some(language) = &e.accept_language {
            let first = language.split([',', ';']).next().unwrap_or(language).trim();
            self.use_option("locale", quote(first));
            hoisted.push("acceptLanguage");
        }
        if let Some(zone) = &e.timezone {
            self.use_option("timezoneId", quote(zone));
            hoisted.push("timezone");
        }
        if let Some(touch) = e.touch {
            self.use_option("hasTouch", touch.to_string());
            hoisted.push("touch");
        }
        if !hoisted.is_empty() {
            lines.push(format!(
                "// nautaz: #{seq} emulation of {} applies to the whole test (test.use).",
                hoisted.join(", ")
            ));
        }
        if let Some(geo) = &e.geolocation {
            let mut fields = vec![
                opt("latitude", number(geo.latitude)),
                opt("longitude", number(geo.longitude)),
            ];
            if let Some(accuracy) = geo.accuracy {
                fields.push(opt("accuracy", number(accuracy)));
            }
            lines.push(format!(
                "await context.setGeolocation({});",
                object(&fields)
            ));
        }
        if let Some(permissions) = &e.permissions {
            let mut granted = Vec::new();
            for (name, setting) in permissions {
                if setting == "grant" {
                    match name.as_str() {
                        "clipboard" => {
                            granted.push(quote("clipboard-read"));
                            granted.push(quote("clipboard-write"));
                        }
                        other => granted.push(quote(other)),
                    }
                }
            }
            if !granted.is_empty() {
                lines.push(format!(
                    "await context.grantPermissions([{}]);",
                    granted.join(", ")
                ));
            }
            if permissions.values().any(|s| s != "grant") {
                lines.push(
                    "// nautaz: denied permissions need nothing: Playwright grants none by default."
                        .into(),
                );
            }
        }
        if let Some(network) = &e.network {
            let offline = match network {
                NetworkSpec::Profile(p) if p == "offline" => Some(true),
                NetworkSpec::Profile(p) if p == "none" => Some(false),
                NetworkSpec::Custom(c)
                    if c.latency_ms.is_none()
                        && c.download_kbps.is_none()
                        && c.upload_kbps.is_none() =>
                {
                    Some(c.offline.unwrap_or(false))
                }
                _ => None,
            };
            if let Some(offline) = offline {
                lines.push(format!("await context.setOffline({offline});"));
            }
        }
        if !e.clear.is_empty() {
            lines.push(format!(
                "// nautaz: clears the simulations {} (none was applied here).",
                e.clear.join(", ")
            ));
        }
        let mut missing = Vec::new();
        if matches!(&e.network, Some(NetworkSpec::Custom(c)) if c.latency_ms.is_some() || c.download_kbps.is_some() || c.upload_kbps.is_some())
            || matches!(&e.network, Some(NetworkSpec::Profile(p)) if p != "offline" && p != "none")
        {
            missing.push("network throttling (network)");
        }
        if e.cpu_throttling.is_some() {
            missing.push("CPU throttling (cpuThrottling)");
        }
        for (set, name) in [
            (e.forced_colors.is_some(), "forcedColors"),
            (e.contrast.is_some(), "contrast"),
            (e.reduced_transparency.is_some(), "reducedTransparency"),
            (e.vision_deficiency.is_some(), "visionDeficiency"),
        ] {
            if set {
                missing.push(match name {
                    "forcedColors" => "review simulation forcedColors",
                    "contrast" => "review simulation contrast",
                    "reducedTransparency" => "review simulation reducedTransparency",
                    _ => "review simulation visionDeficiency",
                });
            }
        }
        if !missing.is_empty() {
            let gap = Gap::new("emulationGap", &missing.join(", "), true);
            self.gap_lines(seq, "emulation", &gap, &mut lines);
        }
        Ok(lines)
    }

    /// Comment (+ `test.fixme`) lines of a gap; it is listed as unsupported.
    fn gap_lines(&mut self, seq: u64, op: &str, gap: &Gap, lines: &mut Vec<String>) {
        let message = format!("nautaz: #{seq} {op} has no equivalent ({})", gap.text);
        lines.push(format!("// {message}"));
        if gap.breaks_flow {
            lines.push(format!("test.fixme(true, {});", quote(&message)));
            self.fixme = true;
        }
        self.unsupported
            .push(json!({"seq": seq, "op": op, "reason": gap.reason, "text": gap.text}));
    }

    fn emit(&mut self, mut lines: Vec<String>) {
        // The `// #N op` marker is redundant when the step is only its `nautaz:` note.
        if lines.len() > 1
            && lines[1..]
                .iter()
                .all(|l| l.starts_with("// nautaz: #") || l.starts_with("test.fixme("))
        {
            lines.remove(0);
        }
        for line in lines {
            if line.starts_with("await ") {
                self.statements += 1;
            }
            if line.contains("context.") {
                self.context = true;
            }
            self.body.push(line);
        }
    }

    /// A promoted case step: merged field steps first, then its plan steps one by one.
    fn case_step(&mut self, step: &Value) {
        let seq = step["seq"].as_u64().unwrap_or(0);
        let op = step["op"].as_str().unwrap_or("").to_string();
        let status = step["status"].as_str().unwrap_or("");
        let reason = step["reason"].as_str().unwrap_or("");
        let plan: Vec<Value> = step["plan"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|i| i.as_u64())
            .filter_map(|i| self.case["plan"]["steps"].get(i as usize).cloned())
            .collect();
        let params: Vec<String> = step["gherkin"]["params"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|p| p["value"].as_str().map(str::to_string))
            .collect();
        let mut lines = vec![format!("// #{seq} {op}")];
        if plan.is_empty() {
            if op == "upload" && params.len() == 2 {
                let resolved = self.uploads_path(&params[0]);
                lines.push(format!(
                    "await page.getByLabel({}, {{ exact: true }}).setInputFiles({resolved});",
                    quote(&params[1])
                ));
            } else if status == "omitted" {
                lines.push(format!(
                    "// nautaz: #{seq} {op} omitted ({})",
                    case_reason_text(ReportLocale::En, reason)
                ));
            } else {
                let table = PLAYWRIGHT_GAPS.iter().find(|g| g.op == op);
                let text = if reason.is_empty() {
                    table.map(|g| g.text.to_string()).unwrap_or_else(|| {
                        "Playwright has no counterpart for this step".to_string()
                    })
                } else {
                    case_reason_text(ReportLocale::En, reason)
                };
                let breaks = table.is_none_or(|g| g.breaks_flow);
                let code = if reason.is_empty() {
                    "noEquivalent"
                } else {
                    reason
                };
                self.gap_lines(seq, &op, &Gap::new(code, &text, breaks), &mut lines);
            }
            self.emit(lines);
            return;
        }
        // A fill/type promoted as click(locator) + type(text): one field call.
        if matches!(op.as_str(), "fill" | "type")
            && plan.len() == 2
            && plan[0]["op"] == "click"
            && plan[1]["op"] == "type"
            && let (Ok(locator), Some(text)) = (
                serde_json::from_value::<Locator>(plan[0]["locator"].clone()),
                plan[1]["text"].as_str(),
            )
        {
            let method = if op == "fill" {
                "fill"
            } else {
                "pressSequentially"
            };
            match (self.locator(&locator, Ctx::Field), self.expr(text)) {
                (Ok(loc), Ok(value)) => lines.push(format!("await {loc}.{method}({value});")),
                (Err(gap), _) | (_, Err(gap)) => self.gap_lines(seq, &op, &gap, &mut lines),
            }
            self.emit(lines);
            return;
        }
        if op == "select" && params.len() == 2 && plan.len() == 1 {
            let choice = match (plan[0]["label"].as_str(), plan[0]["value"].as_str()) {
                (Some(label), _) => object(&[opt("label", quote(label))]),
                (None, Some(value)) => quote(value),
                _ => quote(&params[0]),
            };
            lines.push(format!(
                "await page.getByLabel({}, {{ exact: true }}).selectOption({choice});",
                quote(&params[1])
            ));
            self.emit(lines);
            return;
        }
        for value in plan {
            let step_op = value["op"].as_str().unwrap_or(&op).to_string();
            match serde_json::from_value::<PlanStep>(value) {
                Ok(parsed) => match self.step(seq, &parsed) {
                    Ok(code) => lines.extend(code),
                    Err(gap) => self.gap_lines(seq, &step_op, &gap, &mut lines),
                },
                Err(_) => {
                    let gap = Gap::of(&step_op);
                    self.gap_lines(seq, &step_op, &gap, &mut lines);
                }
            }
        }
        self.emit(lines);
    }
}

/// The `@playwright/test` file of a promoted case (see the module docs).
pub fn case_playwright(case: &Value) -> PlaywrightExport {
    let base = case["baseUrl"]
        .as_str()
        .map(|b| b.trim_end_matches('/').to_string());
    let mut generator = Gen {
        case,
        base: base.clone(),
        body: Vec::new(),
        uses: Vec::new(),
        env: Vec::new(),
        unsupported: Vec::new(),
        fixme: false,
        context: false,
        statements: 0,
    };
    if let Some(base) = &base {
        generator.use_option("baseURL", quote(base));
    }
    for name in case["secrets"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| s["name"].as_str())
    {
        generator.secret(name);
    }
    for step in case["steps"].as_array().into_iter().flatten() {
        generator.case_step(step);
    }
    let source = &case["source"];
    let mut out = String::new();
    out.push_str(&format!(
        "// Generated by Nautaz from evidence session {} (#{}–#{}).\n",
        source["session"].as_str().unwrap_or("").replace('\n', " "),
        source["fromSeq"],
        source["untilSeq"]
    ));
    out.push_str("// Review it before running it: nothing runs by itself.\n");
    if !generator.env.is_empty() {
        if generator.env.iter().any(|v| v != UPLOADS_VAR) {
            out.push_str(
                "// Required environment variables (the same as `nautaz gherkin --secret NAME=…`):\n",
            );
        } else {
            out.push_str("// Required environment variables:\n");
        }
        for var in &generator.env {
            if var == UPLOADS_VAR {
                out.push_str(&format!(
                    "//   {var} (the folder with the files to upload, as for `nautaz serve`)\n"
                ));
            } else {
                out.push_str(&format!("//   {var}\n"));
            }
        }
    }
    if !generator.unsupported.is_empty() {
        out.push_str(&format!(
            "// Steps without a Playwright equivalent: {} (see the `nautaz:` comments).\n",
            generator.unsupported.len()
        ));
    }
    out.push_str("import { test, expect } from '@playwright/test';\n");
    if generator.env.iter().any(|v| v == UPLOADS_VAR) {
        out.push_str("import * as path from 'node:path';\n");
    }
    out.push('\n');
    if !generator.uses.is_empty() {
        out.push_str(&format!("test.use({});\n\n", object(&generator.uses)));
    }
    if !generator.env.is_empty() {
        out.push_str(
            "function requiredEnv(name: string, value: string | undefined): string {\n  if (value === undefined || value === '') {\n    throw new Error('Set ' + name + ': see the header of this file.');\n  }\n  return value;\n}\n\n",
        );
        for var in &generator.env {
            out.push_str(&format!(
                "const {var} = requiredEnv({}, process.env.{var});\n",
                quote(var)
            ));
        }
        out.push('\n');
    }
    let name = case["name"].as_str().unwrap_or("Case");
    let fixtures = if generator.context {
        "{ page, context }"
    } else {
        "{ page }"
    };
    out.push_str(&format!("test({}, async ({fixtures}) => {{\n", quote(name)));
    for line in &generator.body {
        out.push_str(&format!("  {line}\n"));
    }
    out.push_str("});\n");
    PlaywrightExport {
        text: out,
        unsupported: generator.unsupported,
        env: generator.env,
        fixme: generator.fixme,
        statements: generator.statements,
    }
}

#[cfg(test)]
#[path = "playwright_tests.rs"]
mod tests;
