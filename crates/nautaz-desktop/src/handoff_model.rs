//! Spec 053 (H07, H08): what the window shows for a handoff, from `status.handoff` (the
//! host's board view). Pure: the strip of a space waiting for a person, the short notice
//! after it ended, the activity rows, the glow pause and when to send one system
//! notification.
//!
//! The reason is the agent's text: it is always shown after «El agente pide:» in the
//! frame's own styling, never as page content (prompt-injection risk of the spec).

use crate::agent_identity::{self, AgentKind};
use crate::handoff_i18n::{HandKey, tr_hand, tr_hand_n};
use crate::i18n::Locale;
use nautaz_protocol::Via;
use serde_json::Value;
use std::collections::BTreeSet;

/// How long the notice of an ended handoff stays (its last [`NOTICE_FADE_MS`] fade out).
pub const NOTICE_MS: u64 = 6_000;
pub const NOTICE_FADE_MS: u64 = 1_500;
/// Longest reason drawn in the strip (the agent's text is ≤ 280 characters already).
pub const STRIP_REASON_CHARS: usize = 280;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StripState {
    /// The agent waits; nobody took control yet.
    Requested,
    /// The person has control (manual control on).
    Taken,
}

/// The strip of a space waiting for a person.
#[derive(Debug, Clone, PartialEq)]
pub struct Strip {
    pub id: u64,
    pub state: StripState,
    /// The agent's text, sanitized by the host.
    pub reason: String,
    /// Who asked, as the 042-B chips read it, and its mark.
    pub who: String,
    pub kind: AgentKind,
    pub elapsed: String,
    /// «Tomar el control» is offered (requested, window handoff).
    pub can_take: bool,
    /// «Devolver al agente» is offered (window handoff).
    pub can_return: bool,
    /// `allowHeadless`: only the CLI returns it (D2); the strip says so.
    pub headless: bool,
}

