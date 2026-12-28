//! Spec 058 (C6): pauses and revocations that outlive the process.
//!
//! What the person stopped is saved per **agent** (`mcp/claude-code`; `id/<connection>` for
//! a client that gives no name), because an agent started again has a new connection id. A
//! stop read back at startup therefore holds every connection of that agent until the
//! person resumes it, a revocation included. When the saved stops cannot be read nobody
//! knows who was stopped: every identified client is held ([`SavedStops::hold`]) until the
//! person resumes it.
//!
//! As in spec 042-B, the name is what the client says of itself: this stops an agent that
//! says who it is, not a program that lies about it or that can run `nautaz cli`.

use super::*;

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Agents remembered (the oldest pause goes first, then the oldest revocation).
pub const MAX_SAVED_STOPS: usize = 64;
/// Agents the person resumed while everything was held; beyond it they stay held.
pub const MAX_RESUMED_AGENTS: usize = 256;

/// The agent behind a connection.
pub fn agent_key(via: Via, label: &str, id: &str) -> String {
    if label == LABEL_LOCAL {
        format!("id/{id}")
    } else {
        format!("{}/{label}", via.as_str())
    }
}

/// One stopped agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentStop {
    /// The connection it had: `nautaz mcp` keeps its id while Nautaz restarts.
    pub id: String,
    pub via: Via,
    pub client: String,
    /// `paused` or `revoked`.
    pub state: ConnectionState,
    pub changed_at: u64,
}

impl AgentStop {
    pub fn key(&self) -> String {
        agent_key(self.via, &self.client, &self.id)
    }
}

/// Every stopped agent.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedStops {
    #[serde(default)]
    pub stops: Vec<AgentStop>,
    /// The saved stops were lost: every agent is held except these, already resumed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hold_all_except: Option<BTreeSet<String>>,
}

impl SavedStops {
    /// Nobody is known, so everybody is held.
    pub fn hold() -> Self {
        Self {
            stops: Vec::new(),
            hold_all_except: Some(BTreeSet::new()),
        }
    }

