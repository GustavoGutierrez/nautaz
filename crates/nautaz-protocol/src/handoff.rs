//! Spec 053: hand a space to a person and get it back (`handoff`), and readable space
//! names (`space.create {name}`, `spaceName`).
//!
//! An agent that meets something only a person may resolve (a CAPTCHA, an SMS code, a
//! payment it must not confirm alone) asks with `handoff {action:"request", reason}`. The
//! space stays `requested` (the person may `take` it from the window) until the person
//! `return`s it; meanwhile every command with a side effect on the space (the same list
//! the 042-B pause uses) is refused with `HANDOFF_PENDING` unless it comes from the window.
//! `wait {condition:{kind:"handoff"}}` ends when control comes back.
//!
//! The rules here are pure and kept by the host ([`HandoffBoard`]):
//!
//! - **H03/D1**: only the window and the local CLI (or an untagged local socket/stdin)
//!   take or return control. The rule reads the channel (`via`), never the self-reported
//!   label: an MCP client calling itself `user` is still MCP.
//! - **D2**: without a window, a request is `NO_DESKTOP` unless `allowHeadless:true`; then
//!   only the CLI returns it (there is no window to take it).
//! - **D3**: a request has no expiry of its own; when made under a lease and that lease
//!   ends (expired or released), the host withdraws it.
//!
//! A space name is only an alias of the id (N04): `spaceName` in a request becomes the
//! reference `@name` in `space`, and the host swaps it for the id before admission, leases
//! or anything else run.

use super::*;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// H01: longest reason kept (characters, after sanitizing).
pub const MAX_HANDOFF_REASON_CHARS: usize = 280;
/// H04: longest `wait {kind:"handoff"}` (30 minutes).
pub const MAX_HANDOFF_WAIT_MS: u64 = 1_800_000;
/// N01: longest space name.
pub const MAX_SPACE_NAME_CHARS: usize = 48;
/// N03: prefix of a name reference in `space` (`@checkout`); never a valid id.
pub const SPACE_NAME_PREFIX: &str = "@";
pub const HANDOFF_ACTIONS: [&str; 5] = ["request", "status", "take", "return", "cancel"];
pub const HANDOFF_STATES: [&str; 5] = ["requested", "taken", "returned", "cancelled", "withdrawn"];
/// D3: why a request was withdrawn.
pub const WITHDRAWN_LEASE_ENDED: &str = "lease ended";
pub const WITHDRAWN_SPACE_CLOSED: &str = "space closed";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HandoffAction {
    #[default]
    Request,
    Status,
    Take,
    Return,
    Cancel,
}

impl HandoffAction {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Request => "request",
            Self::Status => "status",
            Self::Take => "take",
            Self::Return => "return",
            Self::Cancel => "cancel",
        }
    }
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// Wire parameters of `handoff`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HandoffQuery {
    pub space: String,
    #[serde(default)]
    pub action: HandoffAction,
    /// `request`: what the person should do (sanitized, ≤ 280 characters).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// `request` (D2): allow a request without a window; only the CLI returns it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub allow_headless: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lease: Option<String>,
}

impl HandoffQuery {
    pub fn validate(&self) -> Result<(), CommandError> {
        if self.space.is_empty() {
            return Err(CommandError::invalid_argument("space is required"));
        }
        match self.action {
            HandoffAction::Request => {
                sanitize_handoff_reason(self.reason.as_deref().unwrap_or(""))?;
            }
            _ if self.reason.is_some() => {
                return Err(CommandError::invalid_argument(
                    "reason is only valid with action request",
                ));
            }
            _ => {}
        }
        if self.allow_headless && self.action != HandoffAction::Request {
            return Err(CommandError::invalid_argument(
                "allowHeadless is only valid with action request",
            ));
        }
        Ok(())
    }

    /// The agent side (request, cancel) runs under the space's lease; the person (take,
    /// return) and `status` never need it.
    pub fn requires_lease(&self) -> bool {
        matches!(self.action, HandoffAction::Request | HandoffAction::Cancel)
    }
}

