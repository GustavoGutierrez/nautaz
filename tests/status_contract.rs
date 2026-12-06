//! Golden contract for the `status` payload (ARQ-11).
//!
//! The fixtures in `tests/fixtures/status/` were captured from the implementation
//! before the `StatusView` split. They are the wire contract: the internal model may
//! move, gain fields or lose `Serialize`, but these bytes must not change. Additive wire
//! fields (F36: `dialog`, `dialogEvents`, `openerSpace`, `policies`, `popupEvents`; F35:
//! `downloads`, `downloadBytesUsed`, `fileChooserEvents`, `uploadArmed`, download policies; F31:
//! `recording`; spec 011: `memory`; spec 014: `navigationEvents[].atMs`; spec 017: `cookieSessions`; spec 026: `routes`, `routeEvents`, `routeEventsDropped`, `policies.routes` and the `emulation` fields `network`, `cpuThrottling`, `geolocation`, `permissions`; spec 027: `policies.evaluate`, `policies.state`) are recorded here explicitly.

use nautaz::{ConsentEvent, Phase, SpaceState, StatusView, Viewport};
use serde_json::Value;

const FIXED_ID: &str = "00000000-0000-4000-8000-000000000001";
const FRAME_GENERATION: u64 = 7;
const NOW_MS: u64 = 1_700_000_000_500;
const LEASE_NOW_MS: u64 = 1_700_000_000_000;

fn base() -> SpaceState {
    let mut state = SpaceState::new(Viewport::default());
    state.id = FIXED_ID.to_string();
    state
}

fn created() -> SpaceState {
    base()
}

fn loading() -> SpaceState {
    let mut state = base();
    state.begin_navigation("https://example.test/loading".into());
    state
}

fn loaded() -> SpaceState {
    let mut state = base();
    state.begin_navigation("https://example.test/start".into());
    state.observe_redirect("https://example.test/moved");
    state.observe_navigation_start("https://example.test/start");
    state.observe_title("Loaded page");
    state.observe_load_end("https://example.test/final");
    state.observe_loading_state(false, true, false);
    state.cursor = Some((120, 280));
    state.emulation.dpr = Some(2.0);
    state.emulation.color_scheme = Some("dark".into());
    state
        .claim_lease("agent-a", 60_000, LEASE_NOW_MS, "tok-secret")
        .expect("lease");
    state.consent.push(ConsentEvent {
        timestamp_ms: LEASE_NOW_MS,
        action: "reject".into(),
        target: "selector".into(),
        target_ref: None,
        target_selector: Some("#reject-all".into()),
        target_text: None,
        url: "https://example.test/final".into(),
        navigation_id: 1,
        result: "clicked".into(),
    });
    state
}

fn failed() -> SpaceState {
    let mut state = base();
    state.begin_navigation("https://example.test/broken".into());
    state.observe_navigation_start("https://example.test/broken");
    state.observe_load_failure("https://example.test/broken", "net::ERR_CONNECTION_REFUSED");
    state
}

fn closing() -> SpaceState {
    let mut state = base();
    state.phase = Phase::Closing;
    state
}

fn states() -> [(&'static str, SpaceState); 5] {
    [
        ("created", created()),
        ("loading", loading()),
        ("loaded", loaded()),
        ("failed", failed()),
        ("closing", closing()),
    ]
}

fn status_json(state: &SpaceState) -> Value {
    pin_clock(state.to_json_at(FRAME_GENERATION, NOW_MS))
}

/// Spec 014: `navigationEvents[].atMs` is the engine clock; pinned for the golden bytes.
fn pin_clock(mut value: Value) -> Value {
    for event in value["navigationEvents"]
        .as_array_mut()
        .into_iter()
        .flatten()
    {
        event["atMs"] = serde_json::json!(NOW_MS);
    }
    value
}

fn fixture_path(name: &str) -> String {
    format!(
        "{}/tests/fixtures/status/{name}.json",
        env!("CARGO_MANIFEST_DIR")
    )
}

#[test]
fn status_json_matches_golden_fixtures() {
    for (name, state) in states() {
        // Windows checkouts may materialize the fixture with CRLF because of git's
        // autocrlf setting; the golden bytes are defined with LF.
        let expected = std::fs::read_to_string(fixture_path(name))
            .unwrap_or_else(|error| panic!("missing fixture {name}: {error}"))
            .replace("\r\n", "\n");
        let actual = serde_json::to_string_pretty(&status_json(&state)).expect("serialize status");
        assert_eq!(
            actual.trim_end(),
            expected.trim_end(),
            "status fixture {name} drifted"
        );
    }
}

#[test]
fn status_json_never_leaks_the_lease_token() {
    let json = status_json(&loaded()).to_string();
    assert!(!json.contains("tok-secret"), "{json}");
}

#[test]
fn status_view_matches_status_json() {
    for (name, state) in states() {
        let view: StatusView = state.status_view(FRAME_GENERATION, NOW_MS);
        let expected = status_json(&state);
        let actual = pin_clock(serde_json::to_value(&view).expect("status view"));
        assert_eq!(actual, expected, "StatusView value drifted for {name}");
        let actual = serde_json::to_string_pretty(&actual).expect("status view json");
        let expected = serde_json::to_string_pretty(&expected).expect("status json");
        assert_eq!(actual, expected, "StatusView bytes drifted for {name}");
    }
}
