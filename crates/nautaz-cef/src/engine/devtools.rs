//! Raw DevTools session over CEF's `send_dev_tools_message` (spec 015, shared since spec
//! 024). Results are matched by our own message ids, far from CEF's counter; the observer
//! unregisters when the session drops. Waits pump CEF cooperatively (spec 016).

use cef::{
    Browser, DevToolsMessageObserver, ImplBrowser, ImplBrowserHost, ImplDevToolsMessageObserver,
    WrapDevToolsMessageObserver, rc::Rc as _, wrap_dev_tools_message_observer,
};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub(super) const DEVTOOLS_TIMEOUT: Duration = Duration::from_secs(3);
/// Our own DevTools message ids (raw `send_dev_tools_message`), far from CEF's counter.
pub(super) const DEVTOOLS_ID_BASE: i32 = 1_500_000;
/// Spec 024 sessions draw ids from one process-wide counter above Canopy's range.
const SHARED_ID_BASE: i32 = 1_800_000;
const SHARED_ID_SPAN: i32 = 100_000_000;
static NEXT_SHARED_ID: AtomicI32 = AtomicI32::new(0);

/// DevTools method results by message id: (success, raw JSON).
type DevToolsSlots = Arc<Mutex<HashMap<i32, (bool, Vec<u8>)>>>;

wrap_dev_tools_message_observer! {
    struct DevToolsResults {
        results: DevToolsSlots,
    }
    impl DevToolsMessageObserver {
        fn on_dev_tools_method_result(&self, _browser: Option<&mut Browser>, message_id: i32, success: i32, result: Option<&[u8]>) {
            if message_id >= DEVTOOLS_ID_BASE {
                self.results.lock().unwrap().insert(message_id, (success != 0, result.map(<[u8]>::to_vec).unwrap_or_default()));
            }
        }
    }
}

/// Raw DevTools session for one request sequence; the observer unregisters on drop.
pub(super) struct DevTools {
    host: cef::BrowserHost,
    results: DevToolsSlots,
    _registration: cef::Registration,
    next: i32,
}
impl DevTools {
    pub(super) fn open(browser: &Browser, first_id: i32) -> Result<Self, String> {
        let host = browser.host().ok_or("missing browser host")?;
        let results = Arc::new(Mutex::new(HashMap::new()));
        let mut observer = DevToolsResults::new(results.clone());
        let registration = host
            .add_dev_tools_message_observer(Some(&mut observer))
            .ok_or("DevTools observer was rejected")?;
        Ok(Self {
            host,
            results,
            _registration: registration,
            next: first_id,
        })
    }

    /// A session whose ids come from the shared counter (one block of 10 000 per session).
    pub(super) fn open_shared(browser: &Browser) -> Result<Self, String> {
        let block = NEXT_SHARED_ID.fetch_add(10_000, Ordering::Relaxed) % SHARED_ID_SPAN;
        Self::open(browser, SHARED_ID_BASE + block)
    }

    fn send(&mut self, method: &str, params: &Value) -> Result<i32, String> {
        self.next += 1;
        let id = self.next;
        let message = json!({"id": id, "method": method, "params": params}).to_string();
        if self.host.send_dev_tools_message(Some(message.as_bytes())) == 0 {
            return Err(format!("{method} was rejected"));
        }
        Ok(id)
    }