/// H01: control characters become spaces, bidi overrides and isolates are dropped (they
/// could make the agent's text read as something else), whitespace is collapsed and the
/// result is cut at [`MAX_HANDOFF_REASON_CHARS`]. Empty → `INVALID_ARGUMENT`.
pub fn sanitize_handoff_reason(raw: &str) -> Result<String, CommandError> {
    let mut out = String::new();
    let mut pending_space = false;
    let mut count = 0usize;
    for c in raw.chars() {
        if matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200E}' | '\u{200F}')
        {
            continue;
        }
        if c.is_control() || c.is_whitespace() {
            pending_space = !out.is_empty();
            continue;
        }
        if pending_space {
            if count + 1 >= MAX_HANDOFF_REASON_CHARS {
                break;
            }
            out.push(' ');
            count += 1;
            pending_space = false;
        }
        if count >= MAX_HANDOFF_REASON_CHARS {
            break;
        }
        out.push(c);
        count += 1;
    }
    if out.is_empty() {
        return Err(CommandError::invalid_argument(
            "handoff reason is required: say what the person should do",
        ));
    }
    Ok(out)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum HandoffState {
    Requested,
    Taken,
    Returned,
    Cancelled,
    Withdrawn,
}

impl HandoffState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Requested => "requested",
            Self::Taken => "taken",
            Self::Returned => "returned",
            Self::Cancelled => "cancelled",
            Self::Withdrawn => "withdrawn",
        }
    }

    /// The agent is waiting for the person.
    pub fn pending(self) -> bool {
        matches!(self, Self::Requested | Self::Taken)
    }
}

fn party(provenance: &Provenance) -> Value {
    json!({"client": provenance.client, "via": provenance.via})
}

/// One handoff of a space (the latest one is kept, ended or not).
#[derive(Debug, Clone, PartialEq)]
pub struct Handoff {
    pub id: u64,
    pub state: HandoffState,
    pub reason: String,
    pub requested_by: Provenance,
    pub requested_at_ms: u64,
    pub allow_headless: bool,
    /// D3: owner of the lease the request was made under, if any.
    pub lease_owner: Option<String>,
    /// The space's navigation when the request was made (`wait` says whether it changed).
    pub navigation_id: Option<u64>,
    pub taken_by: Option<Provenance>,
    pub taken_at_ms: Option<u64>,
    pub ended_by: Option<Provenance>,
    pub ended_at_ms: Option<u64>,
    pub withdrawn_reason: Option<String>,
}

impl Handoff {
    /// `status.handoff` and the result of every action.
    pub fn to_json(&self, now_ms: u64) -> Value {
        let mut view = json!({
            "id": self.id,
            "state": self.state,
            "reason": self.reason,
            "requestedBy": party(&self.requested_by),
            "requestedAt": self.requested_at_ms,
            "allowHeadless": self.allow_headless,
        });
        if self.state.pending() {
            view["elapsedMs"] = json!(now_ms.saturating_sub(self.requested_at_ms));
            // How the person gives control back (D1/D2).
            view["returnVia"] = if self.allow_headless {
                json!(["cli"])
            } else {
                json!(["window", "cli"])
            };
        }
        if let (Some(by), Some(at)) = (&self.taken_by, self.taken_at_ms) {
            view["takenBy"] = party(by);
            view["takenAt"] = json!(at);
        }
        if let Some(at) = self.ended_at_ms {
            view["endedAt"] = json!(at);
            view["durationMs"] = json!(at.saturating_sub(self.requested_at_ms));
        }
        if let Some(by) = &self.ended_by {
            let key = match self.state {
                HandoffState::Returned => "returnedBy",
                _ => "endedBy",
            };
            view[key] = party(by);
        }
        if let Some(why) = &self.withdrawn_reason {
            view["withdrawnReason"] = json!(why);
        }
        view
    }

    /// The evidence/activity event of the latest transition (`timestampMs` = when).
    fn event(&self, at_ms: u64) -> Value {
        let mut event = self.to_json(at_ms);
        if let Some(map) = event.as_object_mut() {
            map.remove("elapsedMs");
            map.remove("returnVia");
        }
        event["timestampMs"] = json!(at_ms);
        event
    }
}

/// The inputs of a request (the host fills the lease and navigation from the engine).
#[derive(Debug, Clone)]
pub struct HandoffRequest {
    pub reason: String,
    pub by: Provenance,
    pub now_ms: u64,
    pub allow_headless: bool,
    pub window_present: bool,
    pub lease_owner: Option<String>,
    pub navigation_id: Option<u64>,
}

