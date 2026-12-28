//! The per-space probe reply channel: a page probe posts its JSON payload as a console
//! message tagged with a nonce, and the waiting caller takes the payload of its own nonce.
//!
//! Several probes may wait on one space at the same time: in the desktop window a side-lane
//! task (`scrollBy`, `touch`, `click`…) yields while it waits for its probe, and the engine
//! tick runs meanwhile (spec 043-A group sync probes the same member). A single slot let
//! the later probe overwrite the earlier one's nonce, which then failed with
//! `PROBE_FAILED: probe channel closed without payload`. Each nonce has its own slot here.
//!
//! Spec 058 (C20): a probe still running when its document is replaced never answers. The
//! caller used to wait for its whole timeout (2-10 s) with every other command queued
//! behind; now the replacement is noted and the probe ends after [`REPLACED_GRACE`].
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// A probe sent just before the new document committed may have run in it instead: its
/// answer is still taken during this time.
pub const REPLACED_GRACE: Duration = Duration::from_millis(250);

/// State of one waiting probe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbePoll {
    /// Registered, no payload yet.
    Waiting,
    /// The payload arrived; the slot is released.
    Ready(String),
    /// The document it ran in was replaced and it did not answer: the slot is released.
    Replaced,
    /// Not registered (never opened, abandoned or every probe was closed).
    Gone,
}

#[derive(Debug)]
struct Slot {
    /// CEF identifier of the frame it runs in.
    frame: String,
    payload: Option<String>,
    replaced_at: Option<Instant>,
}

#[derive(Debug, Default)]
pub struct ProbeChannel {
    pending: HashMap<String, Slot>,
}

impl ProbeChannel {
    /// Registers a probe that is about to run in `frame`.
    pub fn open(&mut self, nonce: &str, frame: &str) {
        self.pending.insert(
            nonce.to_owned(),
            Slot {
                frame: frame.to_owned(),
                payload: None,
                replaced_at: None,
            },
        );
    }

    /// A new document committed in `frame`; `None` = in the main frame, which replaces
    /// every document of the page.
    pub fn document_replaced(&mut self, frame: Option<&str>, now: Instant) {
        for slot in self.pending.values_mut() {
            if frame.is_none_or(|frame| frame == slot.frame) {
                slot.replaced_at.get_or_insert(now);
            }
        }
    }

    /// A probe message arrived. True when a waiting probe owns the nonce (the message is
    /// consumed); a late reply of an abandoned probe, or a foreign one, is not.
    pub fn deliver(&mut self, nonce: &str, payload: &str) -> bool {
        match self.pending.get_mut(nonce) {
            Some(slot) if slot.payload.is_none() => {
                slot.payload = Some(payload.to_owned());
                true
            }
            _ => false,
        }
    }

    /// The caller's own probe: its payload (releasing the slot) or whether it still waits.
    pub fn poll(&mut self, nonce: &str, now: Instant) -> ProbePoll {
        let Some(slot) = self.pending.get_mut(nonce) else {
            return ProbePoll::Gone;
        };
        if let Some(payload) = slot.payload.take() {
            self.pending.remove(nonce);
            return ProbePoll::Ready(payload);
        }
        if slot
            .replaced_at
            .is_some_and(|at| now.duration_since(at) >= REPLACED_GRACE)
        {
            self.pending.remove(nonce);
            return ProbePoll::Replaced;
        }
        ProbePoll::Waiting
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
        channel.open("a", "main");
        assert_eq!(channel.poll("a", Instant::now()), ProbePoll::Waiting);
        assert!(channel.deliver("a", "{\"x\":1}"));
        assert_eq!(
            channel.poll("a", Instant::now()),
            ProbePoll::Ready("{\"x\":1}".into())
        );
        assert_eq!(channel.poll("a", Instant::now()), ProbePoll::Gone);
        assert_eq!(channel.pending(), 0);
    }

