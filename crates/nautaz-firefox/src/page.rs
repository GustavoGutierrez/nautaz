//! What the events of Firefox mean for the one page of the space, in the order Nautaz needs:
//! a new document is announced before anything it says.

use crate::bidi::SANDBOX;
use nautaz_protocol::ExecutorEvent;
use serde_json::Value;
use url::Url;

/// Channel [`WATCHER`] writes to.
pub const CHANNEL: &str = "nautaz-title";

/// Runs in the isolated world of every document before its own scripts: BiDi has no event for
/// the title. It also gives that world its realm, announced before the document is.
pub const WATCHER: &str = r#"(tell) => {
  if (window.top !== window) return;
  let last = null;
  const look = () => {
    const title = document.title.slice(0, 4096);
    if (title !== last) { last = title; tell(title); }
  };
  new MutationObserver(look).observe(document, { childList: true, subtree: true, characterData: true });
  document.addEventListener('DOMContentLoaded', look, true);
}"#;

#[derive(Debug, PartialEq)]
pub enum Output {
    Tell(ExecutorEvent),
    /// A tab or window that is not the page of the space.
    Close(String),
    /// A request the server wants a user and password for: it goes on without them.
    Decline(String),
}

/// Which document an answer comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// The one Nautaz knows.
    Current,
    /// One that was not announced yet.
    Ahead,
    /// One that is gone.
    Gone,
}

#[derive(Debug)]
struct Pending {
    navigation: String,
    url: String,
    /// Started by a `navigate` of Nautaz, not by the page.
    asked: bool,
}

#[derive(Debug, Default)]
pub struct Page {
    context: Option<String>,
    /// Navigation of the current document, and whether it is still loading.
    committed: Option<String>,
    loading: bool,
    /// Navigation that started and has no document yet.
    pending: Option<Pending>,
    /// Address of a `navigate` of Nautaz that was not answered yet.
    asked: Option<String>,
    progressed: bool,
    /// Isolated world of the current document, of the one before and of the next.
    realm: Option<String>,
    previous: Option<String>,
    next: Option<String>,
    next_title: Option<String>,
    crashed: bool,
}

/// Address and reason of the page Firefox shows when a load fails.
fn error_page(url: &str) -> Option<(Option<String>, String)> {
    let url = Url::parse(url).ok().filter(|url| url.scheme() == "about")?;
    let field = |name: &str| {
        url.query_pairs()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.into_owned())
    };
    Some((field("u"), field("e")?))
}

fn failed(url: String, error: &str) -> Output {
    Output::Tell(ExecutorEvent::Failed {
        url,
        error: error.to_owned(),
    })
}

impl Page {
    /// The tab of the space, new and empty.
    pub fn opened(&mut self, context: &str) {
        *self = Self {
            context: Some(context.to_owned()),
            ..Self::default()
        };
    }

    /// `None`: there is no tab (any more).
    pub fn context(&self) -> Option<&str> {
        self.context.as_deref()
    }

    /// Its process died: nothing it was asked will be answered.
    pub fn crashed(&self) -> bool {
        self.crashed
    }

    /// Nautaz asks for `url`; what was on its way is not a failure from now on.
    pub fn navigate(&mut self, url: &str) {
        self.asked = Some(url.to_owned());
        self.forget_pending();
        self.progressed = false;
    }

    /// Firefox began to work on the last [`Self::navigate`].
    pub fn progressed(&self) -> bool {
        self.progressed
    }

    pub fn navigate_answered(&mut self) {
        self.asked = None;
    }

    /// The command of the last navigation of Nautaz ended with an error.
    pub fn navigate_failed(&mut self, error: &str) -> Vec<Output> {
        self.asked = None;
        match self.pending.take_if(|pending| pending.asked) {
            Some(pending) => {
                self.forget_pending();
                vec![failed(pending.url, error)]
            }
            None => Vec::new(),
        }
    }

    /// What was on its way will not become the document of the page.
    fn forget_pending(&mut self) {
        self.pending = None;
        self.next = None;
        self.next_title = None;
    }

    /// Which document evaluated something in `realm`.
    pub fn place(&mut self, realm: &str) -> Place {
        let is = |own: &Option<String>| own.as_deref() == Some(realm);
        if is(&self.realm) {
            return Place::Current;
        }
        if is(&self.next) {
            return Place::Ahead;
        }
        let still = self.pending.is_none() && self.asked.is_none() && self.next.is_none();
        if self.realm.is_none() && still && !self.crashed && !is(&self.previous) {
            self.realm = Some(realm.to_owned());
            return Place::Current;
        }
        Place::Gone
    }

    fn crash(&mut self, reason: &str) -> Vec<Output> {
        let context = self.context.take();
        let known = std::mem::replace(
            self,
            Self {
                context,
                crashed: true,
                ..Self::default()
            },
        );
        if known.crashed {
            return Vec::new();
        }
        let reason = reason.to_owned();
        vec![Output::Tell(ExecutorEvent::Crashed { reason })]
    }

