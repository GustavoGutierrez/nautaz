//! Spec 042-B: pure model of the window's supervision UI — the «who acts» chip of each
//! space, the rows of the «Agentes» section and their buttons, the «Perfiles de QA» rows
//! and the keys of the manual control. No egui, no engine.
//!
//! The client name is self-reported (MCP `clientInfo`, `NAUTAZ_CLIENT_NAME`): it is shown as
//! text only and never decides anything; leases remain the only authority.

use crate::agent_identity::{AgentKind, agent_kind, raw_identity};
use crate::i18n::{Key, Locale, tr, tr_n};
use crate::inspector_model::client_label;
use nautaz_protocol::{AfterPause, Applied, Connection, ConnectionState, SpaceActor, Via};
use serde_json::Value;

/// The chip of a space header: who changed it last.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActorChip {
    pub label: String,
    /// Spec 042: the mark drawn before the label (never the only cue).
    pub kind: AgentKind,
    pub tooltip: String,
    /// The connection is paused or revoked (the chip says so).
    pub stopped: bool,
}

/// How a connection reached Nautaz, in words.
pub fn via_label(locale: Locale, via: Via) -> &'static str {
    tr(
        locale,
        match via {
            Via::Mcp => Key::ViaMcp,
            Via::Cli => Key::ViaCli,
            Via::Gherkin => Key::ViaGherkin,
            Via::Socket => Key::ChannelSocket,
            Via::Stdin => Key::ChannelStdin,
            Via::Ui => Key::ChannelWindow,
            Via::Group => Key::ChannelGroup,
        },
    )
}

pub fn state_key(state: ConnectionState) -> Key {
    match state {
        ConnectionState::Active => Key::ConnectionActive,
        ConnectionState::Paused => Key::ConnectionPaused,
        ConnectionState::Revoked => Key::ConnectionRevoked,
    }
}

/// "hace 5 s" / "5 s ago" style age, coarse on purpose.
pub fn age(locale: Locale, now_ms: u64, at_ms: u64) -> String {
    let seconds = now_ms.saturating_sub(at_ms) / 1000;
    let (key, n) = if seconds < 60 {
        (Key::AgeSeconds, seconds)
    } else if seconds < 3600 {
        (Key::AgeMinutes, seconds / 60)
    } else {
        (Key::AgeHours, seconds / 3600)
    };
    tr_n(locale, key, n)
}

/// Chip of a space: `None` until something changed it. `state` = the state of the
/// actor's connection (paused/revoked is part of the label).
pub fn actor_chip(
    locale: Locale,
    actor: Option<&SpaceActor>,
    state: Option<ConnectionState>,
    now_ms: u64,
) -> Option<ActorChip> {
    let actor = actor?;
    let name = client_label(locale, &actor.provenance.client);
    let stopped = matches!(
        state,
        Some(ConnectionState::Paused | ConnectionState::Revoked)
    );
    let label = match state {
        Some(state @ (ConnectionState::Paused | ConnectionState::Revoked)) => {
            format!("{name} · {}", tr(locale, state_key(state)).to_lowercase())
        }
        _ => name.clone(),
    };
    let mut tooltip = tr_n(
        locale,
        Key::ActorTooltip,
        format!(
            "{name} · {} · {}",
            via_label(locale, actor.provenance.via),
            age(locale, now_ms, actor.at_ms)
        ),
    );
    tooltip.push('\n');
    tooltip.push_str(&raw_identity(&actor.provenance.client, None));
    tooltip.push('\n');
    tooltip.push_str(tr(locale, Key::ActorNoAuthority));
    Some(ActorChip {
        label,
        kind: agent_kind(&actor.provenance.client, Some(actor.provenance.via)),
        tooltip,
        stopped,
    })
}

/// A button of a connection row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowAction {
    Pause,
    Resume,
    Revoke,
}

