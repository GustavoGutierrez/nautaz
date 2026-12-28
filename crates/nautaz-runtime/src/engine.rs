//! The single port between the application runtime and the browser engine.
//!
//! All calls happen on the engine thread (the CEF browser-process UI thread).
//! The trait is synchronous on purpose: CEF owns its message loop, so an async
//! facade would misrepresent the execution model.

use nautaz_protocol::{
    ActivitySource, Command, CommandError, ScrollApply, ScrollDiscard, ScrollMethod, ScrollSample,
};
use serde_json::Value;

/// Spec 043-A: one poll of a review group member.
#[derive(Debug, Clone, PartialEq)]
pub struct SyncSample {
    pub navigation_id: u64,
    pub url: String,
    pub scroll: Option<ScrollSample>,
}

/// Spec 043-A: what following a scroll did on the target.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ScrollFollow {
    Applied { top: f64, method: ScrollMethod },
    Discarded(ScrollDiscard),
}

pub trait BrowserEngine {
    /// Pumps the engine message loop and processes pending callbacks.
    fn tick(&mut self);

    /// Executes an already validated command.
    fn execute(&mut self, command: Command) -> Result<Value, CommandError>;

    /// Spec 014: executes a command that arrived through `source` (the host records it in
    /// the space's activity). Engines without a log just execute it.
    fn execute_from(
        &mut self,
        command: Command,
        source: ActivitySource,
    ) -> Result<Value, CommandError> {
        let _ = source;
        self.execute(command)
    }

    /// Spec 042-B: [`Self::execute_from`] for a request that named its client (`client`
    /// envelope member). The host checks the connection (paused, revoked) and records the
    /// provenance; engines without connections ignore the tag.
    fn execute_tagged(
        &mut self,
        command: Command,
        source: ActivitySource,
        client: Option<&nautaz_protocol::ClientTag>,
    ) -> Result<Value, CommandError> {
        let _ = client;
        self.execute_from(command, source)
    }

    /// Spec 014: redacted `status` view of a space, read without side effects (no evidence
    /// entry, no activity entry). Unknown space = error.
    fn observe_status(&mut self, space: &str) -> Result<Value, CommandError> {
        self.execute(Command::Status {
            space: space.to_owned(),
        })
    }

    /// Spec 043-A: what a review group reads from a member on each poll: its navigation, its
    /// committed URL (raw, never returned to a client) and, when `scroll`, the scroll state
    /// of its top document. No activity or evidence entry.
    fn sync_sample(&mut self, space: &str, scroll: bool) -> Result<SyncSample, CommandError> {
        let _ = (space, scroll);
        Err(CommandError::new(
            "UNSUPPORTED_ACTION",
            "this engine cannot sync review groups",
        ))
    }

    /// Spec 043-A: scroll the top document of `apply.target` to follow the source (anchor
    /// first, fraction otherwise). Respects the target's lease (`LEASE_REQUIRED`) and drops
    /// the apply when the target navigated since the decision.
    fn scroll_follow(&mut self, apply: &ScrollApply) -> Result<ScrollFollow, CommandError> {
        let _ = apply;
        Err(CommandError::new(
            "UNSUPPORTED_ACTION",
            "this engine cannot sync review groups",
        ))
    }

    /// Spec 053: the host pushes one handoff transition of `space` (requested, taken,
    /// returned, cancelled, withdrawn) so the engine keeps it in `status.handoffEvents` and
    /// the evidence timeline. Engines without evidence ignore it.
    fn record_handoff_event(&mut self, space: &str, event: Value) {
        let _ = (space, event);
    }

    /// Spec 053 (H07): the token of the lease held on `space` right now (never serialized;
    /// the host lends it to the person's window input during a handoff only).
    fn handoff_lease(&mut self, space: &str) -> Option<String> {
        let _ = space;
        None
    }

    /// Spec 053 (H04): a transport may park `command` instead of executing it when it only
    /// waits for a person (`wait {condition:{kind:"handoff"}}`), so the engine thread keeps
    /// serving other requests. `None` = not parkable here, execute it as usual; `Some(id)`
    /// = parked (answer it from [`Self::poll_parked`]); an error is the answer right away.
    fn try_park(
        &mut self,
        command: &Command,
        source: ActivitySource,
        client: Option<&nautaz_protocol::ClientTag>,
    ) -> Option<Result<u64, CommandError>> {
        let _ = (command, source, client);
        None
    }