    fn commit(&mut self, navigation: &str, url: &str) -> Vec<Output> {
        let error = error_page(url);
        let repeated = self.pending.is_none() && self.committed.as_deref() == Some(navigation);
        if repeated || self.crashed || error.as_ref().is_some_and(|(_, e)| e == "tabcrashed") {
            return self.crash("the page process ended");
        }
        let pending = self.pending.take().map(|pending| pending.url);
        self.committed = Some(navigation.to_owned());
        self.previous = self.realm.take();
        self.realm = self.next.take();
        let title = self.next_title.take();
        self.progressed = true;
        let Some((address, error)) = error else {
            self.loading = true;
            let url = url.to_owned();
            let mut told = vec![Output::Tell(ExecutorEvent::Committed { url })];
            told.extend(title.map(|title| Output::Tell(ExecutorEvent::Title { title })));
            return told;
        };
        self.loading = false;
        let mut told = Vec::new();
        let started = pending.is_some();
        let url = pending
            .or_else(|| self.asked.clone())
            .or(address)
            .unwrap_or_default();
        if !started {
            told.push(Output::Tell(ExecutorEvent::Started { url: url.clone() }));
        }
        told.push(Output::Tell(ExecutorEvent::Committed { url: url.clone() }));
        told.push(failed(url, &error));
        told
    }

    pub fn event(&mut self, method: &str, params: &Value) -> Vec<Output> {
        let text = |name: &str| params[name].as_str();
        let nothing = Vec::new;
        if method == "script.message" {
            return self.watched(params);
        }
        if method == "network.authRequired" {
            let request = params["request"]["request"].as_str();
            return request
                .filter(|_| params["isBlocked"] == true)
                .map(|request| Output::Decline(request.to_owned()))
                .into_iter()
                .collect();
        }
        let (Some(context), Some(own)) = (text("context"), self.context.as_deref()) else {
            return nothing();
        };
        if context != own {
            let tab = method == "browsingContext.contextCreated" && params["parent"].is_null();
            return if tab {
                vec![Output::Close(context.to_owned())]
            } else {
                nothing()
            };
        }
        match method {
            "browsingContext.contextDestroyed" => {
                self.context = None;
                return self.crash("the page was closed");
            }
            "script.realmCreated" => {
                if let (Some(realm), Some(SANDBOX)) = (text("realm"), text("sandbox")) {
                    let realm = Some(realm.to_owned());
                    if self.pending.is_some() || self.asked.is_some() {
                        self.next = realm;
                        self.next_title = None;
                    } else if self.realm.is_none() {
                        self.realm = realm;
                    }
                }
                return nothing();
            }
            _ => {}
        }
        let Some(url) = text("url").map(str::to_owned) else {
            return nothing();
        };
        let navigation = text("navigation").unwrap_or_default();
        let current = self.committed.as_deref() == Some(navigation);
        let pending = self
            .pending
            .as_ref()
            .is_some_and(|pending| pending.navigation == navigation);
        match method {
            "browsingContext.navigationStarted" => {
                self.pending = Some(Pending {
                    navigation: navigation.to_owned(),
                    url: url.clone(),
                    asked: self.asked.is_some(),
                });
                self.crashed = false;
                self.progressed = true;
                vec![Output::Tell(ExecutorEvent::Started { url })]
            }
            "browsingContext.navigationCommitted" => self.commit(navigation, &url),
            "browsingContext.load" if current && self.loading => {
                self.loading = false;
                vec![Output::Tell(ExecutorEvent::Loaded { url })]
            }
            // Replaced by what Nautaz asked for: the next events say how that goes.
            "browsingContext.navigationFailed" if self.asked.is_some() => nothing(),
            "browsingContext.navigationFailed" if pending => {
                self.forget_pending();
                vec![failed(url, "NS_BINDING_ABORTED")]
            }
            // Its document is there and will not load any further.
            "browsingContext.navigationFailed" if current && self.loading => {
                self.loading = false;
                vec![Output::Tell(ExecutorEvent::Loaded { url })]
            }
            "browsingContext.downloadWillBegin" if pending => {
                self.forget_pending();
                vec![failed(url, "downloads are refused")]
            }
            "browsingContext.fragmentNavigated" if self.asked.is_some() => {
                self.progressed = true;
                vec![
                    Output::Tell(ExecutorEvent::Started { url: url.clone() }),
                    Output::Tell(ExecutorEvent::AddressChanged { url: url.clone() }),
                    Output::Tell(ExecutorEvent::Loaded { url }),
                ]
            }
            "browsingContext.fragmentNavigated" | "browsingContext.historyUpdated" => {
                vec![Output::Tell(ExecutorEvent::AddressChanged { url })]
            }
            _ => nothing(),
        }
    }

    /// A title [`WATCHER`] saw.
    fn watched(&mut self, params: &Value) -> Vec<Output> {
        let realm = params["source"]["realm"].as_str();
        let title = params["data"]["value"].as_str();
        let (Some(realm), Some(title)) = (realm, title) else {
            return Vec::new();
        };
        if params["channel"] != CHANNEL {
            return Vec::new();
        }
        let title = title.to_owned();
        if self.realm.as_deref() == Some(realm) {
            return vec![Output::Tell(ExecutorEvent::Title { title })];
        }
        if self.next.as_deref() == Some(realm) {
            self.next_title = Some(title);
        }
        Vec::new()
    }
}

#[cfg(test)]
#[path = "page_tests.rs"]
mod tests;