impl RowAction {
    /// The `connections` action it runs.
    pub fn action(self) -> &'static str {
        match self {
            RowAction::Pause => "pause",
            RowAction::Resume => "resume",
            RowAction::Revoke => "revoke",
        }
    }

    pub fn key(self) -> Key {
        match self {
            RowAction::Pause => Key::AgentsPause,
            RowAction::Resume => Key::AgentsResume,
            RowAction::Revoke => Key::AgentsRevoke,
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        [RowAction::Pause, RowAction::Resume, RowAction::Revoke]
            .into_iter()
            .find(|a| a.action() == value)
    }
}

/// One row of the «Agentes» section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionRow {
    pub id: String,
    pub label: String,
    /// Spec 042: the mark before the label and the raw `clientInfo` for its tooltip.
    pub kind: AgentKind,
    pub identity: String,
    pub detail: String,
    pub state: ConnectionState,
    pub actions: Vec<RowAction>,
    /// What a command running at pause (or revoke) time did, or that one still runs.
    pub notice: Option<String>,
}

/// The line under a paused or revoked connection: the command that was running when the
/// person paused it and how much it applied (a plan counts its steps). Pausing never
/// interrupts a command already started.
pub fn after_pause_notice(locale: Locale, after: &AfterPause) -> String {
    let mut parts = vec![tr_n(
        locale,
        if after.state == ConnectionState::Revoked {
            Key::AgentsAfterRevoke
        } else {
            Key::AgentsAfterPause
        },
        &after.method,
    )];
    parts.push(
        tr(
            locale,
            match after.applied {
                Applied::Full => Key::AppliedFull,
                Applied::Partial => Key::AppliedPartial,
                Applied::None => Key::AppliedNone,
            },
        )
        .to_owned(),
    );
    if let (Some(done), Some(total)) = (after.completed_steps, after.total_steps) {
        parts.push(
            tr(locale, Key::AppliedSteps)
                .replace("{n}", &done.to_string())
                .replace("{m}", &total.to_string()),
        );
    }
    if let Some(space) = &after.space {
        parts.push(tr_n(locale, Key::AppliedSpace, space));
    }
    parts.join(" · ")
}

fn row_notice(locale: Locale, c: &Connection) -> Option<String> {
    if c.state != ConnectionState::Active
        && let Some(running) = c.in_flight.first()
    {
        return Some(tr_n(locale, Key::AgentsInFlight, &running.method));
    }
    if c.earlier_run && c.state != ConnectionState::Active {
        return Some(tr(locale, Key::AgentsEarlierRun).to_owned());
    }
    c.after_pause
        .as_ref()
        .map(|after| after_pause_notice(locale, after))
}

/// Rows of the «Agentes» section (most recent first, as the registry lists them).
/// Revoked rows have no buttons: the client reconnects as a new session. One revoked before
/// a restart holds its new sessions too, so the person can resume it (spec 058).
pub fn connection_rows(
    locale: Locale,
    connections: &[&Connection],
    now_ms: u64,
) -> Vec<ConnectionRow> {
    connections
        .iter()
        .map(|c| {
            let actions = match c.state {
                ConnectionState::Active => vec![RowAction::Pause, RowAction::Revoke],
                ConnectionState::Paused => vec![RowAction::Resume, RowAction::Revoke],
                ConnectionState::Revoked if c.earlier_run => vec![RowAction::Resume],
                ConnectionState::Revoked => Vec::new(),
            };
            let mut detail = vec![
                via_label(locale, c.via).to_owned(),
                tr(locale, state_key(c.state)).to_owned(),
                tr_n(
                    locale,
                    if c.requests == 1 {
                        Key::AgentsRequestsOne
                    } else {
                        Key::AgentsRequests
                    },
                    c.requests,
                ),
            ];
            if c.rejected > 0 {
                detail.push(tr_n(locale, Key::AgentsRejected, c.rejected));
            }
            detail.push(age(locale, now_ms, c.last_seen_ms));
            ConnectionRow {
                id: c.id.clone(),
                label: client_label(locale, &c.label),
                kind: agent_kind(&c.label, Some(c.via)),
                identity: raw_identity(&c.label, c.version.as_deref()),
                detail: detail.join(" · "),
                state: c.state,
                actions,
                notice: row_notice(locale, c),
            }
        })
        .collect()
}

