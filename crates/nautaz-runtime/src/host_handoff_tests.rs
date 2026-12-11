use super::*;
use crate::engine::FakeEngine;
use std::sync::atomic::{AtomicU64, Ordering};

/// A fake world: spaces `s<n>`, an optional lease per space (token `tok-<n>`), the
/// commands that reached the engine and a navigation id per space.
#[derive(Default)]
struct World {
    next: u64,
    spaces: BTreeMap<String, Option<(String, String)>>,
    seen: Vec<Value>,
    navigation: u64,
}

type Shared = Arc<Mutex<World>>;

fn host(window: bool) -> (HostEngine<FakeEngine>, Shared) {
    let world: Shared = Arc::new(Mutex::new(World::default()));
    let w = world.clone();
    let leases = world.clone();
    let mut fake = FakeEngine::new(move |command| {
        let mut w = w.lock().unwrap();
        w.seen.push(serde_json::to_value(command).unwrap());
        let lease_ok = |w: &World, space: &str, lease: Option<&str>| match w.spaces.get(space) {
            None => Err(CommandError::new("INVALID_ARGUMENT", "Unknown space")),
            Some(Some((_, token))) if lease != Some(token.as_str()) => {
                Err(CommandError::lease_required())
            }
            _ => Ok(()),
        };
        match command {
            Command::Create { .. } => {
                w.next += 1;
                let id = format!("s{}", w.next);
                w.spaces.insert(id.clone(), None);
                Ok(json!({"space": id}))
            }
            Command::Close { space, lease } => {
                lease_ok(&w, space, lease.as_deref())?;
                w.spaces.remove(space);
                Ok(json!({"closed": true}))
            }
            Command::Claim { space, owner, .. } => {
                let token = format!("tok-{space}");
                w.spaces
                    .insert(space.clone(), Some((owner.clone(), token.clone())));
                Ok(json!({"lease": token}))
            }
            Command::Release { space, .. } => {
                w.spaces.insert(space.clone(), None);
                Ok(json!({"released": true}))
            }
            Command::Status { space } => match w.spaces.get(space) {
                None => Err(CommandError::new("INVALID_ARGUMENT", "Unknown space")),
                Some(lease) => Ok(json!({
                    "id": space,
                    "url": "https://a.test/after",
                    "navigationId": w.navigation,
                    "leaseOwner": lease.as_ref().map(|(owner, _)| owner.clone()),
                })),
            },
            Command::List => Ok(json!(
                w.spaces
                    .keys()
                    .map(|id| json!({"id": id}))
                    .collect::<Vec<_>>()
            )),
            Command::Handoff(query) => {
                if query.requires_lease() {
                    lease_ok(&w, &query.space, query.lease.as_deref())?;
                }
                let owner = w.spaces[&query.space].as_ref().map(|(o, _)| o.clone());
                Ok(
                    json!({"leaseOwner": owner, "navigationId": w.navigation, "url": "https://a.test/"}),
                )
            }
            Command::Navigate { space, lease, .. } | Command::Click { space, lease, .. } => {
                lease_ok(&w, space, lease.as_deref())?;
                Ok(json!({"ok": true}))
            }
            Command::Plan { steps, .. } => Ok(json!({
                "completed": true,
                "steps": steps.iter().map(|s| json!({"op": s.op_name(), "ok": true})).collect::<Vec<_>>(),
                "variables": {},
            })),
            Command::Capabilities => Ok(json!({"commands": []})),
            _ => Ok(json!({})),
        }
    });
    fake.lease_of = Some(Box::new(move |space| {
        let w = leases.lock().unwrap();
        w.spaces
            .get(space)?
            .as_ref()
            .map(|(_, token)| token.clone())
    }));
    let root = std::env::temp_dir().join(format!("nautaz-host-{}", uuid::Uuid::new_v4()));
    let host = HostEngine::new(fake, crate::retention::QuotaPolicy::default(), root)
        .with_fact("window", json!({"present": window}));
    (host, world)
}

fn cmd(value: Value) -> Command {
    serde_json::from_value(value).unwrap()
}

