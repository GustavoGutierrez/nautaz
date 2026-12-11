use super::*;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Instant;

#[derive(Debug)]
pub struct Request {
    pub id: String,
    /// Spec 042-B: who sends it (attribution only; see `connections`).
    pub client: Option<ClientTag>,
    pub command: Command,
}

/// `{id, client?, method, params?}`. Spec 053 (N03): `params.spaceName` becomes the
/// reference `params.space = "@name"`, resolved to the id by the host.
impl<'de> Deserialize<'de> for Request {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        let mut map = serde_json::Map::<String, Value>::deserialize(deserializer)?;
        let id = match map.remove("id") {
            Some(Value::String(id)) => id,
            Some(_) => return Err(D::Error::custom("id must be a string")),
            None => return Err(D::Error::missing_field("id")),
        };
        let client = match map.remove("client") {
            None | Some(Value::Null) => None,
            Some(value) => Some(serde_json::from_value(value).map_err(D::Error::custom)?),
        };
        if let Some(key) = map
            .keys()
            .find(|k| !matches!(k.as_str(), "method" | "params"))
        {
            return Err(D::Error::unknown_field(
                key,
                &["id", "client", "method", "params"],
            ));
        }
        if let Some(Value::Object(params)) = map.get_mut("params") {
            rewrite_space_name(params).map_err(D::Error::custom)?;
        }
        let command = serde_json::from_value(Value::Object(map)).map_err(D::Error::custom)?;
        Ok(Self {
            id,
            client,
            command,
        })
    }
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