/// One transition for the activity log and the evidence timeline.
#[derive(Debug, Clone, PartialEq)]
pub struct HandoffEvent {
    pub space: String,
    pub event: Value,
}

fn state_error(message: impl Into<String>) -> CommandError {
    CommandError::new("HANDOFF_STATE", message)
}

/// H03 (D1): taking or returning control is for the person: the window, the local CLI, or
/// an untagged local socket or stdin. MCP, the Gherkin runner and a group's sync never
/// may, whatever label they send.
pub fn check_handoff_channel(action: HandoffAction, by: &Provenance) -> Result<(), CommandError> {
    let person_only = matches!(action, HandoffAction::Take | HandoffAction::Return);
    if person_only && matches!(by.via, Via::Mcp | Via::Gherkin | Via::Group) {
        return Err(CommandError::new(
            "HANDOFF_RETURN_FORBIDDEN",
            format!(
                "handoff {} is for the person: use the window («Devolver al agente») or `nautaz cli handoff` locally, never {}",
                action.as_str(),
                by.via.as_str()
            ),
        ));
    }
    Ok(())
}

/// H02: what a pending handoff holds back: every command the 042-B pause refuses
/// ([`is_mutation`]) except `handoff` itself.
pub fn handoff_blocks_command(command: &Command) -> bool {
    is_mutation(command) && !matches!(command, Command::Handoff(_))
}

/// Handoffs of the open spaces, kept by the host and shared with the window.
#[derive(Debug, Default)]
pub struct HandoffBoard {
    spaces: BTreeMap<String, Handoff>,
    next_id: u64,
    events: Vec<HandoffEvent>,
}

impl HandoffBoard {
    pub fn get(&self, space: &str) -> Option<&Handoff> {
        self.spaces.get(space)
    }

    /// `status.handoff` (`null` when the space never had one).
    pub fn view(&self, space: &str, now_ms: u64) -> Value {
        self.spaces
            .get(space)
            .map_or(Value::Null, |handoff| handoff.to_json(now_ms))
    }

    /// Spaces waiting for a person.
    pub fn pending(&self) -> impl Iterator<Item = (&str, &Handoff)> {
        self.spaces
            .iter()
            .filter(|(_, h)| h.state.pending())
            .map(|(space, h)| (space.as_str(), h))
    }

    /// D3: pending requests made under a lease, with its owner.
    pub fn leased_pending(&self) -> Vec<(String, String)> {
        self.pending()
            .filter_map(|(space, h)| h.lease_owner.clone().map(|owner| (space.to_owned(), owner)))
            .collect()
    }

    fn push_event(&mut self, space: &str, at_ms: u64) {
        if let Some(handoff) = self.spaces.get(space) {
            let event = handoff.event(at_ms);
            self.events.push(HandoffEvent {
                space: space.to_owned(),
                event,
            });
        }
    }

    /// Transitions since the last drain (activity, evidence).
    pub fn drain_events(&mut self) -> Vec<HandoffEvent> {
        std::mem::take(&mut self.events)
    }

    /// D2 and the state check of a request, before anything runs.
    pub fn check_request(
        &self,
        space: &str,
        allow_headless: bool,
        window_present: bool,
    ) -> Result<(), CommandError> {
        if !window_present && !allow_headless {
            return Err(CommandError::new(
                "NO_DESKTOP",
                "no Nautaz window is open, so nobody can take control; pass allowHeadless:true to wait for `nautaz cli handoff {action:\"return\"}` instead",
            ));
        }
        if let Some(current) = self.spaces.get(space)
            && current.state.pending()
        {
            return Err(state_error(format!(
                "space {space} already has a handoff {}",
                current.state.as_str()
            )));
        }
        Ok(())
    }

    /// H01: the space waits for a person.
    pub fn request(&mut self, space: &str, request: HandoffRequest) -> Result<Value, CommandError> {
        self.check_request(space, request.allow_headless, request.window_present)?;
        let reason = sanitize_handoff_reason(&request.reason)?;
        self.next_id += 1;
        self.spaces.insert(
            space.to_owned(),
            Handoff {
                id: self.next_id,
                state: HandoffState::Requested,
                reason,
                requested_by: request.by,
                requested_at_ms: request.now_ms,
                allow_headless: request.allow_headless,
                lease_owner: request.lease_owner,
                navigation_id: request.navigation_id,
                taken_by: None,
                taken_at_ms: None,
                ended_by: None,
                ended_at_ms: None,
                withdrawn_reason: None,
            },
        );
        self.push_event(space, request.now_ms);
        Ok(self.view(space, request.now_ms))
    }

