//! Spec 050 (P01–P09) TDD: a promoted case as a `@playwright/test` file.

use super::*;
use serde_json::json;

const BASE: &str = "http://127.0.0.1:8080";

/// A case whose every plan step is its own case step (seq 1, 2, …).
fn case(plan: Vec<Value>) -> Value {
    let steps: Vec<Value> = plan
        .iter()
        .enumerate()
        .map(|(i, step)| {
            json!({"seq": i + 1, "op": step["op"], "phase": "when", "status": "ok",
                   "reason": null, "gherkin": null, "plan": [i], "failedInSource": false})
        })
        .collect();
    json!({"schema": CASE_SCHEMA, "name": "Case", "automatic": false,
           "source": {"session": "abcdef12-0000", "space": "s1", "fromSeq": 1, "untilSeq": steps.len()},
           "baseUrl": BASE, "steps": steps,
           "plan": {"deadlineMs": 60000, "stopOnError": true, "steps": plan,
                    "variables": {"baseUrl": BASE}},
           "secrets": [], "review": [], "unsupported": [], "omitted": []})
}

fn ts(plan: Vec<Value>) -> String {
    case_playwright(&case(plan)).text
}

fn has(text: &str, needle: &str) {
    assert!(text.contains(needle), "missing {needle:?} in:\n{text}");
}

fn expect_step(assert: Value) -> Value {
    json!({"op": "expect", "assert": assert})
}

#[test]
fn p01_one_test_importing_only_playwright_test() {
    let text = ts(vec![json!({"op": "navigate", "url": "${baseUrl}/login"})]);
    let imports: Vec<&str> = text.lines().filter(|l| l.starts_with("import ")).collect();
    assert_eq!(
        imports,
        vec!["import { test, expect } from '@playwright/test';"],
        "{text}"
    );
    assert_eq!(text.matches("\ntest('").count(), 1, "{text}");
    has(&text, "test('Case', async ({ page }) => {");
    has(&text, "test.use({ baseURL: 'http://127.0.0.1:8080' });");
    has(&text, "  await page.goto('/login');");
    assert!(text.ends_with("});\n"), "{text}");
}

#[test]
fn p02_locators_map_to_get_by_role_text_and_locator_with_nautaz_exactness() {
    let click = |locator: Value| json!({"op": "click", "locator": locator});
    let text = ts(vec![
        click(json!({"role": "button", "name": "Sign in"})),
        click(json!({"role": "link", "name": "Help", "exact": false})),
        click(json!({"role": "button"})),
        click(json!({"text": "More"})),
        click(json!({"text": "Exactly", "exact": true})),
        click(json!({"selector": "#go > a"})),
        click(json!({"name": "Menu"})),
    ]);
    has(
        &text,
        "await page.getByRole('button', { name: 'Sign in', exact: true }).click();",
    );
    has(
        &text,
        "await page.getByRole('link', { name: 'Help' }).click();",
    );
    has(&text, "await page.getByRole('button').click();");
    has(&text, "await page.getByText('More').click();");
    has(
        &text,
        "await page.getByText('Exactly', { exact: true }).click();",
    );
    has(&text, "await page.locator('#go > a').click();");
    has(
        &text,
        "await page.getByText('Menu', { exact: true }).click();",
    );
}

#[test]
fn p02_strings_are_escaped_quotes_backslashes_newlines() {
    let text = ts(vec![json!({"op": "click", "locator":
        {"role": "button", "name": "It's a \\ \"b\"\nline\u{2028}"}})]);
    has(
        &text,
        r#"page.getByRole('button', { name: 'It\'s a \\ "b"\nline\u2028', exact: true })"#,
    );
    let name = ts(vec![json!({"op": "navigate", "url": "${baseUrl}/a"})]);
    let mut c = case(vec![json!({"op": "navigate", "url": "${baseUrl}/a"})]);
    c["name"] = json!("Bob's \\ test");
    let named = case_playwright(&c).text;
    has(&named, r"test('Bob\'s \\ test', async ({ page }) => {");
    assert!(name.contains("test('Case'"));
}

