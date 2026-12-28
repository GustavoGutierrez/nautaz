//! Spec 059: pure model of the update card (TDD): what a check answered, which card is shown,
//! which step runs and what a failure means in words.

use crate::engines_model::title;
use crate::i18n::Locale;
use crate::memory_ui::format_bytes;
use crate::updates_i18n::{UpKey as K, tr_up, tr_up_n};
use serde_json::Value;

fn text(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}

/// A new version, as `nautaz update check` describes it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Offer {
    pub current: String,
    pub latest: String,
    pub skipped: bool,
    pub notes: [Option<String>; 2],
    pub page: String,
    pub download_bytes: Option<u64>,
    /// The engines that go with it: `true` if all of it is downloaded, `false` if only its
    /// adapter is.
    pub engines: Vec<(String, bool)>,
    pub asks_password: bool,
    pub blocked: Option<Blocked>,
}

/// Why the window cannot install it, and the command that can.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Blocked {
    pub code: String,
    pub reason: String,
    pub command: Option<String>,
}

impl Offer {
    /// `None`: nothing newer.
    pub fn parse(result: &Value) -> Option<Self> {
        if result["available"] != true {
            return None;
        }
        let install = &result["install"];
        Some(Self {
            current: text(&result["current"])?,
            latest: text(&result["latest"])?,
            skipped: result["skipped"] == true,
            notes: [text(&result["notes"]["es"]), text(&result["notes"]["en"])],
            page: text(&result["page"])?,
            download_bytes: result["downloadBytes"].as_u64(),
            engines: result["engines"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|engine| {
                    let download = engine["download"].as_array();
                    let whole = download?.iter().any(|part| part == "runtime");
                    Some((title(engine["name"].as_str()?).to_owned(), whole))
                })
                .collect(),
            asks_password: install["asksPassword"] == true,
            blocked: (install["ready"] != true).then(|| Blocked {
                code: text(&install["code"]).unwrap_or_default(),
                reason: text(&install["reason"]).unwrap_or_default(),
                command: text(&install["command"]),
            }),
        })
    }

    /// The page in this language, or in the other one.
    pub fn notes(&self, locale: Locale) -> Option<&str> {
        let [es, en] = &self.notes;
        match locale {
            Locale::Es => es.as_deref().or(en.as_deref()),
            Locale::En => en.as_deref().or(es.as_deref()),
        }
    }

    /// What is about to happen, before the buttons.
    pub fn lines(&self, locale: Locale) -> Vec<String> {
        if let Some(blocked) = &self.blocked {
            return vec![tr_up(locale, blocked.key()).to_owned()];
        }
        let mut lines = Vec::new();
        let mut first = self.download_bytes.map_or_else(String::new, |bytes| {
            tr_up_n(locale, K::Download, format_bytes(locale, bytes))
        });
        for (engine, whole) in &self.engines {
            let key = if *whole {
                K::WithEngine
            } else {
                K::WithAdapter
            };
            first = format!("{first} {}", tr_up_n(locale, key, engine));
        }
        lines.push(first.trim().to_owned());
        let last = if self.asks_password {
            K::AsksPassword
        } else {
            K::KeepsWorking
        };
        lines.push(tr_up(locale, last).to_owned());
        lines
    }
}

