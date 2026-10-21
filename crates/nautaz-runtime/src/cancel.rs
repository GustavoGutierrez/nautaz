//! Generation-based cancellation shared by the CEF engine and the socket control
//! listener. A cancel is an increment, never a sticky flag: operations capture a
//! token and only abort when the generation they captured has moved.

use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::Mutex;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CancelToken {
    pub global: u64,
    pub space: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CancelOutcome {
    pub generation: u64,
    pub space: Option<String>,
    pub global_generation: u64,
}

#[derive(Debug, Default)]
struct CancelState {
    global: u64,
    spaces: BTreeMap<String, u64>,
}

#[derive(Debug, Default)]
pub struct CancelRegistry {
    state: Mutex<CancelState>,
}

impl CancelRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn capture(&self, space: Option<&str>) -> CancelToken {
        let state = self.state.lock().unwrap();
        CancelToken {
            global: state.global,
            space: space.map(|space| *state.spaces.get(space).unwrap_or(&0)),
        }
    }

    pub fn is_cancelled(&self, space: Option<&str>, token: CancelToken) -> bool {
        let state = self.state.lock().unwrap();
        if state.global != token.global {
            return true;
        }
        match (space, token.space) {
            (Some(space), Some(generation)) => *state.spaces.get(space).unwrap_or(&0) != generation,
            (None, None) => false,
            _ => true,
        }
    }

    pub fn current_generation(&self, space: Option<&str>) -> u64 {
        let state = self.state.lock().unwrap();
        match space {
            Some(space) => *state.spaces.get(space).unwrap_or(&0),
            None => state.global,
        }
    }

    pub fn cancel(&self, space: Option<&str>) -> CancelOutcome {
        let mut state = self.state.lock().unwrap();
        match space {
            Some(space) => {
                let generation = state.spaces.entry(space.to_string()).or_insert(0);
                *generation = generation.saturating_add(1);
                CancelOutcome {
                    generation: *generation,
                    space: Some(space.to_string()),
                    global_generation: state.global,
                }
            }
            None => {
                state.global = state.global.saturating_add(1);
                CancelOutcome {
                    generation: state.global,
                    space: None,
                    global_generation: state.global,
                }
            }
        }
    }
}

/// Control-plane result for `cancel`; shared by the socket listener and the engine.
pub fn cancel_result(
    registry: &CancelRegistry,
    space: Option<String>,
    reason: Option<String>,
) -> Value {
    let outcome = registry.cancel(space.as_deref());
    let mut result = json!({
        "cancelled": true,
        "generation": outcome.generation,
        "globalGeneration": outcome.global_generation
    });
    if let Some(space) = outcome.space {
        result["space"] = json!(space);
    }
    if let Some(reason) = reason.filter(|reason| !reason.is_empty()) {
        result["reason"] = json!(reason);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f37_per_space_and_global_generations_are_isolated() {
        let registry = CancelRegistry::new();
        let space_a = registry.capture(Some("a"));
        let space_b = registry.capture(Some("b"));
        let global = registry.capture(None);
        assert!(!registry.is_cancelled(Some("a"), space_a));
        assert!(!registry.is_cancelled(Some("b"), space_b));
        assert!(!registry.is_cancelled(None, global));

        let cancelled = registry.cancel(Some("a"));
        assert_eq!(cancelled.generation, 1);
        assert_eq!(cancelled.space.as_deref(), Some("a"));
        assert!(registry.is_cancelled(Some("a"), space_a));
        assert!(!registry.is_cancelled(Some("b"), space_b));
        assert!(!registry.is_cancelled(None, global));

        let fresh_a = registry.capture(Some("a"));
        assert!(!registry.is_cancelled(Some("a"), fresh_a));

        let global_cancel = registry.cancel(None);
        assert_eq!(global_cancel.generation, 1);
        assert_eq!(global_cancel.space, None);
        assert!(registry.is_cancelled(None, global));
        assert!(registry.is_cancelled(Some("a"), fresh_a));
        assert!(registry.is_cancelled(Some("b"), space_b));

        let after = registry.capture(Some("a"));
        assert!(!registry.is_cancelled(Some("a"), after));
        assert!(!registry.is_cancelled(None, registry.capture(None)));
    }

    #[test]
    fn f37_space_cancel_does_not_cancel_other_spaces_or_global_operations() {
        let registry = CancelRegistry::new();
        let global = registry.capture(None);
        let a = registry.capture(Some("a"));
        registry.cancel(Some("a"));
        assert!(!registry.is_cancelled(None, global));
        assert!(registry.is_cancelled(Some("a"), a));
        assert_eq!(registry.cancel(Some("a")).generation, 2);
        assert_eq!(registry.cancel(None).generation, 1);
        assert_eq!(registry.cancel(Some("b")).generation, 1);
    }

    #[test]
    fn f37_cancel_generation_is_not_sticky_for_later_operations() {
        let registry = CancelRegistry::new();
        let first = registry.capture(Some("s"));
        registry.cancel(Some("s"));
        assert!(registry.is_cancelled(Some("s"), first));
        let second = registry.capture(Some("s"));
        assert!(!registry.is_cancelled(Some("s"), second));
        registry.cancel(Some("s"));
        assert!(registry.is_cancelled(Some("s"), second));
        let third = registry.capture(Some("s"));
        assert!(!registry.is_cancelled(Some("s"), third));
    }
}