#[test]
fn p02_a_selector_only_step_of_gherkin_is_exported() {
    let timeline = json!({"schema": EVIDENCE_SCHEMA, "session": "abcdef12-0000", "space": "s1",
    "entries": [
        {"seq": 1, "kind": "command", "op": "navigate", "args": {"url": format!("{BASE}/")},
         "ok": true, "durationMs": 10, "atMs": 1},
        {"seq": 2, "kind": "command", "op": "click", "args": {"locator": {"selector": "h1.title"}},
         "ok": true, "durationMs": 10, "atMs": 2},
    ]});
    let promoted = promote_case(
        &timeline,
        &PromoteOptions {
            base_url: Some(BASE.into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(promoted["steps"][1]["reason"], "selectorOnly");
    let export = case_playwright(&promoted);
    has(&export.text, "await page.locator('h1.title').click();");
    assert!(export.unsupported.is_empty(), "{:?}", export.unsupported);
}

#[test]
fn p03_actions_map_to_playwright_calls() {
    let text = ts(vec![
        json!({"op": "navigate", "url": "https://other.example/x?q=1"}),
        json!({"op": "click", "locator": {"role": "button", "name": "Go"}, "clickCount": 2}),
        json!({"op": "click", "locator": {"role": "button", "name": "Go"}, "button": "right",
               "modifiers": {"shift": true, "control": true}}),
        json!({"op": "click", "x": 10, "y": 20}),
        json!({"op": "hover", "locator": {"text": "Menu"}}),
        json!({"op": "press", "key": "Shift+Tab"}),
        json!({"op": "type", "text": "hello"}),
        json!({"op": "drag", "from": {"locator": {"text": "A"}}, "to": {"locator": {"text": "B"}}}),
        json!({"op": "drag", "from": {"x": 1, "y": 2}, "to": {"x": 30, "y": 40}, "steps": 5}),
        json!({"op": "scrollTo", "locator": {"selector": "#end"}}),
        json!({"op": "scrollBy", "dy": 300}),
        json!({"op": "touch", "gesture": {"kind": "tap", "x": 5, "y": 6}}),
    ]);
    has(&text, "await page.goto('https://other.example/x?q=1');");
    has(
        &text,
        "await page.getByRole('button', { name: 'Go', exact: true }).dblclick();",
    );
    has(
        &text,
        "await page.getByRole('button', { name: 'Go', exact: true }).click({ button: 'right', modifiers: ['Shift', 'Control'] });",
    );
    has(&text, "await page.mouse.click(10, 20);");
    has(&text, "await page.getByText('Menu').hover();");
    has(&text, "await page.keyboard.press('Shift+Tab');");
    has(&text, "await page.keyboard.type('hello');");
    has(
        &text,
        "await page.getByText('A').dragTo(page.getByText('B'));",
    );
    has(&text, "await page.mouse.move(1, 2);");
    has(&text, "await page.mouse.down();");
    has(&text, "await page.mouse.move(30, 40, { steps: 5 });");
    has(&text, "await page.mouse.up();");
    has(
        &text,
        "await page.locator('#end').scrollIntoViewIfNeeded();",
    );
    has(
        &text,
        "await page.evaluate(([dx, dy]) => window.scrollBy(dx, dy), [0, 300]);",
    );
    has(&text, "await page.touchscreen.tap(5, 6);");
    has(&text, "hasTouch: true");
}

#[test]
fn p03_fill_type_select_and_upload_use_the_case_field() {
    // promote_case writes a fill as click + type on the field, a select and an upload with
    // the field in their Gherkin parameters.
    let timeline = json!({"schema": EVIDENCE_SCHEMA, "session": "abcdef12-0000", "space": "s1",
    "entries": [
        {"seq": 1, "kind": "command", "op": "fill", "args": {"ref": "r1", "text": "[redacted]"},
         "ok": true, "durationMs": 10, "atMs": 1, "data": {"target": {"role": "textbox", "name": "Email"}}},
        {"seq": 2, "kind": "command", "op": "type", "args": {"locator": {"role": "textbox", "name": "Note"}, "text": "[redacted]"},
         "ok": true, "durationMs": 10, "atMs": 2},
        {"seq": 3, "kind": "command", "op": "select", "args": {"ref": "r2", "label": "Express"},
         "ok": true, "durationMs": 10, "atMs": 3, "data": {"target": {"role": "combobox", "name": "Shipping"}}},
        {"seq": 4, "kind": "command", "op": "upload", "args": {"files": ["report.pdf"]},
         "ok": true, "durationMs": 10, "atMs": 4, "data": {"target": {"role": "button", "name": "Attach"}}},
    ]});
    let promoted = promote_case(&timeline, &PromoteOptions::default()).unwrap();
    let export = case_playwright(&promoted);
    let text = &export.text;
    has(
        text,
        "await page.getByRole('textbox', { name: 'Email', exact: true }).fill(NAUTAZ_SECRET_EMAIL);",
    );
    has(
        text,
        "await page.getByRole('textbox', { name: 'Note', exact: true }).pressSequentially(NAUTAZ_SECRET_NOTE);",
    );
    has(
        text,
        "await page.getByLabel('Shipping', { exact: true }).selectOption({ label: 'Express' });",
    );
    has(
        text,
        "await page.getByLabel('Attach', { exact: true }).setInputFiles(path.join(NAUTAZ_UPLOADS, 'report.pdf'));",
    );
    assert!(export.unsupported.is_empty(), "{:?}", export.unsupported);
}

#[test]
fn p03_upload_and_body_file_resolve_under_nautaz_uploads() {
    // Nautaz upload paths are relative to its uploads folder (`NAUTAZ_UPLOADS`): the file
    // reads the same variable, so it runs unedited wherever that folder is set.
    let timeline = json!({"schema": EVIDENCE_SCHEMA, "session": "abcdef12-0000", "space": "s1",
    "entries": [
        {"seq": 1, "kind": "command", "op": "upload", "args": {"files": ["docs/report.pdf"]},
         "ok": true, "durationMs": 10, "atMs": 1, "data": {"target": {"role": "button", "name": "Attach"}}},
    ]});
    let export = case_playwright(&promote_case(&timeline, &PromoteOptions::default()).unwrap());
    let text = &export.text;
    has(text, "import * as path from 'node:path';");
    has(
        text,
        "//   NAUTAZ_UPLOADS (the folder with the files to upload, as for `nautaz serve`)",
    );
    has(
        text,
        "const NAUTAZ_UPLOADS = requiredEnv('NAUTAZ_UPLOADS', process.env.NAUTAZ_UPLOADS);",
    );
    has(
        text,
        "setInputFiles(path.join(NAUTAZ_UPLOADS, 'docs/report.pdf'));",
    );
    assert!(!text.contains("make it relative"), "{text}");
    assert!(!text.contains("test.fixme"), "{text}");
    assert_eq!(export.env, vec!["NAUTAZ_UPLOADS".to_string()]);

    let text = ts(vec![json!({"op": "route", "action": "add",
        "rule": {"url": "**/a.json", "fulfill": {"status": 200, "bodyFile": "mocks/a.json"}}})]);
    has(&text, "path: path.join(NAUTAZ_UPLOADS, 'mocks/a.json')");
    has(&text, "import * as path from 'node:path';");
    assert!(!text.contains("make the path relative"), "{text}");

    // Without files nothing else is imported (P01).
    let text = ts(vec![json!({"op": "navigate", "url": "${baseUrl}/"})]);
    assert!(
        !text.contains("node:path") && !text.contains("NAUTAZ_UPLOADS"),
        "{text}"
    );
}

#[test]
fn p04_expect_kinds_and_not() {
    let loc = json!({"role": "textbox", "name": "City"});
    let text = ts(vec![
        expect_step(json!({"kind": "text", "text": "Welcome"})),
        json!({"op": "expect", "assert": {"kind": "text", "text": "Gone"}, "not": true}),
        expect_step(
            json!({"kind": "text", "text": "Hi", "match": "exact", "locator": {"selector": "h1"}}),
        ),
        expect_step(json!({"kind": "text", "text": "hi", "ignoreCase": true})),
        expect_step(json!({"kind": "url", "url": "/cart"})),
        expect_step(json!({"kind": "url", "url": format!("{BASE}/home"), "match": "equals"})),
        expect_step(json!({"kind": "title", "title": "Home", "match": "exact"})),
        expect_step(json!({"kind": "title", "title": "Ho.me"})),
        expect_step(json!({"kind": "count", "locator": {"selector": "li"}, "equals": 3})),
        expect_step(json!({"kind": "count", "locator": {"selector": "li"}, "min": 1, "max": 4})),
        expect_step(json!({"kind": "state", "locator": loc, "state": "visible"})),
        expect_step(json!({"kind": "state", "locator": loc, "state": "unchecked"})),
        json!({"op": "expect", "assert": {"kind": "state", "locator": loc, "state": "disabled"}, "not": true}),
        expect_step(json!({"kind": "value", "locator": loc, "value": "Madrid"})),
        expect_step(json!({"kind": "value", "locator": loc, "value": "Mad", "match": "contains"})),
        expect_step(
            json!({"kind": "attribute", "locator": loc, "name": "aria-invalid", "value": "true"}),
        ),
        expect_step(json!({"kind": "attribute", "locator": loc, "name": "required"})),
        json!({"op": "expect", "assert": {"kind": "url", "url": "^https://", "match": "regex"},
               "timeoutMs": 2000}),
    ]);
    has(
        &text,
        "await expect(page.locator('body')).toContainText('Welcome');",
    );
    has(
        &text,
        "await expect(page.locator('body')).not.toContainText('Gone');",
    );
    has(&text, "await expect(page.locator('h1')).toHaveText('Hi');");
    has(
        &text,
        "await expect(page.locator('body')).toContainText('hi', { ignoreCase: true });",
    );
    has(&text, r"await expect(page).toHaveURL(/\/cart/);");
    has(&text, "await expect(page).toHaveURL('/home');");
    has(&text, "await expect(page).toHaveTitle('Home');");
    has(&text, r"await expect(page).toHaveTitle(/Ho\.me/);");
    has(&text, "await expect(page.locator('li')).toHaveCount(3);");
    has(
        &text,
        "await expect.poll(() => page.locator('li').count()).toBeGreaterThanOrEqual(1);",
    );
    has(
        &text,
        "await expect.poll(() => page.locator('li').count()).toBeLessThanOrEqual(4);",
    );
    let city = "page.getByRole('textbox', { name: 'City', exact: true })";
    has(&text, &format!("await expect({city}).toBeVisible();"));
    has(&text, &format!("await expect({city}).not.toBeChecked();"));
    has(&text, &format!("await expect({city}).not.toBeDisabled();"));
    has(
        &text,
        &format!("await expect({city}).toHaveValue('Madrid');"),
    );
    has(&text, &format!("await expect({city}).toHaveValue(/Mad/);"));
    has(
        &text,
        &format!("await expect({city}).toHaveAttribute('aria-invalid', 'true');"),
    );
    has(
        &text,
        &format!("await expect({city}).toHaveAttribute('required');"),
    );
    has(
        &text,
        "await expect(page).toHaveURL(new RegExp('^https://'), { timeout: 2000 });",
    );
}

#[test]
fn p04_screenshot_assertion_says_the_baseline_is_recreated() {
    let text = ts(vec![expect_step(
        json!({"kind": "screenshot", "baseline": "home", "mode": "fullPage", "maxDiffPixels": 10}),
    )]);
    has(&text, "--update-snapshots");
    has(
        &text,
        "await expect(page).toHaveScreenshot('home.png', { fullPage: true, maxDiffPixels: 10 });",
    );
}

#[test]
fn p05_waits_are_never_dropped() {
    let wait = |condition: Value| json!({"op": "wait", "condition": condition});
    let text = ts(vec![
        wait(json!({"kind": "load"})),
        wait(json!({"kind": "domReady"})),
        wait(json!({"kind": "networkQuiet", "idleMs": 500})),
        wait(json!({"kind": "url", "url": "/done"})),
        wait(json!({"kind": "url", "url": format!("{BASE}/done"), "mode": "equals"})),
        wait(json!({"kind": "text", "text": "Ready"})),
        wait(json!({"kind": "selector", "selector": "#app"})),
        wait(json!({"kind": "role", "role": "button", "name": "Save"})),
    ]);
    has(&text, "await page.waitForLoadState('load');");
    has(&text, "await page.waitForLoadState('domcontentloaded');");
    has(&text, "// nautaz: networkQuiet");
    has(&text, "await page.waitForLoadState('networkidle');");
    has(&text, r"await page.waitForURL(/\/done/);");
    has(&text, "await page.waitForURL('/done');");
    has(
        &text,
        "await expect(page.getByText('Ready').first()).toBeVisible();",
    );
    has(
        &text,
        "await expect(page.locator('#app').first()).toBeVisible();",
    );
    has(
        &text,
        "await expect(page.getByRole('button', { name: 'Save' }).first()).toBeVisible();",
    );
}

#[test]
fn p06_secrets_are_env_variables_listed_in_the_header_and_never_values() {
    let timeline = json!({"schema": EVIDENCE_SCHEMA, "session": "abcdef12-0000", "space": "s1",
    "entries": [
        {"seq": 1, "kind": "command", "op": "navigate", "args": {"url": "https://x.test/?token=[redacted]"},
         "ok": true, "durationMs": 10, "atMs": 1},
        {"seq": 2, "kind": "command", "op": "fill", "args": {"ref": "r1", "text": "[redacted]"},
         "ok": true, "durationMs": 10, "atMs": 2, "data": {"target": {"role": "textbox", "name": "Password"}}},
    ]});
    let promoted = promote_case(&timeline, &PromoteOptions::default()).unwrap();
    let export = case_playwright(&promoted);
    let text = &export.text;
    assert_eq!(
        export.env,
        vec!["NAUTAZ_SECRET_URL_1", "NAUTAZ_SECRET_PASSWORD"],
        "{text}"
    );
    let header: String = text.lines().take_while(|l| l.starts_with("//")).collect();
    has(&header, "NAUTAZ_SECRET_URL_1");
    has(&header, "NAUTAZ_SECRET_PASSWORD");
    has(
        text,
        "const NAUTAZ_SECRET_PASSWORD = requiredEnv('NAUTAZ_SECRET_PASSWORD', process.env.NAUTAZ_SECRET_PASSWORD);",
    );
    has(text, "await page.goto(NAUTAZ_SECRET_URL_1);");
    assert!(!text.contains("redacted"), "{text}");
    assert!(!text.contains("${"), "{text}");
    // Secret values the generator could only have copied from the case never appear in any
    // encoding (the evidence holds none; a value set in a variable must not leak either).
    let mut leaky = case(vec![json!({"op": "type", "text": "${secret_TOKEN}"})]);
    leaky["secrets"] = json!([{"name": "TOKEN"}]);
    leaky["plan"]["variables"]["secret_TOKEN"] = json!("s3cr3t/v@lue");
    let text = case_playwright(&leaky).text;
    for form in [
        "s3cr3t/v@lue",
        "s3cr3t%2Fv%40lue",
        "\"s3cr3t/v@lue\"",
        "czNjcjN0L3ZAbHVl",
    ] {
        assert!(!text.contains(form), "{form} in {text}");
    }
    has(&text, "await page.keyboard.type(NAUTAZ_SECRET_TOKEN);");
}

#[test]
fn p07_route_and_emulation_map_or_are_fixme_with_the_reason() {
    let route = |rule: Value| json!({"op": "route", "action": "add", "rule": rule});
    let text = ts(vec![
        route(json!({"url": "**/api/*", "abort": "failed", "times": 1})),
        route(json!({"urlRegex": "/data$", "method": "POST",
            "fulfill": {"status": 201, "body": "{\"ok\":true}", "contentType": "application/json"}})),
        route(json!({"url": "https://a.test/x", "continue": {"headers": {"x-test": "1"}}})),
        json!({"op": "route", "action": "clear"}),
        json!({"op": "emulation", "colorScheme": "dark", "timezone": "Europe/Madrid", "dpr": 2.0}),
        json!({"op": "emulation", "geolocation": {"latitude": 40.4, "longitude": -3.7},
               "permissions": {"geolocation": "grant"}}),
        json!({"op": "emulation", "network": "offline"}),
        json!({"op": "emulation", "cpuThrottling": 4.0}),
        json!({"op": "emulation", "visionDeficiency": "deuteranopia"}),
    ]);
    has(
        &text,
        r"await page.route(/^.*\/api\/.*$/, async (route) => {",
    );
    has(&text, "await route.abort('failed');");
    has(&text, "}, { times: 1 });");
    has(
        &text,
        "await page.route(new RegExp('/data$'), async (route) => {",
    );
    has(
        &text,
        "if (route.request().method() !== 'POST') return route.fallback();",
    );
    has(
        &text,
        r#"await route.fulfill({ status: 201, contentType: 'application/json', body: '{"ok":true}' });"#,
    );
    has(
        &text,
        "await route.continue({ headers: { ...route.request().headers(), 'x-test': '1' } });",
    );
    has(
        &text,
        "await page.unrouteAll({ behavior: 'ignoreErrors' });",
    );
    has(&text, "await page.emulateMedia({ colorScheme: 'dark' });");
    has(&text, "timezoneId: 'Europe/Madrid'");
    has(&text, "deviceScaleFactor: 2");
    has(
        &text,
        "await context.setGeolocation({ latitude: 40.4, longitude: -3.7 });",
    );
    has(&text, "await context.grantPermissions(['geolocation']);");
    has(&text, "await context.setOffline(true);");
    has(&text, "async ({ page, context }) => {");
    has(&text, "test.fixme(true, 'nautaz: #8 emulation");
    has(&text, "cpuThrottling");
    has(&text, "test.fixme(true, 'nautaz: #9 emulation");
    has(&text, "visionDeficiency");
}

#[test]
fn p08_steps_without_equivalent_are_comments_and_fixme_never_dropped() {
    let text_case = case(vec![
        json!({"op": "click", "ref": "r12"}),
        json!({"op": "click", "ref": "f2:r3"}),
        json!({"op": "snapshot"}),
        json!({"op": "canopy", "action": "measure"}),
        json!({"op": "touch", "gesture": {"kind": "swipe", "from": {"x": 1, "y": 1}, "to": {"x": 1, "y": 90}}}),
    ]);
    let export = case_playwright(&text_case);
    let text = &export.text;
    has(
        text,
        "// nautaz: #1 click has no equivalent (element known only by a ref of the recorded session)",
    );
    has(text, "test.fixme(true, 'nautaz: #1 click has no equivalent");
    has(
        text,
        "// nautaz: #2 click has no equivalent (element in a cross-origin frame",
    );
    has(
        text,
        "// nautaz: #3 snapshot has no equivalent (read-only observation",
    );
    has(text, "// nautaz: #4 canopy has no equivalent");
    has(text, "// nautaz: #5 touch has no equivalent");
    // Read-only and overlay steps do not break the flow.
    assert!(!text.contains("test.fixme(true, 'nautaz: #3"), "{text}");
    assert!(!text.contains("test.fixme(true, 'nautaz: #4"), "{text}");
    let listed: Vec<(u64, String)> = export
        .unsupported
        .iter()
        .map(|u| {
            (
                u["seq"].as_u64().unwrap(),
                u["reason"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    assert_eq!(
        listed.iter().map(|(s, _)| *s).collect::<Vec<_>>(),
        vec![1, 2, 3, 4, 5]
    );
    assert_eq!(listed[0].1, "refOnly");
    assert_eq!(listed[1].1, "crossOriginFrameRef");
    assert!(export.fixme);
}

#[test]
fn p08_case_steps_without_plan_are_listed_with_their_reason() {
    let mut c = case(vec![json!({"op": "navigate", "url": "${baseUrl}/"})]);
    c["steps"]
        .as_array_mut()
        .unwrap()
        .push(json!({"seq": 9, "op": "audit", "phase": "then",
        "status": "unsupported", "reason": "auditFinding", "gherkin": null, "plan": [],
        "failedInSource": false}));
    c["steps"]
        .as_array_mut()
        .unwrap()
        .push(json!({"seq": 10, "op": "snapshot", "phase": "when",
        "status": "omitted", "reason": "readOnly", "gherkin": null, "plan": [],
        "failedInSource": false}));
    let export = case_playwright(&c);
    has(
        &export.text,
        "// nautaz: #9 audit has no equivalent (audit finding: check it with the audit command)",
    );
    has(&export.text, "test.fixme(true, 'nautaz: #9 audit");
    has(
        &export.text,
        "// nautaz: #10 snapshot omitted (read-only observation, not replayed)",
    );
    let seqs: Vec<u64> = export
        .unsupported
        .iter()
        .map(|u| u["seq"].as_u64().unwrap())
        .collect();
    assert_eq!(seqs, vec![9], "{:?}", export.unsupported);
}

#[test]
fn p08_every_plan_op_has_a_mapping_or_a_no_equivalent_reason() {
    // The protocol's own list of plan ops: serde names every variant it accepts.
    let error = serde_json::from_value::<PlanStep>(json!({"op": "__none__"}))
        .unwrap_err()
        .to_string();
    let ops: Vec<String> = error
        .split('`')
        .skip(3)
        .step_by(2)
        .map(str::to_string)
        .collect();
    assert!(ops.len() >= 27, "{error}");
    for op in &ops {
        let mapped = PLAYWRIGHT_MAPPINGS.iter().any(|m| m.op == op);
        let gap = PLAYWRIGHT_GAPS.iter().any(|g| g.op == op);
        assert!(
            mapped || gap,
            "plan op {op:?} has no Playwright mapping and no no-equivalent reason"
        );
    }
    for gap in PLAYWRIGHT_GAPS {
        assert!(!gap.reason.is_empty() && !gap.text.is_empty(), "{}", gap.op);
    }
}

#[test]
fn p09_same_case_same_bytes_and_stable_format() {
    let plan = vec![
        json!({"op": "navigate", "url": "${baseUrl}/login"}),
        json!({"op": "click", "locator": {"role": "button", "name": "Go"}}),
        expect_step(json!({"kind": "text", "text": "Done"})),
    ];
    let a = ts(plan.clone());
    let b = ts(plan);
    assert_eq!(a, b);
    for line in a.lines() {
        assert!(!line.contains('\t'), "{line}");
        assert!(!line.ends_with(' '), "{line:?}");
        let indent = line.len() - line.trim_start().len();
        assert_eq!(indent % 2, 0, "{line:?}");
        if line.trim_start().starts_with("await ") {
            assert!(line.ends_with(';'), "{line}");
        }
    }
}

#[test]
fn p03_mapping_table_lists_every_entry_once() {
    let table = playwright_mapping_table();
    for m in PLAYWRIGHT_MAPPINGS {
        assert!(table.contains(&format!("| `{}`", m.op)), "{}", m.op);
    }
    for g in PLAYWRIGHT_GAPS {
        assert!(table.contains(&format!("`{}`", g.op)), "{}", g.op);
    }
    assert!(table.starts_with("| Nautaz | Playwright |"), "{table}");
}

#[test]
fn p03_the_skill_reference_carries_the_generated_mapping_table() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../skills/nautaz-browser/references/gherkin.md"
    );
    // A Windows checkout may convert the doc to CRLF; the table content is what matters.
    let doc = std::fs::read_to_string(path).unwrap().replace("\r\n", "\n");
    let start = "<!-- playwright-mappings:start (generated: playwright_mapping_table) -->\n";
    let end = "<!-- playwright-mappings:end -->";
    let table = playwright_mapping_table();
    let block = doc
        .split_once(start)
        .and_then(|(_, rest)| rest.split_once(end))
        .map(|(block, _)| block);
    assert_eq!(
        block,
        Some(table.as_str()),
        "update the table in {path} to:\n{table}"
    );
}
