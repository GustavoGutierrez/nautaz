//! Spec 042 C02: `<config>/connections.json`, the entries Nautaz wrote, per client, scope
//! and target. Reverting only removes an entry that still matches its record.

use serde_json::{Value, json};

pub const LEDGER_FILE: &str = "connections.json";

/// One record: what Nautaz wrote, where and when (ms since the epoch).
#[derive(Debug, Clone, PartialEq)]
pub struct Record {
    pub client: String,
    pub scope: String,
    pub target: String,
    pub entry: Value,
    pub written_at: u64,
}

/// The ledger document; unknown or malformed records are dropped on load.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Ledger {
    pub records: Vec<Record>,
}

impl Ledger {
    pub fn parse(text: &str) -> Self {
        let Ok(value) = serde_json::from_str::<Value>(text) else {
            return Self::default();
        };
        let records = value
            .get("connections")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|item| {
                Some(Record {
                    client: item.get("client")?.as_str()?.to_string(),
                    scope: item.get("scope")?.as_str()?.to_string(),
                    target: item.get("target")?.as_str()?.to_string(),
                    entry: item.get("entry").filter(|entry| entry.is_object())?.clone(),
                    written_at: item.get("writtenAt")?.as_u64()?,
                })
            })
            .collect();
        Self { records }
    }

    pub fn to_json(&self) -> Value {
        let connections: Vec<Value> = self
            .records
            .iter()
            .map(|record| {
                json!({
                    "client": record.client,
                    "scope": record.scope,
                    "target": record.target,
                    "entry": record.entry,
                    "writtenAt": record.written_at,
                })
            })
            .collect();
        json!({"version": 1, "connections": connections})
    }

    fn position(&self, client: &str, scope: &str, target: &str) -> Option<usize> {
        self.records.iter().position(|record| {
            record.client == client && record.scope == scope && record.target == target
        })
    }

    pub fn find(&self, client: &str, scope: &str, target: &str) -> Option<&Record> {
        self.position(client, scope, target)
            .map(|index| &self.records[index])
    }

    /// Replace (or add) the record for this client, scope and target.
    pub fn record(&mut self, record: Record) {
        match self.position(&record.client, &record.scope, &record.target) {
            Some(index) => self.records[index] = record,
            None => self.records.push(record),
        }
    }

    /// Drop the record for this client, scope and target.
    pub fn forget(&mut self, client: &str, scope: &str, target: &str) {
        if let Some(index) = self.position(client, scope, target) {
            self.records.remove(index);
        }
    }

    /// Latest write by Nautaz for `client` among `targets` (to judge "agent connected").
    pub fn last_write(&self, client: &str, targets: &[&str]) -> Option<u64> {
        self.records
            .iter()
            .filter(|record| record.client == client && targets.contains(&record.target.as_str()))
            .map(|record| record.written_at)
            .max()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(client: &str, scope: &str, target: &str, at: u64) -> Record {
        Record {
            client: client.into(),
            scope: scope.into(),
            target: target.into(),
            entry: json!({"command": format!("/bin/{client}"), "args": ["mcp"]}),
            written_at: at,
        }
    }

    #[test]
    fn s042_c02_ledger_matches_client_scope_and_target() {
        let mut ledger = Ledger::default();
        ledger.record(record("cursor", "user", "/h/.cursor/mcp.json", 1));
        ledger.record(record("cursor", "project", "/p/.cursor/mcp.json", 2));
        assert_eq!(
            ledger
                .find("cursor", "user", "/h/.cursor/mcp.json")
                .unwrap()
                .written_at,
            1
        );
        assert!(
            ledger
                .find("cursor", "user", "/p/.cursor/mcp.json")
                .is_none()
        );
        assert!(
            ledger
                .find("codex", "user", "/h/.cursor/mcp.json")
                .is_none()
        );
        // Recording again replaces, never duplicates.
        ledger.record(record("cursor", "user", "/h/.cursor/mcp.json", 5));
        assert_eq!(ledger.records.len(), 2);
        assert_eq!(
            ledger
                .find("cursor", "user", "/h/.cursor/mcp.json")
                .unwrap()
                .written_at,
            5
        );
        assert_eq!(
            ledger.last_write("cursor", &["/h/.cursor/mcp.json", "/p/.cursor/mcp.json"]),
            Some(5)
        );
        assert_eq!(
            ledger.last_write("cursor", &["/p/.cursor/mcp.json"]),
            Some(2)
        );
        assert_eq!(ledger.last_write("codex", &["/p/.cursor/mcp.json"]), None);
        ledger.forget("cursor", "user", "/h/.cursor/mcp.json");
        assert!(
            ledger
                .find("cursor", "user", "/h/.cursor/mcp.json")
                .is_none()
        );
        assert_eq!(ledger.records.len(), 1);
    }

    #[test]
    fn s042_c02_ledger_round_trips_and_drops_garbage() {
        let mut ledger = Ledger::default();
        ledger.record(record("codex", "user", "codex:user", 7));
        let text = ledger.to_json().to_string();
        assert_eq!(Ledger::parse(&text), ledger);
        assert_eq!(ledger.to_json()["version"], 1);
        let mixed = r#"{"version":1,"connections":[{"client":"x"},7,{"client":"a","scope":"user","target":"t","entry":{"command":"c"},"writtenAt":3}]}"#;
        let parsed = Ledger::parse(mixed);
        assert_eq!(parsed.records.len(), 1);
        assert_eq!(parsed.records[0].client, "a");
        assert_eq!(Ledger::parse("not json"), Ledger::default());
        assert_eq!(Ledger::parse(""), Ledger::default());
    }
}