    #[test]
    fn a_second_probe_on_the_same_space_does_not_steal_the_first_one() {
        // The window bug: a side-lane `scrollBy` waits, the group sync probes the same
        // space meanwhile and completes first.
        let mut channel = ProbeChannel::default();
        channel.open("command", "main");
        channel.open("sync", "main");
        assert!(channel.deliver("sync", "{\"top\":0}"));
        assert_eq!(
            channel.poll("sync", Instant::now()),
            ProbePoll::Ready("{\"top\":0}".into())
        );
        assert_eq!(channel.poll("command", Instant::now()), ProbePoll::Waiting);
        assert!(channel.deliver("command", "{\"ok\":true}"));
        assert_eq!(
            channel.poll("command", Instant::now()),
            ProbePoll::Ready("{\"ok\":true}".into())
        );
    }

    #[test]
    fn replies_in_any_order_reach_their_owner() {
        let mut channel = ProbeChannel::default();
        channel.open("a", "main");
        channel.open("b", "main");
        assert!(channel.deliver("a", "A"));
        assert!(channel.deliver("b", "B"));
        assert_eq!(
            channel.poll("b", Instant::now()),
            ProbePoll::Ready("B".into())
        );
        assert_eq!(
            channel.poll("a", Instant::now()),
            ProbePoll::Ready("A".into())
        );
    }

    #[test]
    fn late_foreign_and_duplicate_replies_are_not_consumed() {
        let mut channel = ProbeChannel::default();
        assert!(!channel.deliver("unknown", "x"));
        channel.open("a", "main");
        channel.abandon("a");
        assert!(!channel.deliver("a", "late"));
        assert_eq!(channel.poll("a", Instant::now()), ProbePoll::Gone);
        channel.open("b", "main");
        assert!(channel.deliver("b", "first"));
        assert!(!channel.deliver("b", "second"));
        assert_eq!(
            channel.poll("b", Instant::now()),
            ProbePoll::Ready("first".into())
        );
    }

    #[test]
    fn closing_ends_every_waiting_probe() {
        let mut channel = ProbeChannel::default();
        channel.open("a", "main");
        channel.open("b", "main");
        channel.close_all();
        assert_eq!(channel.poll("a", Instant::now()), ProbePoll::Gone);
        assert_eq!(channel.poll("b", Instant::now()), ProbePoll::Gone);
        assert_eq!(channel.pending(), 0);
    }

    #[test]
    fn c20_a_probe_ends_soon_after_its_document_is_replaced() {
        let mut channel = ProbeChannel::default();
        let start = Instant::now();
        channel.open("a", "main");
        channel.document_replaced(None, start);
        // A second commit does not start the grace again.
        channel.document_replaced(None, start + REPLACED_GRACE / 2);
        assert_eq!(channel.poll("a", start), ProbePoll::Waiting);
        assert_eq!(
            channel.poll("a", start + REPLACED_GRACE),
            ProbePoll::Replaced
        );
        assert_eq!(channel.pending(), 0);
        assert_eq!(channel.poll("a", start + REPLACED_GRACE), ProbePoll::Gone);
    }

    #[test]
    fn c20_a_probe_the_new_document_answered_keeps_its_payload() {
        let mut channel = ProbeChannel::default();
        let start = Instant::now();
        channel.open("a", "main");
        channel.document_replaced(None, start);
        assert!(channel.deliver("a", "{}"));
        assert_eq!(
            channel.poll("a", start + REPLACED_GRACE * 4),
            ProbePoll::Ready("{}".into())
        );
    }

    #[test]
    fn c20_a_frame_replaces_only_its_own_probes_and_never_later_ones() {
        let mut channel = ProbeChannel::default();
        let start = Instant::now();
        let later = start + REPLACED_GRACE * 2;
        channel.open("top", "main");
        channel.open("ad", "f1");
        channel.document_replaced(Some("f1"), start);
        channel.open("next", "f1");
        assert_eq!(channel.poll("ad", later), ProbePoll::Replaced);
        assert_eq!(channel.poll("top", later), ProbePoll::Waiting);
        assert_eq!(channel.poll("next", later), ProbePoll::Waiting);
    }
}
