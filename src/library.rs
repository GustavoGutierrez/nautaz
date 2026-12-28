//! Spec 057 (N07–N12): the window's «Proyectos» and «Informes» pages use `nautaz projects`
//! and `nautaz reports` as a library. `nautaz-desktop` only knows the port
//! (`library_port::Library`); this composition root implements it.

use nautaz_desktop::library_port::{Library, LibraryRequest, RunControl, Stop};
use nautaz_interfaces::project_child::{self, Stop as ChildStop};
use nautaz_interfaces::{projects, reports};
use serde_json::{Value, json};
use std::path::PathBuf;

pub struct Interfaces {
    /// The socket this window serves.
    pub socket: Option<PathBuf>,
}

fn failure(code: &str, message: impl std::fmt::Display) -> Value {
    json!({"code": code, "message": message.to_string()})
}

fn open(path: Result<PathBuf, nautaz_protocol::CommandError>) -> Value {
    projects::body(path.and_then(|path| {
        reports::open_with_system(&path)?;
        Ok(json!({"opened": path.display().to_string()}))
    }))
}

impl Library for Interfaces {
    fn call(&self, request: &LibraryRequest) -> Value {
        let args = |args: &[&str]| args.iter().map(|arg| arg.to_string()).collect::<Vec<_>>();
        match request {
            LibraryRequest::Projects => projects::call(&args(&["list"])),
            LibraryRequest::AddProject { folder } => {
                projects::call(&args(&["add", &folder.to_string_lossy()]))
            }
            LibraryRequest::CreateProject { folder, base_url } => {
                let mut list = args(&["init", &folder.to_string_lossy()]);
                list.extend(base_url.iter().map(|url| format!("--base-url={url}")));
                projects::call(&list)
            }
            LibraryRequest::RemoveProject { project } => {
                projects::call(&args(&["remove", project]))
            }
            LibraryRequest::OpenProject { project } => open(projects::folder(project)),
            LibraryRequest::Reports {
                project,
                result,
                since_ms,
            } => projects::body(Ok(reports::list_current(&reports::Filter {
                project: project.clone(),
                result: result.clone(),
                since_ms: *since_ms,
                ..Default::default()
            }))),
            LibraryRequest::ShowReport { report } => reports::call(&args(&["show", report])),
            LibraryRequest::OpenReport { report } => reports::call(&args(&["open", report])),
        }
    }

    fn run(&self, project: &str, control: &RunControl, event: &mut dyn FnMut(Value)) {
        let refused = |error: Value| json!({"event": "refused", "error": error});
        let Some(socket) = &self.socket else {
            return event(refused(failure(
                "SOCKET_CONNECT",
                "this window serves no socket to run a project on",
            )));
        };
        // The base, when this process is the engine it handed over to: it needs no engine.
        let program = nautaz_interfaces::connect::exec::base()
            .filter(|base| base.is_file())
            .map_or_else(std::env::current_exe, |base| Ok(base.to_path_buf()));
        let stop = || match control.stop() {
            Stop::No => ChildStop::No,
            Stop::Cancel => ChildStop::Cancel,
            Stop::Now => ChildStop::Now,
        };
        let done =
            program.and_then(|program| project_child::run(&program, project, socket, &stop, event));
        if let Err(e) = done {
            event(refused(failure("PROJECT_RUN_FAILED", e)));
        }
    }
}