    fn outcome(method: &str, success: bool, bytes: &[u8]) -> Result<Value, String> {
        let value: Value = serde_json::from_slice(bytes).unwrap_or(Value::Null);
        if success {
            Ok(value)
        } else {
            Err(value["message"]
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| format!("{method} failed")))
        }
    }

    fn raw_outcome(method: &str, success: bool, bytes: Vec<u8>) -> Result<Vec<u8>, String> {
        if success {
            Ok(bytes)
        } else {
            Self::outcome(method, false, &bytes).map(|_| Vec::new())
        }
    }

    /// Spec 030 R1: send without waiting (cleanup whose answer nobody reads). DevTools
    /// handles one session's messages in order, so a later call still sees its effect.
    pub(super) fn notify(&mut self, method: &str, params: Value) -> Result<(), String> {
        self.send(method, &params).map(|_| ())
    }

    /// Spec 030 R1: pipelined calls of any methods with their raw answers: everything is
    /// sent first and collected under one deadline (one round trip instead of N). Raw
    /// bytes let a large answer be parsed into typed data without a `Value` tree.
    pub(super) fn call_batch_raw(
        &mut self,
        calls: &[(&str, Value)],
    ) -> Result<Vec<Result<Vec<u8>, String>>, String> {
        let mut ids = Vec::with_capacity(calls.len());
        for (method, params) in calls {
            ids.push(self.send(method, params)?);
        }
        let mut out: Vec<Option<Result<Vec<u8>, String>>> = vec![None; ids.len()];
        let mut pending = ids.len();
        let deadline = Instant::now() + DEVTOOLS_TIMEOUT;
        while pending > 0 {
            crate::pump::wait_pump();
            {
                let mut results = self.results.lock().unwrap();
                for ((slot, id), (method, _)) in out.iter_mut().zip(&ids).zip(calls) {
                    if slot.is_none()
                        && let Some((success, bytes)) = results.remove(id)
                    {
                        *slot = Some(Self::raw_outcome(method, success, bytes));
                        pending -= 1;
                    }
                }
            }
            if pending == 0 {
                break;
            }
            if Instant::now() >= deadline {
                let method = calls
                    .iter()
                    .zip(&out)
                    .find(|(_, slot)| slot.is_none())
                    .map_or("DevTools", |((method, _), _)| method);
                return Err(format!("{method} timed out"));
            }
            crate::pump::pause(Duration::from_millis(1));
        }
        Ok(out.into_iter().map(Option::unwrap).collect())
    }

    pub(super) fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.call_for(method, params, DEVTOOLS_TIMEOUT)
    }

    /// Spec 027: like [`DevTools::call`] with its own deadline (`evaluate` may run longer).
    pub(super) fn call_for(
        &mut self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, String> {
        let id = self.send(method, &params)?;
        let deadline = Instant::now() + timeout;
        loop {
            crate::pump::wait_pump();
            if let Some((success, bytes)) = self.results.lock().unwrap().remove(&id) {
                return Self::outcome(method, success, &bytes);
            }
            if Instant::now() >= deadline {
                return Err(format!("{method} timed out"));
            }
            crate::pump::pause(Duration::from_millis(2));
        }
    }

    /// Spec 024: pipelined calls of one method. Every message is sent first, then the
    /// results are collected in order under one deadline, so N calls cost about one round
    /// trip instead of N.
    pub(super) fn call_many(
        &mut self,
        method: &str,
        params: Vec<Value>,
    ) -> Result<Vec<Result<Value, String>>, String> {
        let mut ids = Vec::with_capacity(params.len());
        for param in &params {
            ids.push(self.send(method, param)?);
        }
        let mut out: Vec<Option<Result<Value, String>>> = vec![None; ids.len()];
        let mut pending = ids.len();
        let deadline = Instant::now() + DEVTOOLS_TIMEOUT;
        while pending > 0 {
            crate::pump::wait_pump();
            {
                let mut results = self.results.lock().unwrap();
                for (slot, id) in out.iter_mut().zip(&ids) {
                    if slot.is_none()
                        && let Some((success, bytes)) = results.remove(id)
                    {
                        *slot = Some(Self::outcome(method, success, &bytes));
                        pending -= 1;
                    }
                }
            }
            if pending == 0 {
                break;
            }
            if Instant::now() >= deadline {
                return Err(format!("{method} timed out"));
            }
            crate::pump::pause(Duration::from_millis(1));
        }
        Ok(out.into_iter().map(Option::unwrap).collect())
    }
}
