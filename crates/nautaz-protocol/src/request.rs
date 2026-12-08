use super::*;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Instant;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub id: String,
    /// Spec 042-B: who sends it (attribution only; see `connections`).
    #[serde(default)]
    pub client: Option<ClientTag>,
    #[serde(flatten)]
    pub command: Command,
}
#[derive(Debug, Serialize)]
pub struct Response {
    pub id: String,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<Value>,
    pub duration_ms: f64,
}
pub fn respond(
    id: String,
    start: Instant,
    result: Result<Value, impl Into<CommandError>>,
) -> Response {
    let duration_ms = start.elapsed().as_secs_f64() * 1000.;
    match result {
        Ok(v) => Response {
            id,
            ok: true,
            result: Some(v),
            error: None,
            duration_ms,
        },
        Err(e) => {
            let e: CommandError = e.into();
            Response {
                id,
                ok: false,
                result: None,
                error: Some({
                    let mut error = json!({"code":e.code,"message":e.message});
                    if let Some(details) = e.details {
                        if let Some(details) = details.as_object() {
                            for (key, value) in details {
                                error[key] = value.clone();
                            }
                        } else {
                            error["details"] = details;
                        }
                    }
                    error
                }),
                duration_ms,
            }
        }
    }
}