    fn pending_mut(&mut self, space: &str) -> Result<&mut Handoff, CommandError> {
        match self.spaces.get_mut(space) {
            Some(handoff) if handoff.state.pending() => Ok(handoff),
            Some(handoff) => Err(state_error(format!(
                "the handoff of space {space} is already {}",
                handoff.state.as_str()
            ))),
            None => Err(state_error(format!(
                "space {space} has no handoff requested"
            ))),
        }
    }

    /// H07: the person takes control (window only: a headless request has no window).
    pub fn take(
        &mut self,
        space: &str,
        by: &Provenance,
        now_ms: u64,
    ) -> Result<Value, CommandError> {
        check_handoff_channel(HandoffAction::Take, by)?;
        let handoff = self.pending_mut(space)?;
        if handoff.state != HandoffState::Requested {
            return Err(state_error("the person already took control"));
        }
        if handoff.allow_headless {
            return Err(state_error(
                "a headless handoff has no window to take it; return it with the CLI",
            ));
        }
        handoff.state = HandoffState::Taken;
        handoff.taken_by = Some(by.clone());
        handoff.taken_at_ms = Some(now_ms);
        self.push_event(space, now_ms);
        Ok(self.view(space, now_ms))
    }

    /// H03: the person gives control back (requested or taken).
    pub fn return_control(
        &mut self,
        space: &str,
        by: &Provenance,
        now_ms: u64,
    ) -> Result<Value, CommandError> {
        check_handoff_channel(HandoffAction::Return, by)?;
        let handoff = self.pending_mut(space)?;
        handoff.state = HandoffState::Returned;
        handoff.ended_by = Some(by.clone());
        handoff.ended_at_ms = Some(now_ms);
        self.push_event(space, now_ms);
        Ok(self.view(space, now_ms))
    }

    /// H06: the agent withdraws its request while the person has not taken control.
    pub fn cancel(
        &mut self,
        space: &str,
        by: &Provenance,
        now_ms: u64,
    ) -> Result<Value, CommandError> {
        let handoff = self.pending_mut(space)?;
        if handoff.state != HandoffState::Requested {
            return Err(state_error(
                "the person already took control; only they can return it",
            ));
        }
        handoff.state = HandoffState::Cancelled;
        handoff.ended_by = Some(by.clone());
        handoff.ended_at_ms = Some(now_ms);
        self.push_event(space, now_ms);
        Ok(self.view(space, now_ms))
    }

    /// D3: the host withdraws a pending request (its lease ended, the space closed).
    pub fn withdraw(&mut self, space: &str, now_ms: u64, why: &str) -> Option<Value> {
        let handoff = self.spaces.get_mut(space).filter(|h| h.state.pending())?;
        handoff.state = HandoffState::Withdrawn;
        handoff.ended_at_ms = Some(now_ms);
        handoff.withdrawn_reason = Some(why.to_owned());
        self.push_event(space, now_ms);
        Some(self.view(space, now_ms))
    }

    /// The space closed: a pending request is withdrawn, then forgotten.
    pub fn forget(&mut self, space: &str, now_ms: u64) {
        self.withdraw(space, now_ms, WITHDRAWN_SPACE_CLOSED);
        self.spaces.remove(space);
    }

    /// Keep only the open spaces (a space closed elsewhere, a crash).
    pub fn retain(&mut self, live: &[String], now_ms: u64) {
        let gone: Vec<String> = self
            .spaces
            .keys()
            .filter(|space| !live.contains(space))
            .cloned()
            .collect();
        for space in gone {
            self.forget(&space, now_ms);
        }
    }

    /// H07: while a space waits for a person, the window's input (the person who took
    /// control) acts under the agent's lease: the host fills the lease the agent holds
    /// into the person's commands that need one. Never for the CLI, MCP or reads.
    pub fn lends_lease(&self, space: &str, command: &Command, by: &Provenance) -> bool {
        by.via == Via::Ui
            && handoff_blocks_command(command)
            && self.spaces.get(space).is_some_and(|h| h.state.pending())
    }

