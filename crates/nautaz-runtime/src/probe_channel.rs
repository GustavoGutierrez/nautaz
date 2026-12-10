//! The per-space probe reply channel: a page probe posts its JSON payload as a console
//! message tagged with a nonce, and the waiting caller takes the payload of its own nonce.
//!
//! Several probes may wait on one space at the same time: in the desktop window a side-lane
//! task (`scrollBy`, `touch`, `click`…) yields while it waits for its probe, and the engine
//! tick runs meanwhile (spec 043-A group sync probes the same member). A single slot let
//! the later probe overwrite the earlier one's nonce, which then failed with
//! `PROBE_FAILED: probe channel closed without payload`. Each nonce has its own slot here.
use std::collections::HashMap;

/// State of one waiting probe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbePoll {
    /// Registered, no payload yet.
    Waiting,
    /// The payload arrived; the slot is released.
    Ready(String),
    /// Not registered (never opened, abandoned or every probe was closed).
    Gone,
}

#[derive(Debug, Default)]
pub struct ProbeChannel {
    pending: HashMap<String, Option<String>>,
}

impl ProbeChannel {
    /// Registers a probe that is about to run.
    pub fn open(&mut self, nonce: &str) {
        self.pending.insert(nonce.to_owned(), None);
    }

    /// A probe message arrived. True when a waiting probe owns the nonce (the message is
    /// consumed); a late reply of an abandoned probe, or a foreign one, is not.
    pub fn deliver(&mut self, nonce: &str, payload: &str) -> bool {
        match self.pending.get_mut(nonce) {
            Some(slot @ None) => {
                *slot = Some(payload.to_owned());
                true
            }
            _ => false,
        }
    }

    /// The caller's own probe: its payload (releasing the slot) or whether it still waits.
    pub fn poll(&mut self, nonce: &str) -> ProbePoll {
        match self.pending.get(nonce) {
            None => ProbePoll::Gone,
            Some(None) => ProbePoll::Waiting,
            Some(Some(_)) => ProbePoll::Ready(
                self.pending
                    .remove(nonce)
                    .flatten()
                    .expect("slot holds a payload"),
            ),
        }
    }

    /// The caller stops waiting (timeout, error): its slot is released.
    pub fn abandon(&mut self, nonce: &str) {
        self.pending.remove(nonce);
    }

    /// The renderer is gone: every waiting probe ends.
    pub fn close_all(&mut self) {
        self.pending.clear();
    }

    /// Probes still registered.
    pub fn pending(&self) -> usize {
        self.pending.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_probe_gets_its_own_payload_and_releases_the_slot() {
        let mut channel = ProbeChannel::default();
        channel.open("a");
        assert_eq!(channel.poll("a"), ProbePoll::Waiting);
        assert!(channel.deliver("a", "{\"x\":1}"));
        assert_eq!(channel.poll("a"), ProbePoll::Ready("{\"x\":1}".into()));
        assert_eq!(channel.poll("a"), ProbePoll::Gone);
        assert_eq!(channel.pending(), 0);
    }

    #[test]
    fn a_second_probe_on_the_same_space_does_not_steal_the_first_one() {
        // The window bug: a side-lane `scrollBy` waits, the group sync probes the same
        // space meanwhile and completes first.
        let mut channel = ProbeChannel::default();
        channel.open("command");
        channel.open("sync");
        assert!(channel.deliver("sync", "{\"top\":0}"));
        assert_eq!(channel.poll("sync"), ProbePoll::Ready("{\"top\":0}".into()));
        assert_eq!(channel.poll("command"), ProbePoll::Waiting);
        assert!(channel.deliver("command", "{\"ok\":true}"));
        assert_eq!(
            channel.poll("command"),
            ProbePoll::Ready("{\"ok\":true}".into())
        );
    }

    #[test]
    fn replies_in_any_order_reach_their_owner() {
        let mut channel = ProbeChannel::default();
        channel.open("a");
        channel.open("b");
        assert!(channel.deliver("a", "A"));
        assert!(channel.deliver("b", "B"));
        assert_eq!(channel.poll("b"), ProbePoll::Ready("B".into()));
        assert_eq!(channel.poll("a"), ProbePoll::Ready("A".into()));
    }

    #[test]
    fn late_foreign_and_duplicate_replies_are_not_consumed() {
        let mut channel = ProbeChannel::default();
        assert!(!channel.deliver("unknown", "x"));
        channel.open("a");
        channel.abandon("a");
        assert!(!channel.deliver("a", "late"));
        assert_eq!(channel.poll("a"), ProbePoll::Gone);
        channel.open("b");
        assert!(channel.deliver("b", "first"));
        assert!(!channel.deliver("b", "second"));
        assert_eq!(channel.poll("b"), ProbePoll::Ready("first".into()));
    }

    #[test]
    fn closing_ends_every_waiting_probe() {
        let mut channel = ProbeChannel::default();
        channel.open("a");
        channel.open("b");
        channel.close_all();
        assert_eq!(channel.poll("a"), ProbePoll::Gone);
        assert_eq!(channel.poll("b"), ProbePoll::Gone);
        assert_eq!(channel.pending(), 0);
    }
}