    /// Spec 053: the answer of a parked command once it is ready (`None` while waiting).
    fn poll_parked(&mut self, id: u64) -> Option<Result<Value, CommandError>> {
        let _ = id;
        None
    }

    /// Spec 053: abandon every parked command (shutting down) with `error`.
    fn drop_parked(&mut self) -> Vec<(u64, CommandError)> {
        Vec::new()
    }

    /// Spec 057 (N04): `false` when there is no browser behind this port, so the host
    /// refuses what needs one before doing its own part (profiles, names, quotas).
    fn browser_available(&self) -> bool {
        true
    }

    /// Spec 056 (M04): whether the engine of its space can run `command`. The host asks before
    /// its own side effects (profiles, quotas); the engine checks again when it executes.
    fn admits(&self, command: &Command) -> Result<(), CommandError> {
        let _ = command;
        Ok(())
    }

    /// Spec 056 (M16): `command` runs in the process of another engine. [`Self::try_park`]
    /// takes it, so that process never holds the engine thread.
    fn runs_apart(&self, command: &Command) -> bool {
        let _ = command;
        false
    }

    /// Starts an orderly close of every open space.
    fn close_all(&mut self);

    /// `true` once the engine finished closing.
    fn closing_done(&self) -> bool;
}

/// Scriptable engine used by daemon and transport tests.
#[cfg(test)]
pub struct FakeEngine {
    pub closing: bool,
    pub close_all_called: bool,
    pub handler: Handler,
    /// Spec 043-A: answers `sync_sample` (absent = unsupported).
    pub sampler: Option<Sampler>,
    /// Spec 043-A: answers `scroll_follow` (absent = unsupported).
    pub follower: Option<Follower>,
    /// Spec 053: answers `handoff_lease` (absent = no lease).
    pub lease_of: Option<LeaseOf>,
}

#[cfg(test)]
type Handler = Box<dyn FnMut(&Command) -> Result<Value, CommandError> + Send>;
#[cfg(test)]
type Sampler = Box<dyn FnMut(&str, bool) -> Result<SyncSample, CommandError> + Send>;
#[cfg(test)]
type LeaseOf = Box<dyn FnMut(&str) -> Option<String> + Send>;
#[cfg(test)]
type Follower = Box<dyn FnMut(&ScrollApply) -> Result<ScrollFollow, CommandError> + Send>;

#[cfg(test)]
impl FakeEngine {
    pub fn new(
        handler: impl FnMut(&Command) -> Result<Value, CommandError> + Send + 'static,
    ) -> Self {
        Self {
            closing: false,
            close_all_called: false,
            handler: Box::new(handler),
            sampler: None,
            follower: None,
            lease_of: None,
        }
    }
}

#[cfg(test)]
impl BrowserEngine for FakeEngine {
    fn tick(&mut self) {}

    fn execute(&mut self, command: Command) -> Result<Value, CommandError> {
        let result = (self.handler)(&command);
        if matches!(&command, Command::Shutdown) {
            self.closing = true;
        }
        result
    }

    fn sync_sample(&mut self, space: &str, scroll: bool) -> Result<SyncSample, CommandError> {
        match &mut self.sampler {
            Some(sampler) => sampler(space, scroll),
            None => Err(CommandError::new("UNSUPPORTED_ACTION", "no sampler")),
        }
    }

    fn scroll_follow(&mut self, apply: &ScrollApply) -> Result<ScrollFollow, CommandError> {
        match &mut self.follower {
            Some(follower) => follower(apply),
            None => Err(CommandError::new("UNSUPPORTED_ACTION", "no follower")),
        }
    }

    fn handoff_lease(&mut self, space: &str) -> Option<String> {
        self.lease_of.as_mut().and_then(|lease_of| lease_of(space))
    }

    fn close_all(&mut self) {
        self.close_all_called = true;
        self.closing = true;
    }

    fn closing_done(&self) -> bool {
        self.closing
    }
}