    /// H02: `HANDOFF_PENDING` (with the reason and the time waited) for a command that
    /// acts on a space waiting for a person, unless the person at the window sends it.
    pub fn blocks(
        &self,
        space: &str,
        command: &Command,
        by: &Provenance,
        now_ms: u64,
    ) -> Result<(), CommandError> {
        let Some(handoff) = self.spaces.get(space).filter(|h| h.state.pending()) else {
            return Ok(());
        };
        if by.via == Via::Ui || !handoff_blocks_command(command) {
            return Ok(());
        }
        let elapsed = now_ms.saturating_sub(handoff.requested_at_ms);
        Err(CommandError::new(
            "HANDOFF_PENDING",
            format!(
                "space {space} is waiting for a person ({}): «{}». Nothing was run; wait with wait {{condition:{{kind:\"handoff\"}}}}",
                handoff.state.as_str(),
                handoff.reason
            ),
        )
        .with_details(json!({
            "reason": handoff.reason,
            "state": handoff.state,
            "elapsedMs": elapsed,
            "requestedBy": party(&handoff.requested_by),
        })))
    }
}

/// H07: `command` with `lease` set to `token` when it has none (the person's input
/// during a handoff, see [`HandoffBoard::lends_lease`]).
pub fn with_lease(command: Command, token: &str) -> Result<Command, CommandError> {
    let mut wire =
        serde_json::to_value(&command).map_err(|e| CommandError::new("INTERNAL", e.to_string()))?;
    let Some(params) = wire.get_mut("params").and_then(Value::as_object_mut) else {
        return Ok(command);
    };
    if params.get("lease").is_some_and(|lease| !lease.is_null()) {
        return Ok(command);
    }
    params.insert("lease".into(), json!(token));
    serde_json::from_value(wire).map_err(|e| CommandError::new("INTERNAL", e.to_string()))
}

/// H04: the result of a handoff wait once control came back.
#[derive(Debug, Clone, PartialEq)]
pub struct HandoffReturned {
    pub returned_by: Provenance,
    pub duration_ms: u64,
    pub navigation_id: Option<u64>,
}

/// H04: a `wait {kind:"handoff"}` on the space's current handoff.
#[derive(Debug, Clone, PartialEq)]
pub struct HandoffWait {
    pub space: String,
    pub handoff_id: u64,
    pub started_ms: u64,
    pub timeout_ms: u64,
}

impl HandoffWait {
    /// Waits on the latest handoff of the space; none → `HANDOFF_STATE`.
    pub fn start(
        board: &HandoffBoard,
        space: &str,
        timeout_ms: u64,
        now_ms: u64,
    ) -> Result<Self, CommandError> {
        let handoff = board.get(space).ok_or_else(|| {
            state_error(format!(
                "space {space} has no handoff to wait for; request one first"
            ))
        })?;
        Ok(Self {
            space: space.to_owned(),
            handoff_id: handoff.id,
            started_ms: now_ms,
            timeout_ms,
        })
    }

    /// `None` while still waiting; the outcome once returned, ended otherwise, cancelled
    /// (`cancel`) or timed out.
    pub fn poll(
        &self,
        board: &HandoffBoard,
        now_ms: u64,
        cancelled: bool,
    ) -> Option<Result<HandoffReturned, CommandError>> {
        if cancelled {
            return Some(Err(CommandError::new("CANCELLED", "operation cancelled")
                .with_details(json!({"cancelledAt": "wait handoff", "effectsMayHaveApplied": false, "space": self.space}))));
        }
        let ended = |code: &str, what: &str| {
            Some(Err(CommandError::new(
                code,
                format!("the handoff of space {} was {what}", self.space),
            )))
        };
        let Some(handoff) = board.get(&self.space).filter(|h| h.id == self.handoff_id) else {
            return ended("HANDOFF_WITHDRAWN", "withdrawn");
        };
        match handoff.state {
            HandoffState::Returned => Some(Ok(HandoffReturned {
                returned_by: handoff.ended_by.clone().unwrap_or(Provenance {
                    client: LABEL_USER.into(),
                    via: Via::Ui,
                    connection: None,
                }),
                duration_ms: handoff
                    .ended_at_ms
                    .unwrap_or(now_ms)
                    .saturating_sub(handoff.requested_at_ms),
                navigation_id: handoff.navigation_id,
            })),
            HandoffState::Cancelled => ended("HANDOFF_CANCELLED", "cancelled"),
            HandoffState::Withdrawn => ended("HANDOFF_WITHDRAWN", "withdrawn"),
            HandoffState::Requested | HandoffState::Taken => {
                let elapsed = now_ms.saturating_sub(self.started_ms);
                (elapsed >= self.timeout_ms).then(|| {
                    Err(
                        CommandError::wait_timeout(elapsed, self.timeout_ms).with_details(json!({
                            "condition": "handoff",
                            "state": handoff.state,
                            "reason": handoff.reason,
                        })),
                    )
                })
            }
        }
    }
}

