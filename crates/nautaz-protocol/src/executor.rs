//! Contract between Nautaz and an engine that runs in its own process (spec 056, M16).
//!
//! One executor process serves one space over a private stream. Nautaz keeps the meaning of
//! every command (locators, refs, waits, `expect`, redaction); the executor only opens the
//! page, navigates, evaluates a probe in an isolated world, sends input and paints. Pure: the
//! process and the stream live in `nautaz-runtime`.
//!
//! A frame is `[u32 JSON length][u32 blob length][JSON][blob]`, little endian. Both lengths are
//! checked before anything is allocated. What the executor says is untrusted.

use super::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::{self, Read, Write};

/// Version of this contract. An executor of another one is refused in the greeting.
pub const EXECUTOR_CONTRACT: u32 = 1;
pub const MAX_EXECUTOR_JSON: usize = 8 << 20;
/// The largest frame a space can paint (3840×2160 RGBA). Only replies carry a blob.
pub const MAX_EXECUTOR_BLOB: usize = 3840 * 2160 * 4;
/// Names the inherited descriptor with the executor's end of the stream.
pub const ENV_EXECUTOR_FD: &str = "NAUTAZ_EXECUTOR_FD";

pub const ENGINE_IPC_INCOMPATIBLE: &str = "ENGINE_IPC_INCOMPATIBLE";
pub const ENGINE_WORKER_EXITED: &str = "ENGINE_WORKER_EXITED";
pub const ENGINE_WORKER_TIMEOUT: &str = "ENGINE_WORKER_TIMEOUT";

/// What an executor can offer; it names its own in the greeting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ExecutorOp {
    Navigate,
    Resize,
    Probe,
    Input,
    Capture,
}

/// Nautaz → executor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum HostMessage {
    /// First message. The executor answers `hello` and opens a page of this size.
    #[serde(rename_all = "camelCase")]
    Hello {
        contract: u32,
        engine: String,
        width: u32,
        height: u32,
    },
    Request {
        id: u64,
        op: ExecutorRequest,
    },
    /// Stop working on `id`; it is still answered.
    Cancel {
        id: u64,
    },
    /// Close the page and exit.
    Shutdown,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ExecutorRequest {
    /// Answered once the navigation started; the rest arrives as events.
    Navigate {
        url: String,
    },
    Resize {
        width: u32,
        height: u32,
    },
    /// Evaluate `expression` in an isolated world of the top document that lives as long as
    /// the document, and answer the string it returns. `script` and `args` say what it is for.
    Probe {
        script: ProbeScript,
        args: Value,
        expression: String,
    },
    #[serde(rename_all = "camelCase")]
    Click {
        x: i32,
        y: i32,
        button: MouseButton,
        click_count: u32,
        modifiers: KeyModifiers,
    },
    /// Type into the focused element, as a person would.
    Text {
        text: String,
    },
    /// A chord as `press` takes it (`Enter`, `Ctrl+A`).
    Key {
        key: String,
    },
    /// Paint the viewport: `width`, `height` and the RGBA pixels as the blob.
    Capture,
}

impl ExecutorRequest {
    /// Whether the page may have changed although no answer came.
    pub fn acts(&self) -> bool {
        !matches!(self, Self::Probe { .. } | Self::Capture)
    }
}

/// Name of a probe, for diagnostics (never the text it looks for).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProbeScript {
    Find,
    Expect,
    Text,
    Wait,
    ResolveRef,
    FocusRef,
    Focus,
    ClickPoint,
}