fn mcp() -> ClientTag {
    ClientTag {
        id: "m-1".into(),
        kind: "mcp".into(),
        name: Some("user".into()),
        version: None,
    }
}

fn cli() -> ClientTag {
    ClientTag {
        id: "c-1".into(),
        kind: "cli".into(),
        name: None,
        version: None,
    }
}

fn run(
    host: &mut HostEngine<FakeEngine>,
    client: Option<&ClientTag>,
    value: Value,
) -> Result<Value, CommandError> {
    host.execute_tagged(cmd(value), ActivitySource::Socket, client)
}

fn engine_saw(world: &Shared, method: &str) -> usize {
    world
        .lock()
        .unwrap()
        .seen
        .iter()
        .filter(|c| c["method"] == method)
        .count()
}

#[test]
fn n01_n02_named_create_reuse_and_taken_names() {
    let (mut host, world) = host(true);
    let first = run(
        &mut host,
        None,
        json!({"method": "space.create", "params": {"name": "checkout-qa"}}),
    )
    .unwrap();
    assert_eq!(
        (
            first["space"].as_str(),
            first["name"].as_str(),
            first["reused"].as_bool()
        ),
        (Some("s1"), Some("checkout-qa"), Some(false))
    );
    let taken = run(
        &mut host,
        None,
        json!({"method": "space.create", "params": {"name": "checkout-qa"}}),
    )
    .unwrap_err();
    assert_eq!(taken.code, "SPACE_NAME_TAKEN");
    let again = run(
        &mut host,
        None,
        json!({"method": "space.create", "params": {"name": "checkout-qa", "reuse": true}}),
    )
    .unwrap();
    assert_eq!(
        (again["space"].as_str(), again["reused"].as_bool()),
        (Some("s1"), Some(true))
    );
    assert_eq!(engine_saw(&world, "space.create"), 1);
    // status and space.list show it.
    let status = run(
        &mut host,
        None,
        json!({"method": "status", "params": {"space": "s1"}}),
    )
    .unwrap();
    assert_eq!(status["name"], "checkout-qa");
    assert_eq!(status["handoff"], Value::Null);
    let list = run(&mut host, None, json!({"method": "space.list"})).unwrap();
    assert_eq!(list[0]["name"], "checkout-qa");
    // Closing frees the name.
    run(
        &mut host,
        None,
        json!({"method": "space.close", "params": {"space": "s1"}}),
    )
    .unwrap();
    let fresh = run(
        &mut host,
        None,
        json!({"method": "space.create", "params": {"name": "checkout-qa"}}),
    )
    .unwrap();
    assert_eq!(fresh["space"], "s2");
}

#[test]
fn n03_n04_space_name_resolves_before_leases_and_grants_nothing() {
    let (mut host, world) = host(true);
    run(
        &mut host,
        None,
        json!({"method": "space.create", "params": {"name": "shop"}}),
    )
    .unwrap();
    run(
        &mut host,
        None,
        json!({"method": "space.claim", "params": {"space": "s1", "owner": "agent-a"}}),
    )
    .unwrap();
    // Knowing the name does not skip the lease: the engine sees the id and refuses.
    let refused = run(
        &mut host,
        None,
        json!({"method": "navigate", "params": {"space": "@shop", "url": "https://a.test/"}}),
    )
    .unwrap_err();
    assert_eq!(refused.code, "LEASE_REQUIRED");
    run(&mut host, None, json!({"method": "navigate", "params": {"space": "@shop", "url": "https://a.test/", "lease": "tok-s1"}})).unwrap();
    let last = world.lock().unwrap().seen.last().cloned().unwrap();
    assert_eq!(last["params"]["space"], "s1");
    let unknown = run(
        &mut host,
        None,
        json!({"method": "status", "params": {"space": "@nope"}}),
    )
    .unwrap_err();
    assert_eq!(unknown.code, "UNKNOWN_SPACE");
}

