//! Spec 053: handoffs (`handoff`, `wait {kind:"handoff"}`, plan `handoff` step) and space
//! names (`space.create {name, reuse}`, `spaceName`) on the host.
//!
//! The rules are pure ([`nautaz_protocol::HandoffBoard`], [`nautaz_protocol::SpaceNames`]);
//! this module applies them around the engine:
//!
//! - The board is shared ([`HostEngine::handoffs_handle`]): the window takes and returns
//!   control on it directly when a command task holds the host, or calls
//!   `execute_from(handoff {action:"take"|"return"}, ActivitySource::Ui)` when it is free.
//!   Every transition is drained on the next command or `tick` into the engine
//!   (`status.handoffEvents` → evidence) and the activity log.
//! - A handoff wait is parked by the transports ([`BrowserEngine::try_park`]) so the engine
//!   thread keeps serving other requests (the CLI's `return` among them); called directly
//!   it waits cooperatively ([`crate::cooperative::sleep`]).
//! - D3: a request made under a lease is withdrawn when that lease ends, unless a handoff
//!   wait on the space is running (the waiting agent is alive; a lease lasts 5 min at most
//!   and cannot be renewed, a wait up to 30 min).

use super::*;
use crate::cancel::CancelToken;
use nautaz_protocol::{
    HandoffAction, HandoffBoard, HandoffQuery, HandoffRequest, HandoffWait, NameDecision,
    WITHDRAWN_LEASE_ENDED, check_handoff_channel, handoff_wait_timeout, plan_handoff_error,
    unix_time_ms,
};
use std::sync::MutexGuard;
use std::time::{Duration, Instant};

/// How often (at most) the host reads the lease of a space with a leased request (D3).
const LEASE_CHECK_EVERY_MS: u64 = 250;
/// Poll period of a blocking handoff wait.
const WAIT_POLL: Duration = Duration::from_millis(50);

/// One handoff wait in flight (parked or blocking).
pub(super) struct ParkedWait {
    wait: HandoffWait,
    token: Option<CancelToken>,
    source: ActivitySource,
    provenance: Provenance,
    started: Instant,
}

fn poisoned() -> CommandError {
    CommandError::new("INTERNAL", "handoff board poisoned")
}

impl<E: BrowserEngine> HostEngine<E> {
    /// Spec 053 (H04): `cancel` generations shared with the engine and the socket listener.
    pub fn with_cancel(mut self, cancel: Arc<crate::cancel::CancelRegistry>) -> Self {
        self.cancel = Some(cancel);
        self
    }

    /// Spec 053: the handoff board, for the window (banner, «Tomar el control», «Devolver
    /// al agente»). Use `take`/`return_control` with the window's provenance
    /// (`nautaz_protocol::provenance(ActivitySource::Ui, None)`); the host drains the
    /// transitions into the activity log and the evidence on its next `tick`.
    pub fn handoffs_handle(&self) -> Arc<Mutex<HandoffBoard>> {
        self.handoffs.clone()
    }

    /// Spec 053: `status.handoff` of a space (`null` without one).
    pub fn handoff_view(&self, space: &str) -> Value {
        self.handoffs
            .lock()
            .map(|board| board.view(space, unix_time_ms()))
            .unwrap_or(Value::Null)
    }

    /// Spec 053 (N01): the name of a space, if it has one.
    pub fn space_name(&self, space: &str) -> Option<&str> {
        self.names.name_of(space)
    }

    /// D2: a window is open (the `capabilities.window.present` fact).
    pub(super) fn window_present(&self) -> bool {
        self.facts
            .get("window")
            .and_then(|window| window.get("present"))
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }

    fn board(&self) -> Result<MutexGuard<'_, HandoffBoard>, CommandError> {
        self.handoffs.lock().map_err(|_| poisoned())
    }

    /// Spec 042-B: a tagged request is checked (paused, revoked) before anything runs.
    pub(super) fn admit(
        &mut self,
        client: Option<&nautaz_protocol::Client>,
        command: &Command,
        source: ActivitySource,
        provenance: &Provenance,
    ) -> Result<(), CommandError> {
        let Some(client) = client else {
            return Ok(());
        };
        let admitted = self
            .connections
            .lock()
            .map_err(|_| CommandError::new("INTERNAL", "connection registry poisoned"))?
            .admit(client, command, unix_time_ms());
        if let Err(error) = admitted {
            let (method, space) = method_and_space(command);
            return self.refuse(space.as_deref(), &method, source, provenance, error);
        }
        Ok(())
    }

    /// Records a command refused before the engine and returns the error.
    fn refuse<T>(
        &mut self,
        space: Option<&str>,
        method: &str,
        source: ActivitySource,
        provenance: &Provenance,
        error: CommandError,
    ) -> Result<T, CommandError> {
        let refused = Err(error);
        if let Some(space) = space {
            self.record(
                space, method, source, provenance, false, &refused, 0.0, false,
            );
        }
        refused.map(|_: Value| unreachable!())
    }

    /// H02: `HANDOFF_PENDING` for a command acting on a space that waits for a person.
    pub(super) fn handoff_guard(
        &mut self,
        space: &str,
        command: &Command,
        method: &str,
        source: ActivitySource,
        provenance: &Provenance,
    ) -> Result<(), CommandError> {
        let blocked = self
            .board()?
            .blocks(space, command, provenance, unix_time_ms());
        match blocked {
            Ok(()) => Ok(()),
            Err(error) => self.refuse(Some(space), method, source, provenance, error),
        }
    }

    /// H07: the person's window input on a space waiting for them acts under the agent's
    /// lease (see [`HandoffBoard::lends_lease`]).
    pub(super) fn lend_lease(
        &mut self,
        command: Command,
        provenance: &Provenance,
    ) -> Result<Command, CommandError> {
        let (_, space) = method_and_space(&command);
        let Some(space) = space else {
            return Ok(command);
        };
        if !self.board()?.lends_lease(&space, &command, provenance) {
            return Ok(command);
        }
        match self.inner.handoff_lease(&space) {
            Some(token) => nautaz_protocol::with_lease(command, &token),
            None => Ok(command),
        }
    }

    /// D3 (throttled) and the drain of the board's transitions.
    pub(super) fn refresh_handoffs(&mut self) {
        let now = unix_time_ms();
        if now.saturating_sub(self.last_lease_check_ms) >= LEASE_CHECK_EVERY_MS {
            self.last_lease_check_ms = now;
            let leased = self
                .handoffs
                .lock()
                .map(|board| board.leased_pending())
                .unwrap_or_default();
            for (space, owner) in leased {
                if self.waiting.get(&space).copied().unwrap_or(0) > 0 {
                    continue;
                }
                let lease_alive = match self.inner.observe_status(&space) {
                    Ok(status) => status["leaseOwner"].as_str() == Some(owner.as_str()),
                    Err(_) => {
                        // The space is gone (closed elsewhere, crashed).
                        if let Ok(mut board) = self.handoffs.lock() {
                            board.forget(&space, now);
                        }
                        self.names.forget_space(&space);
                        continue;
                    }
                };
                if !lease_alive && let Ok(mut board) = self.handoffs.lock() {
                    board.withdraw(&space, now, WITHDRAWN_LEASE_ENDED);
                }
            }
        }
        let events = self
            .handoffs
            .lock()
            .map(|mut board| board.drain_events())
            .unwrap_or_default();
        let mut touched: Vec<String> = Vec::new();
        for event in events {
            self.inner.record_handoff_event(&event.space, event.event);
            if !touched.contains(&event.space) {
                touched.push(event.space);
            }
        }
        for space in touched {
            let _ = self.harvest(&space);
        }
    }

    /// `status` (and `space.list` rows, the window's `observe_status`): `name` and
    /// `handoff` of the space.
    pub(super) fn decorate_status(&self, space: &str, value: &mut Value) {
        if let Some(object) = value.as_object_mut() {
            object.insert("name".into(), json!(self.names.name_of(space)));
            object.insert("handoff".into(), self.handoff_view(space));
        }
    }

    pub(super) fn decorate_list(&mut self, value: &mut Value) {
        let Some(rows) = value.as_array_mut() else {
            return;
        };
        let live: Vec<String> = rows
            .iter()
            .filter_map(|row| row["id"].as_str().map(str::to_owned))
            .collect();
        self.names.retain(&live);
        if let Ok(mut board) = self.handoffs.lock() {
            board.retain(&live, unix_time_ms());
        }
        for row in rows.iter_mut() {
            if let Some(id) = row["id"].as_str().map(str::to_owned) {
                self.decorate_status(&id, row);
            }
        }
    }

    /// A closed space frees its name and withdraws its pending handoff.
    pub(super) fn forget_space_handoff(&mut self, space: &str) {
        self.names.forget_space(space);
        if let Ok(mut board) = self.handoffs.lock() {
            board.forget(space, unix_time_ms());
            // The space is gone: its transitions have nowhere to go.
            board.drain_events();
        }
    }

    /// `handoff` (H01, H03, H06, D2).
    pub(super) fn execute_handoff(
        &mut self,
        query: &HandoffQuery,
        source: ActivitySource,
        provenance: &Provenance,
    ) -> Result<Value, CommandError> {
        let space = query.space.as_str();
        let method = "handoff";
        let wrap = |space: &str, view: Value| json!({"space": space, "handoff": view});
        match query.action {
            HandoffAction::Status => {
                // Unknown spaces answer like `status`.
                self.inner.observe_status(space)?;
                Ok(wrap(space, self.handoff_view(space)))
            }
            HandoffAction::Request => {
                let window = self.window_present();
                let checked = self
                    .board()?
                    .check_request(space, query.allow_headless, window);
                if let Err(error) = checked {
                    return self.refuse(Some(space), method, source, provenance, error);
                }
                // The engine checks the lease and reports it with the navigation.
                let info = self.execute_plain(
                    Command::Handoff(Box::new(query.clone())),
                    source,
                    provenance,
                )?;
                let request = HandoffRequest {
                    reason: query.reason.clone().unwrap_or_default(),
                    by: provenance.clone(),
                    now_ms: unix_time_ms(),
                    allow_headless: query.allow_headless,
                    window_present: window,
                    lease_owner: info["leaseOwner"].as_str().map(str::to_owned),
                    navigation_id: info["navigationId"].as_u64(),
                };
                let view = self.board()?.request(space, request)?;
                self.refresh_handoffs();
                Ok(wrap(space, view))
            }
            HandoffAction::Cancel => {
                let pending = self
                    .board()?
                    .get(space)
                    .is_some_and(|h| h.state == nautaz_protocol::HandoffState::Requested);
                if !pending {
                    let error = self
                        .board()?
                        .cancel(space, provenance, unix_time_ms())
                        .unwrap_err();
                    return self.refuse(Some(space), method, source, provenance, error);
                }
                self.execute_plain(
                    Command::Handoff(Box::new(query.clone())),
                    source,
                    provenance,
                )?;
                let view = self.board()?.cancel(space, provenance, unix_time_ms())?;
                self.refresh_handoffs();
                Ok(wrap(space, view))
            }
            HandoffAction::Take | HandoffAction::Return => {
                let started = Instant::now();
                let now = unix_time_ms();
                let result = check_handoff_channel(query.action, provenance).and_then(|()| {
                    let mut board = self.board()?;
                    if query.action == HandoffAction::Take {
                        board.take(space, provenance, now)
                    } else {
                        board.return_control(space, provenance, now)
                    }
                });
                let duration = started.elapsed().as_secs_f64() * 1000.0;
                self.record(
                    space, method, source, provenance, true, &result, duration, false,
                );
                let view = result?;
                self.refresh_handoffs();
                Ok(wrap(space, view))
            }
        }
    }

    fn start_wait(
        &mut self,
        command: &Command,
        provenance: &Provenance,
        source: ActivitySource,
    ) -> Result<ParkedWait, CommandError> {
        command.validate()?;
        let (Some(timeout), Command::Wait { space, .. }) = (handoff_wait_timeout(command), command)
        else {
            return Err(CommandError::invalid_argument("not a handoff wait"));
        };
        self.inner.observe_status(space)?;
        let wait = HandoffWait::start(&*self.board()?, space, timeout, unix_time_ms())?;
        *self.waiting.entry(space.clone()).or_default() += 1;
        Ok(ParkedWait {
            token: self.cancel.as_ref().map(|c| c.capture(Some(space))),
            wait,
            source,
            provenance: provenance.clone(),
            started: Instant::now(),
        })
    }

    /// `None` while still waiting; the answer (recorded) once done.
    fn poll_wait(&mut self, wait: &ParkedWait) -> Option<Result<Value, CommandError>> {
        let space = wait.wait.space.clone();
        let cancelled = match (&self.cancel, wait.token) {
            (Some(cancel), Some(token)) => cancel.is_cancelled(Some(&space), token),
            _ => false,
        };
        let outcome = wait
            .wait
            .poll(&*self.handoffs.lock().ok()?, unix_time_ms(), cancelled)?;
        if let Some(count) = self.waiting.get_mut(&space) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                self.waiting.remove(&space);
            }
        }
        let result = outcome.map(|returned| {
            let status = self.inner.observe_status(&space).unwrap_or(Value::Null);
            let navigated = match (returned.navigation_id, status["navigationId"].as_u64()) {
                (Some(before), Some(now)) => before != now,
                _ => false,
            };
            json!({
                "space": space,
                "condition": "handoff",
                "returnedBy": {"client": returned.returned_by.client, "via": returned.returned_by.via},
                "durationMs": returned.duration_ms,
                "navigated": navigated,
                "url": status["url"],
                "elapsedMs": wait.started.elapsed().as_millis() as u64,
            })
        });
        let duration = wait.started.elapsed().as_secs_f64() * 1000.0;
        self.record(
            &space,
            "wait",
            wait.source,
            &wait.provenance,
            false,
            &result,
            duration,
            true,
        );
        Some(result)
    }

    /// H04 without a transport that parks: wait here, cooperatively.
    pub(super) fn wait_handoff_blocking(
        &mut self,
        command: Command,
        source: ActivitySource,
        provenance: &Provenance,
    ) -> Result<Value, CommandError> {
        let wait = match self.start_wait(&command, provenance, source) {
            Ok(wait) => wait,
            Err(error) => {
                let (_, space) = method_and_space(&command);
                return self.refuse(space.as_deref(), "wait", source, provenance, error);
            }
        };
        loop {
            self.refresh_handoffs();
            if let Some(result) = self.poll_wait(&wait) {
                return result;
            }
            if !crate::cooperative::in_task() {
                self.inner.tick();
            }
            crate::cooperative::sleep(WAIT_POLL);
        }
    }

    pub(super) fn park_handoff_wait(
        &mut self,
        command: Command,
        source: ActivitySource,
        client: Option<&ClientTag>,
    ) -> Result<u64, CommandError> {
        let client = client.map(ClientTag::sanitize).transpose()?;
        let provenance = nautaz_protocol::provenance(source, client.as_ref());
        self.engine_gate(&command, client.as_ref(), source, &provenance)?;
        let command = self.names.resolve_command(command)?;
        self.admit(client.as_ref(), &command, source, &provenance)?;
        self.refresh_handoffs();
        let wait = match self.start_wait(&command, &provenance, source) {
            Ok(wait) => wait,
            Err(error) => {
                let (_, space) = method_and_space(&command);
                return self.refuse(space.as_deref(), "wait", source, &provenance, error);
            }
        };
        self.next_parked += 1;
        self.parked.insert(self.next_parked, wait);
        Ok(self.next_parked)
    }

    pub(super) fn poll_parked_wait(&mut self, id: u64) -> Option<Result<Value, CommandError>> {
        let Some(wait) = self.parked.remove(&id) else {
            return Some(Err(CommandError::new("INTERNAL", "unknown parked wait")));
        };
        match self.poll_wait(&wait) {
            Some(result) => Some(result),
            None => {
                self.parked.insert(id, wait);
                None
            }
        }
    }

    pub(super) fn drop_parked_waits(&mut self) -> Vec<(u64, CommandError)> {
        let parked = std::mem::take(&mut self.parked);
        self.waiting.clear();
        parked
            .into_keys()
            .map(|id| {
                (
                    id,
                    CommandError::new("CANCELLED", "Nautaz is shutting down"),
                )
            })
            .collect()
    }

    /// H09: run the steps before the first `handoff` step, make the request and stop with
    /// `PLAN_HANDOFF` and the remaining steps.
    pub(super) fn execute_plan_handoff(
        &mut self,
        command: Command,
        source: ActivitySource,
        provenance: &Provenance,
    ) -> Result<Value, CommandError> {
        let Command::Plan {
            space,
            lease,
            deadline_ms,
            stop_on_error,
            variables,
            steps,
            allow_evaluate,
        } = command
        else {
            return Err(CommandError::invalid_argument("not a plan"));
        };
        let index = nautaz_protocol::first_handoff_step(&steps).unwrap_or(0);
        let mut completed = json!([]);
        let mut known = json!({});
        if index > 0 {
            let before = Command::Plan {
                space: space.clone(),
                lease: lease.clone(),
                deadline_ms,
                stop_on_error,
                variables,
                steps: steps[..index].to_vec(),
                allow_evaluate,
            };
            let result = self.execute_plain(before, source, provenance)?;
            // A failed or cancelled first part answers as the plan did: no request.
            if result["completed"] != true {
                return Ok(result);
            }
            completed = result["steps"].clone();
            known = result["variables"].clone();
        }
        let PlanStep::Handoff {
            reason,
            allow_headless,
        } = &steps[index]
        else {
            return Err(CommandError::invalid_argument("not a handoff step"));
        };
        let query = HandoffQuery {
            space: space.clone(),
            action: HandoffAction::Request,
            reason: Some(reason.clone()),
            allow_headless: *allow_headless,
            lease,
        };
        let handoff = self.execute_handoff(&query, source, provenance)?;
        let mut error = plan_handoff_error(
            index,
            &steps[index],
            &steps[index + 1..],
            handoff["handoff"].clone(),
            completed,
        );
        if let Some(details) = error.details.as_mut() {
            details["variables"] = known;
        }
        Err(error)
    }

    /// N01/N02: `space.create {name, reuse}`.
    pub(super) fn execute_named_create(
        &mut self,
        command: Command,
        source: ActivitySource,
        provenance: &Provenance,
    ) -> Result<Value, CommandError> {
        let Command::Create {
            name: Some(name),
            reuse,
            engine,
            engine_build,
            ..
        } = &command
        else {
            return Err(CommandError::invalid_argument("space.create needs a name"));
        };
        self.check_opening(name)?;
        let name = name.clone();
        let decision = match self.names.decide(&name, *reuse) {
            // The named space may have been closed without the host seeing it.
            Ok(NameDecision::Reuse(id)) if self.inner.observe_status(&id).is_err() => {
                self.names.forget_space(&id);
                NameDecision::Create
            }
            Ok(NameDecision::Reuse(id)) => NameDecision::Reuse(id),
            Ok(NameDecision::Create) => NameDecision::Create,
            Err(error) if error.code == "SPACE_NAME_TAKEN" => {
                let id = self.names.lookup(&name).map(str::to_owned);
                if id
                    .as_deref()
                    .is_some_and(|id| self.inner.observe_status(id).is_err())
                {
                    self.names.forget_space(id.as_deref().unwrap_or_default());
                    NameDecision::Create
                } else {
                    return Err(error);
                }
            }
            Err(error) => return Err(error),
        };
        match decision {
            NameDecision::Reuse(id) => {
                if engine.is_some() {
                    let status = self.inner.observe_status(&id)?;
                    let engine = engine.as_deref().map(nautaz_protocol::parse_engine);
                    let build = engine_build.as_deref();
                    nautaz_protocol::check_engine_reuse(&status, engine.transpose()?, build)?;
                }
                let result = Ok(json!({"space": id, "name": name, "reused": true}));
                self.record(
                    &id,
                    "space.create",
                    source,
                    provenance,
                    false,
                    &result,
                    0.0,
                    true,
                );
                result
            }
            NameDecision::Create => {
                let mut result = self.execute_plain(command, source, provenance)?;
                let id = result
                    .get("space")
                    .or_else(|| result.get("id"))
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .ok_or_else(|| CommandError::new("INTERNAL", "space.create gave no id"))?;
                self.names.assign(&name, &id);
                result["name"] = json!(name);
                result["reused"] = json!(false);
                Ok(result)
            }
        }
    }
}

#[cfg(test)]
#[path = "host_handoff_tests.rs"]
mod tests;