/// The short notice after a handoff ended (returned, cancelled, withdrawn).
#[derive(Debug, Clone, PartialEq)]
pub struct Notice {
    pub text: String,
    /// 1 → 0 over the last [`NOTICE_FADE_MS`].
    pub alpha: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Banner {
    Strip(Strip),
    Notice(Notice),
}

fn via_of(value: &str) -> Option<Via> {
    [
        Via::Mcp,
        Via::Cli,
        Via::Socket,
        Via::Stdin,
        Via::Gherkin,
        Via::Ui,
        Via::Group,
    ]
    .into_iter()
    .find(|via| via.as_str() == value)
}

/// «12 s», «3 min 05 s», «1 h 02 min» (same in both locales).
pub fn duration_label(ms: u64) -> String {
    let s = ms / 1000;
    match s {
        0..=59 => format!("{s} s"),
        60..=3599 => format!("{} min {:02} s", s / 60, s % 60),
        _ => format!("{} h {:02} min", s / 3600, (s % 3600) / 60),
    }
}

/// Why the host withdrew a request, in words.
pub fn withdrawn_label(locale: Locale, why: Option<&str>) -> String {
    match why {
        Some(nautaz_protocol::WITHDRAWN_LEASE_ENDED) => {
            tr_hand(locale, HandKey::WhyLeaseEnded).to_owned()
        }
        Some(nautaz_protocol::WITHDRAWN_SPACE_CLOSED) => {
            tr_hand(locale, HandKey::WhySpaceClosed).to_owned()
        }
        Some(other) => other.to_owned(),
        None => String::new(),
    }
}

/// The reason as the strip draws it: one line, bounded.
pub fn strip_reason(reason: &str) -> String {
    let flat: String = reason
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    flat.chars().take(STRIP_REASON_CHARS).collect()
}

/// The banner of a space from its `status.handoff` (`null` = none).
pub fn banner(locale: Locale, view: &Value, now_ms: u64) -> Option<Banner> {
    let state = view["state"].as_str()?;
    match state {
        "requested" | "taken" => {
            let headless = view["allowHeadless"].as_bool().unwrap_or(false);
            let client = view["requestedBy"]["client"].as_str().unwrap_or("local");
            let via = view["requestedBy"]["via"].as_str().and_then(via_of);
            let taken = state == "taken";
            let elapsed = view["elapsedMs"]
                .as_u64()
                .or_else(|| {
                    view["requestedAt"]
                        .as_u64()
                        .map(|at| now_ms.saturating_sub(at))
                })
                .unwrap_or(0);
            Some(Banner::Strip(Strip {
                id: view["id"].as_u64().unwrap_or(0),
                state: if taken {
                    StripState::Taken
                } else {
                    StripState::Requested
                },
                reason: strip_reason(view["reason"].as_str().unwrap_or("")),
                who: agent_identity::agent_name(locale, client),
                kind: agent_identity::agent_kind(client, via),
                elapsed: duration_label(elapsed),
                can_take: !taken && !headless,
                can_return: !headless,
                headless,
            }))
        }
        "returned" | "cancelled" | "withdrawn" => {
            let ended = view["endedAt"].as_u64()?;
            let age = now_ms.saturating_sub(ended);
            if age >= NOTICE_MS {
                return None;
            }
            let fade_from = NOTICE_MS - NOTICE_FADE_MS;
            let alpha = if age <= fade_from {
                1.0
            } else {
                1.0 - (age - fade_from) as f32 / NOTICE_FADE_MS as f32
            };
            let text = match state {
                "returned" => tr_hand(locale, HandKey::NoticeReturned).to_owned(),
                "cancelled" => tr_hand(locale, HandKey::NoticeCancelled).to_owned(),
                _ => tr_hand_n(
                    locale,
                    HandKey::NoticeWithdrawn,
                    withdrawn_label(locale, view["withdrawnReason"].as_str()),
                ),
            };
            Some(Banner::Notice(Notice { text, alpha }))
        }
        _ => None,
    }
}

/// Spec 054: the person holds the space: the agent glow stays off (it fades out).
pub fn glow_paused(view: &Value) -> bool {
    view["state"].as_str() == Some("taken")
}

/// The activity row of a handoff transition: summary and detail (who · reason · how long).
pub fn activity_row(
    locale: Locale,
    state: &str,
    reason: &str,
    client: &str,
    duration_ms: Option<u64>,
    withdrawn_reason: Option<&str>,
) -> (String, String) {
    let key = match state {
        "requested" => HandKey::RowRequested,
        "taken" => HandKey::RowTaken,
        "returned" => HandKey::RowReturned,
        "cancelled" => HandKey::RowCancelled,
        _ => HandKey::RowWithdrawn,
    };
    let mut parts = vec![
        agent_identity::agent_name(locale, client),
        format!("«{}»", strip_reason(reason)),
    ];
    if let Some(ms) = duration_ms {
        parts.push(tr_hand_n(locale, HandKey::RowDuration, duration_label(ms)));
    }
    if state == "withdrawn" {
        let why = withdrawn_label(locale, withdrawn_reason);
        if !why.is_empty() {
            parts.push(why);
        }
    }
    (tr_hand(locale, key).to_owned(), parts.join(" · "))
}

/// H08: the system notification of a new request (summary, body).
pub fn notification(locale: Locale, space: &str, reason: &str) -> (String, String) {
    (
        tr_hand(locale, HandKey::NotifySummary).to_owned(),
        tr_hand_n(
            locale,
            HandKey::NotifyBody,
            format!("{space}: {}", strip_reason(reason)),
        ),
    )
}

/// H08: one notification per request, only when it arrives while the window has no focus
/// and the person has not turned notifications off. A request seen while focused (or with
/// notifications off) is never notified later.
#[derive(Debug, Default)]
pub struct Notifier {
    seen: BTreeSet<u64>,
}

impl Notifier {
    /// The requests (space, id) to notify now, from the requests pending this frame.
    pub fn arrivals(
        &mut self,
        requested: &[(String, u64)],
        focused: bool,
        enabled: bool,
    ) -> Vec<(String, u64)> {
        let mut out = Vec::new();
        for (space, id) in requested {
            if self.seen.insert(*id) && enabled && !focused {
                out.push((space.clone(), *id));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn requested() -> Value {
        json!({
            "id": 7,
            "state": "requested",
            "reason": "Resuelve el CAPTCHA\ny pulsa «Devolver al agente»",
            "requestedBy": {"client": "claude-code", "via": "mcp"},
            "requestedAt": 1_000,
            "allowHeadless": false,
            "elapsedMs": 65_000,
            "returnVia": ["window", "cli"],
        })
    }

    #[test]
    fn h07_a_requested_handoff_shows_the_agents_text_who_asked_and_both_buttons() {
        let Some(Banner::Strip(strip)) = banner(Locale::Es, &requested(), 66_000) else {
            panic!("strip");
        };
        assert_eq!(strip.state, StripState::Requested);
        assert_eq!(
            strip.reason,
            "Resuelve el CAPTCHA y pulsa «Devolver al agente»"
        );
        assert_eq!(strip.who, "Claude Code");
        assert_eq!(strip.kind, AgentKind::Claude);
        assert_eq!(strip.elapsed, "1 min 05 s");
        assert!(strip.can_take && strip.can_return && !strip.headless);
    }

    #[test]
    fn h07_taken_offers_only_return_and_pauses_the_glow() {
        let mut view = requested();
        view["state"] = json!("taken");
        let Some(Banner::Strip(strip)) = banner(Locale::En, &view, 0) else {
            panic!("strip");
        };
        assert_eq!(strip.state, StripState::Taken);
        assert!(!strip.can_take && strip.can_return);
        assert!(glow_paused(&view));
        assert!(!glow_paused(&requested()));
        assert!(!glow_paused(&Value::Null));
    }

    #[test]
    fn d2_a_headless_handoff_has_no_window_buttons() {
        let mut view = requested();
        view["allowHeadless"] = json!(true);
        let Some(Banner::Strip(strip)) = banner(Locale::Es, &view, 0) else {
            panic!("strip");
        };
        assert!(strip.headless && !strip.can_take && !strip.can_return);
    }

    #[test]
    fn h07_an_ended_handoff_leaves_a_notice_that_fades_then_nothing() {
        let view = json!({
            "id": 7, "state": "withdrawn", "reason": "x", "endedAt": 10_000,
            "withdrawnReason": "lease ended",
            "requestedBy": {"client": "codex-mcp-client", "via": "mcp"},
        });
        let Some(Banner::Notice(notice)) = banner(Locale::Es, &view, 11_000) else {
            panic!("notice");
        };
        assert_eq!(
            notice.text,
            "Petición retirada: terminó el lease del agente"
        );
        assert_eq!(notice.alpha, 1.0);
        let Some(Banner::Notice(fading)) = banner(Locale::Es, &view, 10_000 + 5_250) else {
            panic!("fading");
        };
        assert!((fading.alpha - 0.5).abs() < 0.01, "{}", fading.alpha);
        assert_eq!(banner(Locale::Es, &view, 10_000 + NOTICE_MS), None);
        let mut cancelled = view.clone();
        cancelled["state"] = json!("cancelled");
        let Some(Banner::Notice(notice)) = banner(Locale::En, &cancelled, 10_000) else {
            panic!("notice");
        };
        assert_eq!(notice.text, "The agent withdrew its request");
        assert_eq!(banner(Locale::Es, &Value::Null, 0), None);
    }

    #[test]
    fn durations_read_short() {
        assert_eq!(duration_label(0), "0 s");
        assert_eq!(duration_label(59_999), "59 s");
        assert_eq!(duration_label(60_000), "1 min 00 s");
        assert_eq!(duration_label(3_725_000), "1 h 02 min");
    }

    #[test]
    fn h07_activity_rows_name_the_transition_with_who_reason_and_duration() {
        let (summary, detail) = activity_row(
            Locale::Es,
            "returned",
            "Pay",
            "claude-code",
            Some(125_000),
            None,
        );
        assert_eq!(summary, "Control devuelto al agente");
        assert_eq!(detail, "Claude Code · «Pay» · duró 2 min 05 s");
        let (summary, detail) = activity_row(
            Locale::En,
            "withdrawn",
            "OTP",
            "local",
            Some(1_000),
            Some("space closed"),
        );
        assert_eq!(summary, "Handoff withdrawn");
        assert!(
            detail.ends_with("lasted 1 s · the space was closed"),
            "{detail}"
        );
        assert_eq!(
            activity_row(Locale::Es, "requested", "x", "local", None, None).0,
            "Cesión pedida"
        );
    }

    #[test]
    fn h08_one_notification_per_request_only_unfocused_and_enabled() {
        let mut notifier = Notifier::default();
        let pending = vec![("s1".to_owned(), 1)];
        assert_eq!(notifier.arrivals(&pending, false, true), pending);
        // Already notified: never again.
        assert!(notifier.arrivals(&pending, false, true).is_empty());
        // Arrived while focused: not notified, nor later when focus goes away.
        let second = vec![("s2".to_owned(), 2)];
        assert!(notifier.arrivals(&second, true, true).is_empty());
        assert!(notifier.arrivals(&second, false, true).is_empty());
        // Turned off in Settings.
        assert!(
            notifier
                .arrivals(&[("s3".to_owned(), 3)], false, false)
                .is_empty()
        );
        let (summary, body) = notification(Locale::Es, "checkout-qa", "Resuelve\nel CAPTCHA");
        assert_eq!(summary, "Un agente pide tu ayuda en Nautaz");
        assert_eq!(body, "checkout-qa: Resuelve el CAPTCHA");
    }
}