#[test]
fn d2_without_a_window_a_request_is_no_desktop_unless_allow_headless() {
    let (mut host, world) = host(false);
    run(
        &mut host,
        None,
        json!({"method": "space.create", "params": {}}),
    )
    .unwrap();
    let error = run(
        &mut host,
        Some(&mcp()),
        json!({"method": "handoff", "params": {"space": "s1", "reason": "CAPTCHA"}}),
    )
    .unwrap_err();
    assert_eq!(error.code, "NO_DESKTOP");
    assert_eq!(engine_saw(&world, "handoff"), 0);
    let ok = run(&mut host, Some(&mcp()), json!({"method": "handoff", "params": {"space": "s1", "reason": "CAPTCHA", "allowHeadless": true}})).unwrap();
    assert_eq!(ok["handoff"]["state"], "requested");
    assert_eq!(ok["handoff"]["returnVia"], json!(["cli"]));
}

#[test]
fn h01_h02_h03_request_blocks_acting_commands_and_only_the_cli_or_window_returns() {
    let (mut host, world) = host(true);
    run(
        &mut host,
        None,
        json!({"method": "space.create", "params": {}}),
    )
    .unwrap();
    let requested = run(
        &mut host,
        Some(&mcp()),
        json!({"method": "handoff", "params": {"space": "s1", "reason": "Solve\nthe CAPTCHA"}}),
    )
    .unwrap();
    assert_eq!(requested["handoff"]["reason"], "Solve the CAPTCHA");
    // The reserved label "user" is never granted to a client (042-B).
    assert_eq!(
        requested["handoff"]["requestedBy"],
        json!({"client": "local", "via": "mcp"})
    );
    let clicks_before = engine_saw(&world, "click");
    let pending = run(
        &mut host,
        Some(&mcp()),
        json!({"method": "click", "params": {"space": "s1", "x": 1, "y": 1}}),
    )
    .unwrap_err();
    assert_eq!(pending.code, "HANDOFF_PENDING");
    assert_eq!(
        pending.details.as_ref().unwrap()["reason"],
        "Solve the CAPTCHA"
    );
    assert_eq!(
        engine_saw(&world, "click"),
        clicks_before,
        "the click never reached the engine"
    );
    // Reads still answer and show the handoff.
    let status = run(
        &mut host,
        Some(&mcp()),
        json!({"method": "status", "params": {"space": "s1"}}),
    )
    .unwrap();
    assert_eq!(status["handoff"]["state"], "requested");
    // MCP may not return it, even labelled "user"; the CLI may.
    let forbidden = run(
        &mut host,
        Some(&mcp()),
        json!({"method": "handoff", "params": {"space": "s1", "action": "return"}}),
    )
    .unwrap_err();
    assert_eq!(forbidden.code, "HANDOFF_RETURN_FORBIDDEN");
    let returned = run(
        &mut host,
        Some(&cli()),
        json!({"method": "handoff", "params": {"space": "s1", "action": "return"}}),
    )
    .unwrap();
    assert_eq!(returned["handoff"]["state"], "returned");
    assert_eq!(returned["handoff"]["returnedBy"]["via"], "cli");
    run(
        &mut host,
        Some(&mcp()),
        json!({"method": "click", "params": {"space": "s1", "x": 1, "y": 1}}),
    )
    .unwrap();
    // The activity keeps who asked and who answered.
    let activity = host
        .activity(
            "s1",
            &nautaz_protocol::ActivityQuery::new(None, None, None).unwrap(),
        )
        .unwrap();
    let rows: Vec<(String, String, bool)> = activity["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["method"] == "handoff" || e["method"] == "click")
        .map(|e| {
            (
                e["method"].as_str().unwrap().to_owned(),
                e["via"].as_str().unwrap().to_owned(),
                e["ok"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            ("handoff".into(), "mcp".into(), true),
            ("click".into(), "mcp".into(), false),
            ("handoff".into(), "mcp".into(), false),
            ("handoff".into(), "cli".into(), true),
            ("click".into(), "mcp".into(), true),
        ]
    );
}

#[test]
fn h07_the_window_acts_during_the_handoff_and_takes_and_returns_on_the_shared_board() {
    let (mut host, _world) = host(true);
    run(
        &mut host,
        None,
        json!({"method": "space.create", "params": {}}),
    )
    .unwrap();
    run(
        &mut host,
        Some(&mcp()),
        json!({"method": "handoff", "params": {"space": "s1", "reason": "Pay"}}),
    )
    .unwrap();
    // The person's own input from the window is never held back.
    host.execute_from(
        cmd(json!({"method": "click", "params": {"space": "s1", "x": 1, "y": 1}})),
        ActivitySource::Ui,
    )
    .unwrap();
    let board = host.handoffs_handle();
    let window = nautaz_protocol::provenance(ActivitySource::Ui, None);
    board
        .lock()
        .unwrap()
        .take("s1", &window, unix_time_ms())
        .unwrap();
    assert_eq!(host.handoff_view("s1")["state"], "taken");
    // The agent cannot cancel a taken handoff.
    let late = run(
        &mut host,
        Some(&mcp()),
        json!({"method": "handoff", "params": {"space": "s1", "action": "cancel"}}),
    )
    .unwrap_err();
    assert_eq!(late.code, "HANDOFF_STATE");
    host.execute_from(
        cmd(json!({"method": "handoff", "params": {"space": "s1", "action": "return"}})),
        ActivitySource::Ui,
    )
    .unwrap();
    assert_eq!(host.handoff_view("s1")["state"], "returned");
}

#[test]
fn h06_cancel_needs_the_lease_and_a_request_not_taken() {
    let (mut host, _world) = host(true);
    run(
        &mut host,
        None,
        json!({"method": "space.create", "params": {}}),
    )
    .unwrap();
    run(
        &mut host,
        None,
        json!({"method": "space.claim", "params": {"space": "s1", "owner": "agent-a"}}),
    )
    .unwrap();
    let unleased = run(
        &mut host,
        Some(&mcp()),
        json!({"method": "handoff", "params": {"space": "s1", "reason": "2FA"}}),
    )
    .unwrap_err();
    assert_eq!(unleased.code, "LEASE_REQUIRED");
    assert_eq!(host.handoff_view("s1"), Value::Null);
    run(
        &mut host,
        Some(&mcp()),
        json!({"method": "handoff", "params": {"space": "s1", "reason": "2FA", "lease": "tok-s1"}}),
    )
    .unwrap();
    let no_lease = run(
        &mut host,
        Some(&mcp()),
        json!({"method": "handoff", "params": {"space": "s1", "action": "cancel"}}),
    )
    .unwrap_err();
    assert_eq!(no_lease.code, "LEASE_REQUIRED");
    let cancelled = run(&mut host, Some(&mcp()), json!({"method": "handoff", "params": {"space": "s1", "action": "cancel", "lease": "tok-s1"}})).unwrap();
    assert_eq!(cancelled["handoff"]["state"], "cancelled");
    let again = run(&mut host, Some(&mcp()), json!({"method": "handoff", "params": {"space": "s1", "action": "cancel", "lease": "tok-s1"}})).unwrap_err();
    assert_eq!(again.code, "HANDOFF_STATE");
}

#[test]
fn d3_a_leased_request_is_withdrawn_when_its_lease_ends_unless_a_wait_runs() {
    let (mut host, _world) = host(true);
    run(
        &mut host,
        None,
        json!({"method": "space.create", "params": {}}),
    )
    .unwrap();
    run(
        &mut host,
        None,
        json!({"method": "space.claim", "params": {"space": "s1", "owner": "agent-a"}}),
    )
    .unwrap();
    run(
        &mut host,
        Some(&mcp()),
        json!({"method": "handoff", "params": {"space": "s1", "reason": "2FA", "lease": "tok-s1"}}),
    )
    .unwrap();
    // A parked wait keeps it alive even if the lease ends.
    let ticket = host
        .try_park(&cmd(json!({"method": "wait", "params": {"space": "s1", "condition": {"kind": "handoff"}, "timeoutMs": 60_000}})), ActivitySource::Socket, Some(&mcp()))
        .unwrap()
        .unwrap();
    run(
        &mut host,
        None,
        json!({"method": "space.release", "params": {"space": "s1", "lease": "tok-s1"}}),
    )
    .unwrap();
    host.last_lease_check_ms = 0;
    host.tick();
    assert_eq!(host.handoff_view("s1")["state"], "requested");
    assert!(host.poll_parked(ticket).is_none());
    // The wait is cancelled; with nobody waiting the request is withdrawn.
    let cancel = Arc::new(crate::cancel::CancelRegistry::new());
    host.cancel = Some(cancel.clone());
    let ticket = host
        .try_park(&cmd(json!({"method": "wait", "params": {"space": "s1", "condition": {"kind": "handoff"}, "timeoutMs": 60_000}})), ActivitySource::Socket, Some(&mcp()))
        .unwrap()
        .unwrap();
    cancel.cancel(Some("s1"));
    assert_eq!(
        host.poll_parked(ticket).unwrap().unwrap_err().code,
        "CANCELLED"
    );
    host.drop_parked();
    host.last_lease_check_ms = 0;
    host.tick();
    let view = host.handoff_view("s1");
    assert_eq!(view["state"], "withdrawn");
    assert_eq!(
        view["withdrawnReason"],
        nautaz_protocol::WITHDRAWN_LEASE_ENDED
    );
}

#[test]
fn h04_a_parked_wait_ends_on_return_with_who_how_long_and_navigation() {
    let (mut host, world) = host(true);
    run(
        &mut host,
        None,
        json!({"method": "space.create", "params": {}}),
    )
    .unwrap();
    // Nothing requested: the wait is refused right away.
    let none = host
        .try_park(&cmd(json!({"method": "wait", "params": {"space": "s1", "condition": {"kind": "handoff"}, "timeoutMs": 1_000}})), ActivitySource::Socket, None)
        .unwrap()
        .unwrap_err();
    assert_eq!(none.code, "HANDOFF_STATE");
    // Other waits are not parked.
    assert!(
        host.try_park(
            &cmd(
                json!({"method": "wait", "params": {"space": "s1", "condition": {"kind": "load"}}})
            ),
            ActivitySource::Socket,
            None
        )
        .is_none()
    );
    run(
        &mut host,
        Some(&mcp()),
        json!({"method": "handoff", "params": {"space": "s1", "reason": "CAPTCHA"}}),
    )
    .unwrap();
    let ticket = host
        .try_park(&cmd(json!({"method": "wait", "params": {"space": "s1", "condition": {"kind": "handoff"}, "timeoutMs": 60_000}})), ActivitySource::Socket, Some(&mcp()))
        .unwrap()
        .unwrap();
    assert!(host.poll_parked(ticket).is_none());
    world.lock().unwrap().navigation = 7;
    run(
        &mut host,
        Some(&cli()),
        json!({"method": "handoff", "params": {"space": "s1", "action": "return"}}),
    )
    .unwrap();
    let done = host.poll_parked(ticket).unwrap().unwrap();
    assert_eq!(done["returnedBy"]["via"], "cli");
    assert_eq!(done["navigated"], true);
    assert_eq!(done["url"], "https://a.test/after");
    assert!(done["durationMs"].as_u64().is_some());
}

#[test]
fn h04_a_blocking_wait_times_out() {
    let (mut host, _world) = host(true);
    run(
        &mut host,
        None,
        json!({"method": "space.create", "params": {}}),
    )
    .unwrap();
    run(
        &mut host,
        None,
        json!({"method": "handoff", "params": {"space": "s1", "reason": "CAPTCHA"}}),
    )
    .unwrap();
    let started = Instant::now();
    let error = run(&mut host, None, json!({"method": "wait", "params": {"space": "s1", "condition": {"kind": "handoff"}, "timeoutMs": 120}})).unwrap_err();
    assert_eq!(error.code, "WAIT_TIMEOUT");
    assert!(started.elapsed() < Duration::from_secs(2));
}

#[test]
fn h09_a_plan_runs_up_to_its_handoff_step_and_returns_the_rest() {
    let (mut host, world) = host(true);
    run(
        &mut host,
        None,
        json!({"method": "space.create", "params": {}}),
    )
    .unwrap();
    let error = run(
        &mut host,
        Some(&mcp()),
        json!({"method": "plan", "params": {"space": "s1", "steps": [
            {"op": "navigate", "url": "https://a.test/"},
            {"op": "handoff", "reason": "Solve the CAPTCHA"},
            {"op": "click", "x": 1, "y": 1}
        ]}}),
    )
    .unwrap_err();
    assert_eq!(error.code, "PLAN_HANDOFF");
    let details = error.details.unwrap();
    assert_eq!(details["stoppedAt"], 1);
    assert_eq!(details["handoff"]["state"], "requested");
    assert_eq!(details["steps"][0]["op"], "navigate");
    assert_eq!(details["remainingSteps"][0]["op"], "click");
    // The engine ran only the steps before the handoff.
    let plan = world
        .lock()
        .unwrap()
        .seen
        .iter()
        .rev()
        .find(|c| c["method"] == "plan")
        .cloned()
        .unwrap();
    assert_eq!(plan["params"]["steps"].as_array().unwrap().len(), 1);
    assert_eq!(host.handoff_view("s1")["state"], "requested");
}

#[test]
fn capabilities_list_handoff_and_space_names() {
    let (mut host, _world) = host(false);
    let caps = run(&mut host, None, json!({"method": "capabilities"})).unwrap();
    assert!(
        caps["commands"]
            .as_array()
            .unwrap()
            .contains(&json!("handoff"))
    );
    assert_eq!(caps["handoff"]["window"], false);
    assert_eq!(caps["spaceNames"]["authority"], false);
}

#[test]
fn shutdown_answers_parked_waits() {
    let (mut host, _world) = host(true);
    run(
        &mut host,
        None,
        json!({"method": "space.create", "params": {}}),
    )
    .unwrap();
    run(
        &mut host,
        None,
        json!({"method": "handoff", "params": {"space": "s1", "reason": "x"}}),
    )
    .unwrap();
    let counter = AtomicU64::new(0);
    let ticket = host
        .try_park(&cmd(json!({"method": "wait", "params": {"space": "s1", "condition": {"kind": "handoff"}, "timeoutMs": 60_000}})), ActivitySource::Socket, None)
        .unwrap()
        .unwrap();
    counter.fetch_add(1, Ordering::SeqCst);
    let dropped = host.drop_parked();
    assert_eq!(dropped.len(), 1);
    assert_eq!(dropped[0].0, ticket);
    assert_eq!(dropped[0].1.code, "CANCELLED");
}

#[test]
fn h07_the_person_acts_under_the_agents_lease_only_while_the_handoff_is_pending() {
    let (mut host, _world) = host(true);
    run(
        &mut host,
        None,
        json!({"method": "space.create", "params": {}}),
    )
    .unwrap();
    let lease = run(
        &mut host,
        Some(&mcp()),
        json!({"method": "space.claim", "params": {"space": "s1", "owner": "agent", "ttlMs": 60000}}),
    )
    .unwrap()["lease"]
        .as_str()
        .unwrap()
        .to_owned();
    let click = || cmd(json!({"method": "click", "params": {"space": "s1", "x": 1, "y": 1}}));
    // Before the handoff the window honours the agent's lease (042-B).
    let refused = host.execute_from(click(), ActivitySource::Ui).unwrap_err();
    assert_eq!(refused.code, "LEASE_REQUIRED");
    run(
        &mut host,
        Some(&mcp()),
        json!({"method": "handoff", "params": {"space": "s1", "reason": "Pay", "lease": lease}}),
    )
    .unwrap();
    host.execute_from(click(), ActivitySource::Ui).unwrap();
    // The local CLI is not the window: it still needs the lease.
    let cli_click = run(
        &mut host,
        Some(&cli()),
        json!({"method": "click", "params": {"space": "s1", "x": 1, "y": 1}}),
    )
    .unwrap_err();
    assert_eq!(cli_click.code, "HANDOFF_PENDING");
    host.execute_from(
        cmd(json!({"method": "handoff", "params": {"space": "s1", "action": "return"}})),
        ActivitySource::Ui,
    )
    .unwrap();
    let after = host.execute_from(click(), ActivitySource::Ui).unwrap_err();
    assert_eq!(after.code, "LEASE_REQUIRED");
}