/// Executor → Nautaz.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ExecutorMessage {
    Hello {
        contract: u32,
        engine: String,
        version: String,
        build: String,
        operations: Vec<ExecutorOp>,
    },
    Reply {
        id: u64,
        #[serde(default)]
        result: Value,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    Event {
        event: ExecutorEvent,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ExecutorEvent {
    Started {
        url: String,
    },
    /// A new document is in place: refs of the previous one are dead.
    Committed {
        url: String,
    },
    /// Same document, another URL (fragment, history API).
    AddressChanged {
        url: String,
    },
    Title {
        title: String,
    },
    Loaded {
        url: String,
    },
    Failed {
        url: String,
        error: String,
    },
    /// The engine lost its page but the executor is alive.
    Crashed {
        reason: String,
    },
}

/// Text a page controls, bounded before it is kept.
pub const MAX_EXECUTOR_TEXT: usize = 8192;

impl ExecutorEvent {
    pub fn bounded(mut self) -> Self {
        let cut = |text: &mut String| {
            if text.len() > MAX_EXECUTOR_TEXT {
                let end = (0..=MAX_EXECUTOR_TEXT)
                    .rev()
                    .find(|at| text.is_char_boundary(*at));
                text.truncate(end.unwrap_or(0));
            }
        };
        match &mut self {
            Self::Started { url }
            | Self::Committed { url }
            | Self::AddressChanged { url }
            | Self::Loaded { url } => cut(url),
            Self::Title { title } => cut(title),
            Self::Failed { url, error } => {
                cut(url);
                cut(error);
            }
            Self::Crashed { reason } => cut(reason),
        }
        self
    }
}

fn invalid(why: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why)
}

pub fn write_frame(out: &mut impl Write, message: &impl Serialize, blob: &[u8]) -> io::Result<()> {
    let json = serde_json::to_vec(message)?;
    if json.len() > MAX_EXECUTOR_JSON || blob.len() > MAX_EXECUTOR_BLOB {
        return Err(invalid(format!(
            "message of {} + {} bytes",
            json.len(),
            blob.len()
        )));
    }
    // One write, so a peer never sees half a header.
    let mut frame = Vec::with_capacity(8 + json.len() + blob.len());
    frame.extend_from_slice(&(json.len() as u32).to_le_bytes());
    frame.extend_from_slice(&(blob.len() as u32).to_le_bytes());
    frame.extend_from_slice(&json);
    frame.extend_from_slice(blob);
    out.write_all(&frame)?;
    out.flush()
}

/// `None` at a clean end of the stream. Lengths over the limit are an error before a byte of
/// the body is read.
pub fn read_frame<T: serde::de::DeserializeOwned>(
    input: &mut impl Read,
) -> io::Result<Option<(T, Vec<u8>)>> {
    let mut header = [0u8; 8];
    let mut read = 0;
    while read < header.len() {
        match input.read(&mut header[read..]) {
            Ok(0) if read == 0 => return Ok(None),
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(count) => read += count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    let length =
        |at: usize| u32::from_le_bytes(header[at..at + 4].try_into().expect("four bytes")) as usize;
    let (json_len, blob_len) = (length(0), length(4));
    if json_len > MAX_EXECUTOR_JSON || blob_len > MAX_EXECUTOR_BLOB {
        return Err(invalid(format!("message of {json_len} + {blob_len} bytes")));
    }
    let mut json = vec![0; json_len];
    input.read_exact(&mut json)?;
    let mut blob = vec![0; blob_len];
    input.read_exact(&mut blob)?;
    let message =
        serde_json::from_slice(&json).map_err(|error| invalid(format!("message JSON: {error}")))?;
    Ok(Some((message, blob)))
}

/// What the executor said about itself, checked.
#[derive(Debug, Clone, PartialEq)]
pub struct Greeting {
    pub identity: EngineIdentity,
    pub operations: Vec<ExecutorOp>,
}

/// The first message of an executor started as `expected`.
pub fn check_greeting(
    message: ExecutorMessage,
    expected: EngineName,
) -> Result<Greeting, CommandError> {
    let incompatible = |why: String| CommandError::new(ENGINE_IPC_INCOMPATIBLE, why);
    let ExecutorMessage::Hello {
        contract,
        engine,
        version,
        build,
        operations,
    } = message
    else {
        return Err(incompatible("the engine did not introduce itself".into()));
    };
    if contract != EXECUTOR_CONTRACT {
        return Err(incompatible(format!(
            "the {} engine speaks version {contract} of the executor contract, this Nautaz speaks {EXECUTOR_CONTRACT}; install the matching package",
            expected.as_str()
        ))
        .with_details(serde_json::json!({"contract": contract, "expected": EXECUTOR_CONTRACT})));
    }
    let plain = |text: &str| {
        (1..=128).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_graphic())
    };
    if engine != expected.as_str() || !plain(&version) || !plain(&build) {
        return Err(incompatible(format!(
            "the engine started as {} introduced itself as something else",
            expected.as_str()
        )));
    }
    Ok(Greeting {
        identity: EngineIdentity {
            name: expected,
            version,
            build,
        },
        operations,
    })
}

/// Where a reply belongs. One request is in flight at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplyFate {
    Deliver,
    /// Answered before, or given up on: dropped, never handed to another request.
    Discard,
    /// An id that was never sent: the executor does not follow the contract.
    Violation,
}

/// The ids of a stream: increasing, each answered at most once.
#[derive(Debug, Default)]
pub struct RequestLedger {
    issued: u64,
    waiting: Option<u64>,
    pub discarded: u64,
}

impl RequestLedger {
    pub fn issue(&mut self) -> u64 {
        self.issued += 1;
        self.waiting = Some(self.issued);
        self.issued
    }

    /// Nobody waits for the current request any more.
    pub fn abandon(&mut self) {
        self.waiting = None;
    }

    pub fn accept(&mut self, id: u64) -> ReplyFate {
        if self.waiting == Some(id) {
            self.waiting = None;
            return ReplyFate::Deliver;
        }
        if id == 0 || id > self.issued {
            return ReplyFate::Violation;
        }
        self.discarded += 1;
        ReplyFate::Discard
    }
}

/// Refs of one executor space. Each space numbers its refs from its own base, so a ref of
/// another space (or engine) is outside the range, and one of an earlier document is below the
/// floor. Neither reaches the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RefRange {
    first: u64,
    /// First number of the current document.
    document: u64,
    next: u64,
}

impl RefRange {
    pub const SPAN: u64 = 1_000_000;

    /// `space`: a number no other space of this process has had, from 1.
    pub fn new(space: u64) -> Self {
        let first = space * Self::SPAN + 1;
        Self {
            first,
            document: first,
            next: first,
        }
    }

    /// The floor the next page registry starts from.
    pub fn floor(&self) -> u64 {
        self.next
    }

    /// The registry's next number, as the page reports it. `false`: impossible for this space.
    /// `gone`: the document that answered was replaced meanwhile, so its refs are dead already.
    pub fn observe_next(&mut self, next: u64, gone: bool) -> bool {
        if next > self.first + Self::SPAN {
            return false;
        }
        self.next = self.next.max(next);
        if gone {
            self.document = self.next;
        }
        true
    }

    pub fn new_document(&mut self) {
        self.document = self.next;
    }

    pub fn check(&self, reference: &str) -> Result<(), CommandError> {
        let (_, local) = parse_reference(reference)?;
        let number: u64 = local[1..].parse().unwrap_or(0);
        if (self.document..self.next).contains(&number) {
            return Ok(());
        }
        Err(CommandError::new(
            "STALE_REFERENCE",
            format!(
                "Reference {reference} is stale: it was not issued by the current document of this space"
            ),
        ))
    }
}

#[cfg(test)]
#[path = "executor_tests.rs"]
mod tests;