    /// Records the state of the agent `key`: stopped, or resumed (`None`). Returns the
    /// agents that no longer fit.
    pub fn apply(&mut self, key: &str, stop: Option<AgentStop>) -> Vec<AgentStop> {
        self.stops.retain(|saved| saved.key() != key);
        match stop {
            Some(stop) => self.stops.push(stop),
            None => {
                if let Some(resumed) = &mut self.hold_all_except
                    && resumed.len() < MAX_RESUMED_AGENTS
                {
                    resumed.insert(key.to_owned());
                }
            }
        }
        let mut dropped = Vec::new();
        while self.stops.len() > MAX_SAVED_STOPS {
            let oldest = (0..self.stops.len())
                .min_by_key(|&i| {
                    let stop = &self.stops[i];
                    (stop.state == ConnectionState::Revoked, stop.changed_at)
                })
                .unwrap_or(0);
            dropped.push(self.stops.remove(oldest));
        }
        dropped
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    fn client(id: &str, name: Option<&str>) -> Client {
        Client {
            id: id.into(),
            via: Via::Mcp,
            name: name.map(str::to_owned),
            version: None,
        }
    }

    fn stop(id: &str, client: &str, state: ConnectionState) -> AgentStop {
        AgentStop {
            id: id.into(),
            via: Via::Mcp,
            client: client.into(),
            state,
            changed_at: 5,
        }
    }

    fn navigate() -> Command {
        serde_json::from_value(
            json!({"method":"navigate","params":{"space":"s1","url":"https://a.test/"}}),
        )
        .unwrap()
    }

    fn status() -> Command {
        serde_json::from_value(json!({"method":"status","params":{"space":"s1"}})).unwrap()
    }

    fn code(
        registry: &mut ConnectionRegistry,
        client: &Client,
        command: &Command,
    ) -> Option<String> {
        registry
            .admit(client, command, 10)
            .err()
            .map(|error| error.code.to_string())
    }

    /// A registry whose changes are written to the returned copy, as the host's file.
    fn saving(saved: SavedStops) -> (ConnectionRegistry, Arc<Mutex<SavedStops>>) {
        let file = Arc::new(Mutex::new(saved.clone()));
        let mut registry = ConnectionRegistry::default();
        let copy = file.clone();
        registry.restore(
            saved,
            StopSaver::new(move |key, stop| {
                copy.lock().unwrap().apply(key, stop);
                Ok(())
            }),
        );
        (registry, file)
    }

    #[test]
    fn c6_a_paused_agent_stays_paused_after_a_restart_until_it_is_resumed() {
        let agent = client("mcp-1", Some("claude-code"));
        let (mut registry, file) = saving(SavedStops::default());
        assert_eq!(code(&mut registry, &agent, &navigate()), None);
        let reply = registry.set_state("mcp-1", "pause", 5).unwrap();
        assert_eq!(reply["saved"], true);

        // Restart: listed before it connects; its living MCP process keeps its id.
        let (mut registry, file) = saving(file.lock().unwrap().clone());
        assert_eq!(registry.state("mcp-1"), Some(ConnectionState::Paused));
        assert_eq!(
            code(&mut registry, &agent, &navigate()).as_deref(),
            Some("CONNECTION_PAUSED")
        );
        assert_eq!(code(&mut registry, &agent, &status()), None);
        // The agent was started again too: same agent, new session.
        let again = client("mcp-2", Some("claude-code"));
        assert_eq!(
            code(&mut registry, &again, &navigate()).as_deref(),
            Some("CONNECTION_PAUSED")
        );
        let other = client("mcp-3", Some("cursor"));
        assert_eq!(code(&mut registry, &other, &navigate()), None);

        // Resuming one session resumes the agent, for good.
        registry.set_state("mcp-2", "resume", 20).unwrap();
        for agent in [&agent, &again, &client("mcp-4", Some("claude-code"))] {
            assert_eq!(code(&mut registry, agent, &navigate()), None);
        }
        assert_eq!(*file.lock().unwrap(), SavedStops::default());
    }

    #[test]
    fn c6_a_revocation_from_an_earlier_run_holds_new_sessions_and_can_be_resumed() {
        let saved = SavedStops {
            stops: vec![stop("mcp-1", "codex", ConnectionState::Revoked)],
            hold_all_except: None,
        };
        let (mut registry, file) = saving(saved);
        let again = client("mcp-9", Some("codex"));
        assert_eq!(
            code(&mut registry, &again, &status()).as_deref(),
            Some("CONNECTION_REVOKED")
        );
        assert_eq!(registry.get("mcp-9").unwrap().to_json()["earlierRun"], true);
        registry.set_state("mcp-1", "resume", 20).unwrap();
        assert_eq!(code(&mut registry, &again, &navigate()), None);
        assert!(file.lock().unwrap().stops.is_empty());
        // Revoked in this run: as always, final for the session and only for it.
        registry.set_state("mcp-9", "revoke", 21).unwrap();
        assert!(registry.set_state("mcp-9", "resume", 22).is_err());
        assert_eq!(
            code(&mut registry, &client("mcp-10", Some("codex")), &navigate()),
            None
        );
        assert_eq!(file.lock().unwrap().stops.len(), 1);
    }

    #[test]
    fn c6_a_name_given_after_the_first_request_does_not_escape_the_stop() {
        let saved = SavedStops {
            stops: vec![stop("mcp-1", "codex", ConnectionState::Paused)],
            hold_all_except: None,
        };
        let (mut registry, _) = saving(saved);
        assert_eq!(
            code(&mut registry, &client("mcp-2", None), &navigate()),
            None
        );
        assert_eq!(
            code(&mut registry, &client("mcp-2", Some("codex")), &navigate()).as_deref(),
            Some("CONNECTION_PAUSED")
        );
    }

    #[test]
    fn c6_resuming_also_forgets_a_stop_from_before_the_client_said_its_name() {
        let (mut registry, file) = saving(SavedStops::default());
        assert_eq!(
            code(&mut registry, &client("mcp-2", None), &navigate()),
            None
        );
        registry.set_state("mcp-2", "pause", 5).unwrap();
        assert!(code(&mut registry, &client("mcp-2", Some("codex")), &navigate()).is_some());
        registry.set_state("mcp-2", "resume", 6).unwrap();
        assert!(file.lock().unwrap().stops.is_empty());
    }

    #[test]
    fn c6_a_client_without_a_name_is_stopped_by_its_id_only() {
        let (mut registry, file) = saving(SavedStops::default());
        assert_eq!(
            code(&mut registry, &client("cli-a", None), &navigate()),
            None
        );
        registry.set_state("cli-a", "pause", 5).unwrap();
        let (mut registry, _) = saving(file.lock().unwrap().clone());
        assert!(code(&mut registry, &client("cli-a", None), &navigate()).is_some());
        assert_eq!(
            code(&mut registry, &client("cli-b", None), &navigate()),
            None
        );
    }

    #[test]
    fn c6_resuming_one_session_keeps_the_stop_of_another_of_the_same_agent() {
        let (mut registry, file) = saving(SavedStops::default());
        for id in ["mcp-1", "mcp-2"] {
            assert_eq!(
                code(&mut registry, &client(id, Some("claude-code")), &navigate()),
                None
            );
            registry.set_state(id, "pause", 5).unwrap();
        }
        registry.set_state("mcp-1", "resume", 6).unwrap();
        let saved = file.lock().unwrap().clone();
        assert_eq!(saved.stops.len(), 1);
        assert_eq!(saved.stops[0].id, "mcp-2");
    }

    #[test]
    fn c6_lost_stops_hold_every_agent_until_each_one_is_resumed() {
        let (mut registry, file) = saving(SavedStops::hold());
        let (a, b) = (
            client("mcp-1", Some("claude-code")),
            client("mcp-2", Some("codex")),
        );
        for agent in [&a, &b] {
            assert_eq!(
                code(&mut registry, agent, &navigate()).as_deref(),
                Some("CONNECTION_PAUSED")
            );
            assert_eq!(code(&mut registry, agent, &status()), None);
        }
        registry.set_state("mcp-1", "resume", 20).unwrap();
        assert_eq!(code(&mut registry, &a, &navigate()), None);
        // Still so after another restart.
        let (mut registry, _) = saving(file.lock().unwrap().clone());
        assert_eq!(code(&mut registry, &a, &navigate()), None);
        assert!(code(&mut registry, &b, &navigate()).is_some());
    }

    #[test]
    fn c6_a_stop_that_could_not_be_saved_applies_and_says_so() {
        let mut registry = ConnectionRegistry::default();
        registry.restore(
            SavedStops::default(),
            StopSaver::new(|_, _| Err("disk full".into())),
        );
        let agent = client("mcp-1", Some("codex"));
        assert_eq!(code(&mut registry, &agent, &navigate()), None);
        let reply = registry.set_state("mcp-1", "pause", 5).unwrap();
        assert_eq!(reply["state"], "paused");
        assert_eq!(reply["saved"], false);
        assert!(!registry.stops_saved());
        assert!(code(&mut registry, &agent, &navigate()).is_some());
    }

    #[test]
    fn c6_saved_stops_are_bounded_and_keep_revocations_longest() {
        let mut saved = SavedStops::default();
        saved.apply(
            "mcp/old",
            Some(AgentStop {
                changed_at: 0,
                ..stop("r", "old", ConnectionState::Revoked)
            }),
        );
        for n in 0..MAX_SAVED_STOPS {
            let next = AgentStop {
                changed_at: n as u64 + 1,
                ..stop("p", &format!("a{n}"), ConnectionState::Paused)
            };
            let dropped = saved.apply(&next.key(), Some(next.clone()));
            assert_eq!(dropped.len(), usize::from(n == MAX_SAVED_STOPS - 1));
        }
        assert_eq!(saved.stops.len(), MAX_SAVED_STOPS);
        assert!(saved.stops.iter().any(|stop| stop.client == "old"));
        assert!(!saved.stops.iter().any(|stop| stop.client == "a0"));
    }
}
