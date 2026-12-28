//! Spec 059 (A02, A04): `capabilities.update`, what this process knows of a newer Nautaz.
//! Clients and agents read it; nothing here or in the protocol can approve or install it.

use serde_json::{Value, json};
use std::sync::RwLock;

/// `(this version, the newest one)`.
static FOUND: RwLock<Option<(String, String)>> = RwLock::new(None);

/// What the last check found; `None`: nothing newer.
pub fn set(found: Option<(String, String)>) {
    if let Ok(mut current) = FOUND.write() {
        *current = found;
    }
}

pub fn capability() -> Value {
    let found = FOUND.read().ok().and_then(|found| found.clone());
    match found {
        None => json!({"available": false}),
        Some((current, latest)) => json!({
            "available": true,
            "current": current,
            "latest": latest,
            // For the person: no protocol command installs it.
            "approval": "person",
            "command": "nautaz update install",
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a04_clients_learn_of_a_new_version_and_who_approves_it() {
        assert_eq!(capability(), json!({"available": false}));
        set(Some(("0.11.0".into(), "0.12.0".into())));
        let known = capability();
        assert_eq!(known["latest"], "0.12.0");
        assert_eq!(known["approval"], "person");
        set(None);
        assert_eq!(capability()["available"], false);
    }
}