/// H04: `timeoutMs` of a handoff wait (1 ms – 30 min).
pub fn validate_handoff_wait_timeout(timeout_ms: u64) -> Result<(), CommandError> {
    if !(1..=MAX_HANDOFF_WAIT_MS).contains(&timeout_ms) {
        return Err(CommandError::invalid_argument(format!(
            "a handoff wait takes timeoutMs 1..={MAX_HANDOFF_WAIT_MS}"
        )));
    }
    Ok(())
}

/// `Some(timeoutMs)` for `wait {condition:{kind:"handoff"}}`: the transports keep its
/// connection open that long (plus a margin) and park it instead of blocking the engine.
pub fn handoff_wait_timeout(command: &Command) -> Option<u64> {
    match command {
        Command::Wait {
            condition: WaitCondition::Handoff,
            timeout_ms,
            ..
        } => Some(*timeout_ms),
        _ => None,
    }
}

/// Same, from a raw request line (clients choose their read timeout before sending).
pub fn handoff_wait_timeout_of_request(request: &Value) -> Option<u64> {
    (request["method"] == "wait" && request["params"]["condition"]["kind"] == "handoff").then(
        || {
            request["params"]["timeoutMs"]
                .as_u64()
                .unwrap_or(DEFAULT_TIMEOUT_MS)
        },
    )
}

/// H09: index of the first `handoff` step of a plan.
pub fn first_handoff_step(steps: &[PlanStep]) -> Option<usize> {
    steps
        .iter()
        .position(|step| matches!(step, PlanStep::Handoff { .. }))
}

/// H09: `PLAN_HANDOFF`: the plan stopped at its handoff step with the request made; the
/// remaining steps come back to run after the wait.
pub fn plan_handoff_error(
    stopped_at: usize,
    step: &PlanStep,
    remaining: &[PlanStep],
    handoff: Value,
    completed: Value,
) -> CommandError {
    let reason = match step {
        PlanStep::Handoff { reason, .. } => reason.clone(),
        _ => String::new(),
    };
    CommandError::new(
        "PLAN_HANDOFF",
        format!(
            "the plan stopped at step {stopped_at} to hand control to a person: «{reason}». Wait with wait {{condition:{{kind:\"handoff\"}}}}, then run remainingSteps"
        ),
    )
    .with_details(json!({
        "stoppedAt": stopped_at,
        "handoff": handoff,
        "steps": completed,
        "remainingSteps": remaining.iter().map(compact_step).collect::<Vec<_>>(),
    }))
}

/// A plan step as sent again: its wire shape without `null` members.
fn compact_step(step: &PlanStep) -> Value {
    let mut value = serde_json::to_value(step).unwrap_or(Value::Null);
    if let Some(map) = value.as_object_mut() {
        map.retain(|_, v| !v.is_null());
    }
    value
}

/// N01: `[a-z0-9-]`, 1–48 characters.
pub fn validate_space_name(name: &str) -> Result<(), CommandError> {
    let ok = !name.is_empty()
        && name.len() <= MAX_SPACE_NAME_CHARS
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    if !ok {
        return Err(CommandError::invalid_argument(format!(
            "space name {name:?} must be 1..={MAX_SPACE_NAME_CHARS} characters of [a-z0-9-]"
        )));
    }
    Ok(())
}

/// N03: the name of a `@name` reference in `space`.
pub fn space_name_ref(space: &Value) -> Option<&str> {
    space
        .as_str()
        .and_then(|s| s.strip_prefix(SPACE_NAME_PREFIX))
}