impl Blocked {
    pub fn key(&self) -> K {
        match self.code.as_str() {
            "UPDATE_NEEDS_ROOT" => K::NeedsRoot,
            "UPDATE_NO_PERMISSION" => K::NoPermission,
            "UPDATE_AS_ITS_USER" => K::AsItsUser,
            "UPDATE_TOO_OLD" => K::TooOld,
            _ if self.command.is_some() => K::ByHandUnpacked,
            _ => K::ByHand,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub code: String,
    pub message: String,
}

impl Failure {
    pub fn parse(error: &Value) -> Self {
        Self {
            code: text(&error["code"]).unwrap_or_else(|| "UPDATE_IO".into()),
            message: text(&error["message"]).unwrap_or_default(),
        }
    }

    pub fn key(&self) -> K {
        match self.code.as_str() {
            "UPDATE_OFFLINE" | "UPDATE_SERVER" => K::FailOffline,
            "UPDATE_NOT_PUBLISHED" => K::FailNotPublished,
            "BAD_SIGNATURE" | "UNKNOWN_KEY" | "ENGINE_SIGNATURE_INVALID" => K::FailSignature,
            "RELEASE_INVALID" | "ENVELOPE_INVALID" | "UPDATE_ORIGIN" => K::FailAnswer,
            "ARTIFACT_HASH_MISMATCH" | "ARTIFACT_SIZE_MISMATCH" => K::FailDamaged,
            "RELEASE_OLDER_THAN_SEEN" => K::FailOlder,
            "UPDATE_DISK_FULL" => K::FailDisk,
            "CANCELLED" => K::FailPermission,
            "UPDATE_TEST_FAILED" => K::FailTest,
            "UPDATE_BUSY" => K::FailBusy,
            _ => K::FailOther,
        }
    }

    pub fn detail(&self) -> String {
        format!("{}: {}", self.code, self.message)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Downloading { done: u64, total: u64 },
    Verifying,
    Testing,
    Installing,
}

impl Step {
    pub fn parse(name: &str, done: u64, total: u64) -> Option<Self> {
        Some(match name {
            "downloading" => Self::Downloading { done, total },
            "verifying" => Self::Verifying,
            "testing" => Self::Testing,
            "installing" => Self::Installing,
            _ => return None,
        })
    }

    pub fn text(self, locale: Locale) -> String {
        match self {
            Self::Downloading { done, total } => tr_up_n(
                locale,
                K::StepDownloading,
                format!(
                    "{} / {}",
                    format_bytes(locale, done),
                    format_bytes(locale, total)
                ),
            ),
            Self::Verifying => tr_up(locale, K::StepVerifying).to_owned(),
            Self::Testing => tr_up(locale, K::StepTesting).to_owned(),
            Self::Installing => tr_up(locale, K::StepInstalling).to_owned(),
        }
    }

    /// `None`: how much is left is not known.
    pub fn fraction(self) -> Option<f32> {
        match self {
            Self::Downloading { done, total } if total > 0 => Some(done as f32 / total as f32),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum State {
    #[default]
    Idle,
    Checking {
        manual: bool,
    },
    UpToDate,
    /// Only after a check the person asked for.
    CheckFailed(Failure),
    Available(Offer),
    Installing {
        offer: Offer,
        step: Step,
        cancelling: bool,
    },
    Ready(Offer),
    Failed(Offer, Failure),
}

impl State {
    pub fn id(&self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Checking { .. } => "checking",
            Self::UpToDate => "upToDate",
            Self::CheckFailed(_) => "checkFailed",
            Self::Available(_) => "available",
            Self::Installing { .. } => "installing",
            Self::Ready(_) => "ready",
            Self::Failed(..) => "failed",
        }
    }

    pub fn offer(&self) -> Option<&Offer> {
        match self {
            Self::Available(offer)
            | Self::Installing { offer, .. }
            | Self::Ready(offer)
            | Self::Failed(offer, _) => Some(offer),
            _ => None,
        }
    }

    pub fn busy(&self) -> bool {
        matches!(self, Self::Checking { .. } | Self::Installing { .. })
    }

    /// A check may start: it never takes away a card with something still to decide or read.
    pub fn may_check(&self, manual: bool) -> bool {
        match self {
            Self::Checking { .. } | Self::Installing { .. } | Self::Ready(_) => false,
            Self::Failed(..) => manual,
            _ => true,
        }
    }
}

/// The state after a check that ended, and whether its card opens by itself.
pub fn checked(manual: bool, before: State, answer: &Value) -> (State, bool) {
    if answer["ok"] != true {
        // Nobody asked: nothing to say.
        return if manual {
            (State::CheckFailed(Failure::parse(&answer["error"])), false)
        } else {
            (before, false)
        };
    }
    let result = &answer["result"];
    if result["off"].is_string() {
        return (before, false);
    }
    match Offer::parse(result) {
        None => (State::UpToDate, false),
        Some(offer) => {
            let known = before.offer().is_some_and(|old| old.latest == offer.latest);
            let opens = manual || !(offer.skipped || known);
            (State::Available(offer), opens)
        }
    }
}

/// The state after an install that ended.
pub fn installed(offer: Offer, cancelling: bool, answer: &Value) -> State {
    if answer["ok"] == true {
        return State::Ready(offer);
    }
    let failure = Failure::parse(&answer["error"]);
    if cancelling && failure.code == "CANCELLED" {
        return State::Available(offer);
    }
    State::Failed(offer, failure)
}

#[cfg(test)]
#[path = "updates_model_tests.rs"]
mod tests;
