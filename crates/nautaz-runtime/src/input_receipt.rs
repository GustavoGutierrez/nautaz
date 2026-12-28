//! Spec 058 (C4): did the page get the input that was sent?
//!
//! Input and page probes reach the renderer through different channels, so "sent" says
//! nothing about "received", and a probe can run before the input it was meant to follow.
//! Every document tells the browser when a trusted pointer or key event reaches it
//! (`nautaz-cef`'s `input_receipts`); this is the decision taken on those counts. It only
//! ever waits and reports: input is never sent twice.

/// Trusted input events the documents of one space reported so far.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReceiptCounts {
    /// `pointerdown`.
    pub downs: u64,
    /// `pointerup` and `pointercancel`.
    pub ups: u64,
    /// `keyup`.
    pub keys: u64,
}

impl ReceiptCounts {
    /// One reported DOM event; false when it is not an input receipt.
    pub fn note(&mut self, event: &str) -> bool {
        match event {
            "pointerdown" => self.downs += 1,
            "pointerup" | "pointercancel" => self.ups += 1,
            "keyup" => self.keys += 1,
            _ => return false,
        }
        true
    }
}

/// What the browser knows about a click it sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delivery {
    Waiting,
    /// The page got it.
    Received,
    /// No document reported it in time.
    Unconfirmed,
}

/// How long a click may take to reach the page (a busy main thread delays it), like the
/// probe that resolved its target.
pub const RECEIPT_TIMEOUT_MS: u64 = 2_000;
/// The press arrived but its release did not: scrollbars, context menus and drags keep it.
pub const RELEASE_GRACE_MS: u64 = 250;
/// Longest wait for the last key event before the focus is read.
pub const KEY_SETTLE_MS: u64 = 500;

/// One click sequence on its way to the page.
#[derive(Debug, Clone)]
pub struct ClickReceipt {
    before: ReceiptCounts,
    clicks: u64,
    pressed_at: Option<u64>,
}

impl ClickReceipt {
    /// `before` = the counts read just before sending `clicks` press/release pairs.
    pub fn new(before: ReceiptCounts, clicks: u32) -> Self {
        Self {
            before,
            clicks: u64::from(clicks.max(1)),
            pressed_at: None,
        }
    }

    /// `blocked` = the page cannot answer any more (a dialog opened, the space closed, its
    /// document was replaced).
    pub fn observe(&mut self, now: ReceiptCounts, elapsed_ms: u64, blocked: bool) -> Delivery {
        let downs = now.downs.saturating_sub(self.before.downs);
        let ups = now.ups.saturating_sub(self.before.ups);
        if ups >= self.clicks {
            return Delivery::Received;
        }
        if blocked {
            return if downs > 0 {
                Delivery::Received
            } else {
                Delivery::Unconfirmed
            };
        }
        if downs >= self.clicks {
            let pressed_at = *self.pressed_at.get_or_insert(elapsed_ms);
            if elapsed_ms.saturating_sub(pressed_at) >= RELEASE_GRACE_MS {
                return Delivery::Received;
            }
        }
        if elapsed_ms >= RECEIPT_TIMEOUT_MS {
            Delivery::Unconfirmed
        } else {
            Delivery::Waiting
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counts(downs: u64, ups: u64) -> ReceiptCounts {
        ReceiptCounts {
            downs,
            ups,
            keys: 0,
        }
    }

    #[test]
    fn c4_a_click_no_document_reported_is_never_received() {
        // Earlier input of the same space does not count for this click.
        let mut click = ClickReceipt::new(counts(4, 4), 1);
        assert_eq!(click.observe(counts(4, 4), 0, false), Delivery::Waiting);
        assert_eq!(
            click.observe(counts(4, 4), RECEIPT_TIMEOUT_MS - 1, false),
            Delivery::Waiting
        );
        assert_eq!(
            click.observe(counts(4, 4), RECEIPT_TIMEOUT_MS, false),
            Delivery::Unconfirmed
        );
    }

    #[test]
    fn c4_a_click_is_received_when_its_release_reached_the_page() {
        let mut click = ClickReceipt::new(counts(4, 4), 1);
        assert_eq!(click.observe(counts(5, 4), 3, false), Delivery::Waiting);
        assert_eq!(click.observe(counts(5, 5), 4, false), Delivery::Received);
    }

    #[test]
    fn c4_every_pair_of_a_multiple_click_counts() {
        let mut click = ClickReceipt::new(counts(0, 0), 2);
        assert_eq!(click.observe(counts(1, 1), 1, false), Delivery::Waiting);
        assert_eq!(click.observe(counts(2, 2), 2, false), Delivery::Received);
        // Half of a double click is not a double click.
        let mut half = ClickReceipt::new(counts(0, 0), 2);
        assert_eq!(
            half.observe(counts(1, 1), RECEIPT_TIMEOUT_MS, false),
            Delivery::Unconfirmed
        );
    }

    #[test]
    fn c4_a_press_whose_release_the_browser_keeps_is_received_after_a_short_grace() {
        let mut click = ClickReceipt::new(counts(0, 0), 1);
        assert_eq!(click.observe(counts(1, 0), 10, false), Delivery::Waiting);
        assert_eq!(
            click.observe(counts(1, 0), 9 + RELEASE_GRACE_MS, false),
            Delivery::Waiting
        );
        assert_eq!(
            click.observe(counts(1, 0), 10 + RELEASE_GRACE_MS, false),
            Delivery::Received
        );
    }

    #[test]
    fn c4_a_page_that_stops_answering_confirms_only_what_it_already_got() {
        // `onmousedown = () => alert()`: the press arrived, the release waits for the dialog.
        let mut pressed = ClickReceipt::new(counts(0, 0), 1);
        assert_eq!(pressed.observe(counts(1, 0), 5, true), Delivery::Received);
        // An unrelated dialog opened first: nobody can say the click arrived.
        let mut nothing = ClickReceipt::new(counts(0, 0), 1);
        assert_eq!(
            nothing.observe(counts(0, 0), 5, true),
            Delivery::Unconfirmed
        );
    }

    #[test]
    fn c4_only_input_events_are_receipts() {
        let mut seen = ReceiptCounts::default();
        for event in ["pointerdown", "pointerup", "pointercancel", "keyup"] {
            assert!(seen.note(event), "{event}");
        }
        assert!(!seen.note("click"));
        assert!(!seen.note(""));
        assert_eq!(
            seen,
            ReceiptCounts {
                downs: 1,
                ups: 2,
                keys: 1
            }
        );
    }
}