/// N03: `params.spaceName` → `params.space = "@name"` (both, or a bad name → error).
pub fn rewrite_space_name(params: &mut serde_json::Map<String, Value>) -> Result<(), String> {
    let Some(name) = params.remove("spaceName") else {
        return Ok(());
    };
    let name = name
        .as_str()
        .ok_or_else(|| "spaceName must be a string".to_string())?;
    validate_space_name(name).map_err(|e| e.message)?;
    if params.contains_key("space") {
        return Err("pass either space or spaceName, not both".into());
    }
    params.insert("space".into(), json!(format!("{SPACE_NAME_PREFIX}{name}")));
    Ok(())
}

/// N02: what `space.create {name, reuse}` does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NameDecision {
    Create,
    Reuse(String),
}

/// N01: names of the open spaces (unique; host state).
#[derive(Debug, Default, Clone)]
pub struct SpaceNames {
    by_name: BTreeMap<String, String>,
}

impl SpaceNames {
    pub fn lookup(&self, name: &str) -> Option<&str> {
        self.by_name.get(name).map(String::as_str)
    }

    pub fn name_of(&self, space: &str) -> Option<&str> {
        self.by_name
            .iter()
            .find(|(_, id)| id.as_str() == space)
            .map(|(name, _)| name.as_str())
    }

    /// N01/N02: create, reuse, or `SPACE_NAME_TAKEN`.
    pub fn decide(&self, name: &str, reuse: bool) -> Result<NameDecision, CommandError> {
        validate_space_name(name)?;
        match self.lookup(name) {
            None => Ok(NameDecision::Create),
            Some(id) if reuse => Ok(NameDecision::Reuse(id.to_owned())),
            Some(id) => Err(CommandError::new(
                "SPACE_NAME_TAKEN",
                format!(
                    "space name {name:?} is used by open space {id}; pass reuse:true to get it"
                ),
            )
            .with_details(json!({"name": name, "space": id}))),
        }
    }

    pub fn assign(&mut self, name: &str, space: &str) {
        self.by_name.insert(name.to_owned(), space.to_owned());
    }

    pub fn forget_space(&mut self, space: &str) {
        self.by_name.retain(|_, id| id != space);
    }

    pub fn retain(&mut self, live: &[String]) {
        self.by_name.retain(|_, id| live.contains(id));
    }

    pub fn is_empty(&self) -> bool {
        self.by_name.is_empty()
    }

    /// N03: a command whose `space` is a `@name` reference, with the id instead. Anything
    /// else is returned unchanged; an unknown name is `UNKNOWN_SPACE`.
    pub fn resolve_command(&self, command: Command) -> Result<Command, CommandError> {
        let mut wire = serde_json::to_value(&command)
            .map_err(|e| CommandError::new("INTERNAL", e.to_string()))?;
        let Some(name) = space_name_ref(&wire["params"]["space"]).map(str::to_owned) else {
            return Ok(command);
        };
        let id = self.lookup(&name).ok_or_else(|| {
            CommandError::new("UNKNOWN_SPACE", format!("no open space is named {name:?}"))
        })?;
        wire["params"]["space"] = json!(id);
        serde_json::from_value(wire).map_err(|e| CommandError::new("INTERNAL", e.to_string()))
    }
}

/// `capabilities.handoff` and `capabilities.spaceNames`.
pub fn handoff_capability(window_present: bool) -> Value {
    json!({
        "command": "handoff",
        "actions": HANDOFF_ACTIONS,
        "states": HANDOFF_STATES,
        "maxReasonChars": MAX_HANDOFF_REASON_CHARS,
        "wait": {"condition": "handoff", "maxTimeoutMs": MAX_HANDOFF_WAIT_MS, "result": ["returnedBy", "durationMs", "navigated", "url"]},
        "blocks": "mutations (same list as a paused connection) → HANDOFF_PENDING",
        "returnBy": ["window", "cli"],
        "mcp": ["request", "cancel", "status"],
        "window": window_present,
        "withoutWindow": if window_present { "n/a" } else { "NO_DESKTOP unless allowHeadless:true (return with the CLI)" },
        "expiry": "none; withdrawn when the requesting lease ends with no handoff wait running",
        "planStep": "handoff → PLAN_HANDOFF with remainingSteps",
    })
}

pub fn space_names_capability() -> Value {
    json!({
        "create": "space.create {name, reuse}",
        "rule": "[a-z0-9-]{1,48}",
        "unique": "among open spaces (SPACE_NAME_TAKEN)",
        "param": "spaceName (instead of space, in any command)",
        "authority": false,
    })
}

#[cfg(test)]
#[path = "handoff_tests.rs"]
mod tests;
