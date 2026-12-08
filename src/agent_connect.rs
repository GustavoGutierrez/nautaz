//! Spec 042-A: the window's «Conectar mi agente» runs `nautaz connect` and `nautaz doctor`
//! as a library. `nautaz-desktop` only knows the port (`connect_port::AgentConnect`); this
//! composition root implements it with `nautaz-interfaces`, bound to the window's socket,
//! so the assistant writes exactly what the CLI writes (same plans, fingerprints, ledger
//! and JSON bodies) and no config-editing logic is duplicated.

use nautaz_desktop::connect_port::{AgentConnect, ConnectMode, ConnectRequest};
use nautaz_interfaces::connect::adapters::{Client, Scope};
use nautaz_interfaces::connect::command::{self, ConnectCommand, Mode};
use nautaz_interfaces::doctor::{self, DoctorOptions};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub struct InterfacesConnect {
    /// The endpoint the window serves (also what the `nautaz` entry points to).
    pub socket: PathBuf,
}

fn invalid(message: &str) -> Value {
    json!({"ok": false, "error": {"code": "INVALID_ARGUMENT", "message": message, "action": ""}})
}

impl AgentConnect for InterfacesConnect {
    fn list(&self, project: Option<&Path>) -> Value {
        command::execute(&self.socket, project, &ConnectCommand::List)
    }

    fn connect(&self, request: &ConnectRequest) -> Value {
        let Some(client) = Client::parse(&request.client) else {
            return invalid("unknown client");
        };
        let Some(scope) = Scope::parse(&request.scope) else {
            return invalid("unknown scope");
        };
        let mode = match &request.mode {
            ConnectMode::Preview => Mode::Preview,
            ConnectMode::Apply { expect } => Mode::Apply {
                expect: expect.clone(),
            },
            ConnectMode::Revert { expect } => Mode::Revert {
                expect: expect.clone(),
            },
            ConnectMode::Manual => Mode::Manual,
        };
        command::execute(
            &self.socket,
            request.project.as_deref(),
            &ConnectCommand::Client {
                client,
                scope: Some(scope),
                mode,
            },
        )
    }

    fn doctor(&self, project: Option<&Path>, progress: &mut dyn FnMut(&str, &Value)) -> Value {
        let options = DoctorOptions {
            socket: self.socket.clone(),
            json: true,
            client: None,
            isolated: true,
            connect_timeout: None,
        };
        doctor::diagnose_with(&options, project, progress)
    }

    fn observed(&self) -> Value {
        doctor::observed_status()
    }
}
