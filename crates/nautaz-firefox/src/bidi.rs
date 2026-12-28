//! WebDriver BiDi messages: what is sent, and what an answer or an event says.

use serde_json::{Value, json};

/// The isolated world of Nautaz in every document: the page cannot see it.
pub const SANDBOX: &str = "nautaz";

#[derive(Debug, PartialEq)]
pub enum Incoming {
    Reply {
        id: u64,
        result: Result<Value, String>,
    },
    Event {
        method: String,
        params: Value,
    },
}

pub fn request(id: u64, method: &str, params: Value) -> String {
    json!({"id": id, "method": method, "params": params}).to_string()
}

pub fn parse(text: &str) -> Result<Incoming, String> {
    let mut message: Value =
        serde_json::from_str(text).map_err(|error| format!("message JSON: {error}"))?;
    let id = message["id"].as_u64();
    match (message["type"].as_str(), id) {
        (Some("success"), Some(id)) => Ok(Incoming::Reply {
            id,
            result: Ok(message["result"].take()),
        }),
        (Some("error"), Some(id)) => {
            let said = message["message"].as_str().unwrap_or_default();
            let said = said.strip_prefix("Error: ").unwrap_or(said);
            let kind = message["error"].as_str().unwrap_or("unknown error");
            let error = if said.is_empty() { kind } else { said };
            Ok(Incoming::Reply {
                id,
                result: Err(error.to_owned()),
            })
        }
        (Some("event"), _) => match message["method"].as_str() {
            Some(method) => Ok(Incoming::Event {
                method: method.to_owned(),
                params: message["params"].take(),
            }),
            None => Err("an event without a name".into()),
        },
        _ => Err("a message that is neither an answer nor an event".into()),
    }
}

/// The port Firefox announces on its standard error.
pub fn port_of_line(line: &str) -> Option<u16> {
    line.strip_prefix("WebDriver BiDi listening on ws://127.0.0.1:")?
        .trim_end()
        .parse()
        .ok()
        .filter(|port| *port != 0)
}

/// The realm that evaluated a probe and the text it returned.
pub fn probe_answer(result: &Value) -> Result<(String, String), String> {
    let text = |value: &Value| value.as_str().map(str::to_owned);
    if result["type"] == "exception" {
        let said = result["exceptionDetails"]["text"].as_str();
        return Err(said.unwrap_or("the script failed").to_owned());
    }
    text(&result["realm"])
        .zip(text(&result["result"]["value"]).filter(|_| result["result"]["type"] == "string"))
        .ok_or_else(|| "the script returned no text".into())
}

/// Version and build of the browser that answered `session.new`.
pub fn identity(session: &Value) -> Result<(String, String), String> {
    let capabilities = &session["capabilities"];
    let text = |name: &str| capabilities[name].as_str().map(str::to_owned);
    if capabilities["browserName"] != "firefox" {
        return Err("the browser that answered is not Firefox".into());
    }
    text("browserVersion")
        .zip(text("moz:buildID"))
        .ok_or_else(|| "Firefox did not say its version and build".into())
}

#[cfg(test)]
#[path = "bidi_tests.rs"]
mod tests;