/// One row of «Perfiles de QA», from the `profiles` result (names and times only).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileRow {
    pub name: String,
    /// Space of this window that has it open.
    pub space: Option<String>,
    /// Held by another Nautaz process.
    pub busy_elsewhere: bool,
    pub last_used: Option<u64>,
}

pub fn profile_rows(result: &Value) -> Vec<ProfileRow> {
    result["profiles"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|p| {
                    let space = p["space"].as_str().map(str::to_owned);
                    Some(ProfileRow {
                        name: p["name"].as_str()?.to_owned(),
                        busy_elsewhere: p["busy"].as_bool() == Some(true) && space.is_none(),
                        space,
                        last_used: p["lastUsedAt"].as_u64(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Whether «Crear perfil» is enabled: a valid, new name.
pub fn can_create(name: &str, rows: &[ProfileRow]) -> bool {
    nautaz_protocol::validate_qa_profile_name(name).is_ok() && !rows.iter().any(|r| r.name == name)
}

/// Manual control: the protocol key of an egui key (`press`), or `None` for keys that are
/// text (sent with `type`) or not forwarded. Esc is never forwarded: it leaves the mode.
pub fn press_key(name: &str) -> Option<&'static str> {
    Some(match name {
        "Enter" => "Enter",
        "Tab" => "Tab",
        "Backspace" => "Backspace",
        "Delete" => "Delete",
        "ArrowLeft" => "ArrowLeft",
        "ArrowRight" => "ArrowRight",
        "ArrowUp" => "ArrowUp",
        "ArrowDown" => "ArrowDown",
        "Home" => "Home",
        "End" => "End",
        "PageUp" => "PageUp",
        "PageDown" => "PageDown",
        _ => return None,
    })
}

/// Manual control: a point of the drawn image to page CSS pixels (`None` outside it).
pub fn page_point(
    image_min: (f32, f32),
    image_size: (f32, f32),
    viewport: (u32, u32),
    pointer: (f32, f32),
) -> Option<(i32, i32)> {
    let (x, y) = (pointer.0 - image_min.0, pointer.1 - image_min.1);
    if x < 0.0 || y < 0.0 || x >= image_size.0 || y >= image_size.1 || image_size.0 <= 0.0 {
        return None;
    }
    let scale = image_size.0 / viewport.0.max(1) as f32;
    let px = ((x / scale) as i32).min(viewport.0 as i32 - 1);
    let py = ((y / scale) as i32).min(viewport.1 as i32 - 1);
    Some((px, py))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nautaz_protocol::{InFlight, Provenance};

    fn actor(client: &str, via: Via, at: u64) -> SpaceActor {
        SpaceActor {
            provenance: Provenance {
                client: client.into(),
                via,
                connection: Some("c1".into()),
            },
            at_ms: at,
        }
    }

    fn connection(id: &str, label: &str, state: ConnectionState) -> Connection {
        Connection {
            id: id.into(),
            via: Via::Mcp,
            label: label.into(),
            version: None,
            state,
            first_seen_ms: 0,
            last_seen_ms: 1_000,
            requests: 3,
            rejected: 1,
            spaces: vec![],
            changed_ms: None,
            in_flight: vec![],
            after_pause: None,
            epoch: 0,
            earlier_run: false,
        }
    }

    #[test]
    fn s042b_c04_chip_names_the_last_actor_and_says_it_grants_nothing() {
        assert_eq!(actor_chip(Locale::Es, None, None, 0), None);
        let a = actor("claude-code", Via::Mcp, 1_000);
        let chip = actor_chip(Locale::Es, Some(&a), Some(ConnectionState::Active), 6_000).unwrap();
        assert_eq!(chip.label, "Claude Code");
        assert_eq!(chip.kind, AgentKind::Claude);
        assert!(
            chip.tooltip.contains("clientInfo: claude-code"),
            "{}",
            chip.tooltip
        );
        assert!(!chip.stopped);
        assert!(
            chip.tooltip.contains("MCP") && chip.tooltip.contains("5 s"),
            "{}",
            chip.tooltip
        );
        assert!(chip.tooltip.contains("no da permisos"), "{}", chip.tooltip);
        let local = actor("local", Via::Cli, 0);
        assert_eq!(
            actor_chip(Locale::Es, Some(&local), None, 0).unwrap().label,
            "Cliente local"
        );
        assert_eq!(
            actor_chip(Locale::En, Some(&actor("user", Via::Ui, 0)), None, 0)
                .unwrap()
                .label,
            "You (window)"
        );
        let paused = actor_chip(Locale::En, Some(&a), Some(ConnectionState::Paused), 0).unwrap();
        assert_eq!(paused.label, "Claude Code · paused");
        assert!(paused.stopped);
    }

    #[test]
    fn s042b_c04_rows_offer_only_the_valid_transitions() {
        let list = [
            connection("a", "claude-code", ConnectionState::Active),
            connection("b", "local", ConnectionState::Paused),
            connection("c", "codex", ConnectionState::Revoked),
        ];
        let refs: Vec<&Connection> = list.iter().collect();
        let rows = connection_rows(Locale::Es, &refs, 61_000);
        assert_eq!(rows[0].actions, [RowAction::Pause, RowAction::Revoke]);
        assert_eq!(rows[1].actions, [RowAction::Resume, RowAction::Revoke]);
        assert!(rows[2].actions.is_empty());
        assert_eq!(rows[1].label, "Cliente local");
        assert_eq!(rows[1].kind, AgentKind::Terminal);
        assert_eq!(rows[0].label, "Claude Code");
        assert_eq!(rows[0].kind, AgentKind::Claude);
        assert_eq!(rows[2].kind, AgentKind::Codex);
        assert_eq!(rows[0].identity, "clientInfo: claude-code");
        let mut versioned = connection("e", "codex-mcp-client", ConnectionState::Active);
        versioned.version = Some("0.174.0".into());
        let row = &connection_rows(Locale::En, &[&versioned], 0)[0];
        assert_eq!(row.label, "Codex");
        assert_eq!(row.identity, "clientInfo: codex-mcp-client 0.174.0");
        assert!(
            rows[0].detail.contains("3 órdenes") && rows[0].detail.contains("rechazadas: 1"),
            "{}",
            rows[0].detail
        );
        assert!(rows[0].detail.contains("1 min"), "{}", rows[0].detail);
        // One command is singular in both languages.
        let mut one = connection("d", "codex", ConnectionState::Active);
        one.requests = 1;
        let detail = |locale| connection_rows(locale, &[&one], 0)[0].detail.clone();
        assert!(
            detail(Locale::Es).contains("1 orden ·"),
            "{}",
            detail(Locale::Es)
        );
        assert!(
            detail(Locale::En).contains("1 command ·"),
            "{}",
            detail(Locale::En)
        );
        assert_eq!(RowAction::parse("revoke"), Some(RowAction::Revoke));
        assert_eq!(RowAction::parse("delete"), None);
    }

    #[test]
    fn c6_a_row_stopped_before_a_restart_says_so_and_can_be_resumed() {
        for (state, actions) in [
            (
                ConnectionState::Paused,
                vec![RowAction::Resume, RowAction::Revoke],
            ),
            (ConnectionState::Revoked, vec![RowAction::Resume]),
        ] {
            let mut stopped = connection("a", "codex", state);
            stopped.earlier_run = true;
            for locale in [Locale::Es, Locale::En] {
                let rows = connection_rows(locale, &[&stopped], 0);
                assert_eq!(rows[0].actions, actions);
                assert_eq!(
                    rows[0].notice.as_deref(),
                    Some(tr(locale, Key::AgentsEarlierRun))
                );
            }
        }
    }

    #[test]
    fn s042b_c04_rows_say_what_a_command_running_at_pause_time_applied() {
        let mut paused = connection("a", "claude-code", ConnectionState::Paused);
        assert_eq!(connection_rows(Locale::Es, &[&paused], 0)[0].notice, None);
        paused.after_pause = Some(AfterPause {
            method: "plan".into(),
            space: Some("s1".into()),
            state: ConnectionState::Paused,
            applied: Applied::Partial,
            completed_steps: Some(3),
            total_steps: Some(5),
            started_ms: 0,
            finished_ms: 0,
        });
        let notice =
            |c: &Connection, locale| connection_rows(locale, &[c], 0)[0].notice.clone().unwrap();
        assert_eq!(
            notice(&paused, Locale::Es),
            "plan en curso al pausar · aplicado en parte · pasos: 3 de 5 · espacio s1"
        );
        assert_eq!(
            notice(&paused, Locale::En),
            "plan running when paused · partly applied · steps: 3 of 5 · space s1"
        );
        let after = paused.after_pause.as_mut().unwrap();
        after.method = "navigate".into();
        after.applied = Applied::Full;
        after.completed_steps = None;
        after.total_steps = None;
        after.state = ConnectionState::Revoked;
        after.space = None;
        assert_eq!(
            notice(&paused, Locale::Es),
            "navigate en curso al revocar · aplicado entero"
        );
        // While a command still runs on a paused connection, the row says so.
        let mut running = connection("b", "codex", ConnectionState::Paused);
        running.in_flight = vec![InFlight {
            token: 1,
            method: "plan".into(),
            space: Some("s2".into()),
            started_ms: 0,
            epoch: 0,
        }];
        assert_eq!(
            connection_rows(Locale::Es, &[&running], 0)[0]
                .notice
                .as_deref(),
            Some("plan en curso: pausar no la interrumpe, termina sola")
        );
    }

    #[test]
    fn s042b_c05_profile_rows_and_create_rule() {
        let result = serde_json::json!({"profiles": [
            {"name": "qa", "busy": true, "space": "s1", "lastUsedAt": 5},
            {"name": "shop", "busy": true, "lastUsedAt": null},
            {"name": "free", "busy": false}
        ]});
        let rows = profile_rows(&result);
        assert_eq!(rows[0].space.as_deref(), Some("s1"));
        assert!(!rows[0].busy_elsewhere);
        assert!(rows[1].busy_elsewhere);
        assert_eq!(rows[2].last_used, None);
        assert!(can_create("new-one", &rows));
        assert!(!can_create("qa", &rows));
        assert!(!can_create("Bad Name", &rows));
        assert!(!can_create("", &rows));
    }

    #[test]
    fn s042b_c05_manual_control_maps_keys_and_points() {
        assert_eq!(press_key("Enter"), Some("Enter"));
        assert_eq!(press_key("Escape"), None);
        assert_eq!(press_key("A"), None);
        // 1280×800 drawn at half size from (100, 50).
        assert_eq!(
            page_point((100.0, 50.0), (640.0, 400.0), (1280, 800), (110.0, 60.0)),
            Some((20, 20))
        );
        assert_eq!(
            page_point((100.0, 50.0), (640.0, 400.0), (1280, 800), (99.0, 60.0)),
            None
        );
        assert_eq!(
            page_point((100.0, 50.0), (640.0, 400.0), (1280, 800), (739.9, 449.9)),
            Some((1279, 799))
        );
    }
}
