//! Spec 053 (H07, H08): strings of the handoff strip, its notices, the system
//! notification, the activity rows and the settings switch. Same rule as `i18n::Key`: an
//! exhaustive `match` per locale, so a missing translation does not compile.

use crate::i18n::Locale;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HandKey {
    AgentAsks,
    RequestedBy,
    Waiting,
    YouHaveControl,
    Take,
    Return,
    TakeTooltip,
    ReturnTooltip,
    HeadlessHint,
    StripName,
    NoticeReturned,
    NoticeCancelled,
    NoticeWithdrawn,
    WhyLeaseEnded,
    WhySpaceClosed,
    NotifySummary,
    NotifyBody,
    SettingsHeading,
    SettingsNotify,
    SettingsNotifyHint,
    RowRequested,
    RowTaken,
    RowReturned,
    RowCancelled,
    RowWithdrawn,
    RowDuration,
}

impl HandKey {
    pub const ALL: [HandKey; 26] = [
        HandKey::AgentAsks,
        HandKey::RequestedBy,
        HandKey::Waiting,
        HandKey::YouHaveControl,
        HandKey::Take,
        HandKey::Return,
        HandKey::TakeTooltip,
        HandKey::ReturnTooltip,
        HandKey::HeadlessHint,
        HandKey::StripName,
        HandKey::NoticeReturned,
        HandKey::NoticeCancelled,
        HandKey::NoticeWithdrawn,
        HandKey::WhyLeaseEnded,
        HandKey::WhySpaceClosed,
        HandKey::NotifySummary,
        HandKey::NotifyBody,
        HandKey::SettingsHeading,
        HandKey::SettingsNotify,
        HandKey::SettingsNotifyHint,
        HandKey::RowRequested,
        HandKey::RowTaken,
        HandKey::RowReturned,
        HandKey::RowCancelled,
        HandKey::RowWithdrawn,
        HandKey::RowDuration,
    ];
}

pub fn tr_hand(locale: Locale, key: HandKey) -> &'static str {
    match locale {
        Locale::Es => es(key),
        Locale::En => en(key),
    }
}

/// Translation with `{n}` substituted.
pub fn tr_hand_n(locale: Locale, key: HandKey, n: impl std::fmt::Display) -> String {
    tr_hand(locale, key).replace("{n}", &n.to_string())
}

fn es(key: HandKey) -> &'static str {
    match key {
        HandKey::AgentAsks => "El agente pide:",
        HandKey::RequestedBy => "Lo pide {n}",
        HandKey::Waiting => "esperando desde hace {n}",
        HandKey::YouHaveControl => "Tienes el control",
        HandKey::Take => "Tomar el control",
        HandKey::Return => "Devolver al agente",
        HandKey::TakeTooltip => {
            "Activa el control manual: tus clics y tu teclado van a esta página. El agente espera sin actuar."
        }
        HandKey::ReturnTooltip => {
            "Termina la cesión: el agente sigue desde donde lo dejes. Sale del control manual."
        }
        HandKey::HeadlessHint => {
            "Esta cesión se pidió sin ventana: se devuelve con «nautaz cli handoff» (action return)."
        }
        HandKey::StripName => "Cesión de control: el agente pide {n}",
        HandKey::NoticeReturned => "Control devuelto al agente",
        HandKey::NoticeCancelled => "El agente retiró su petición",
        HandKey::NoticeWithdrawn => "Petición retirada: {n}",
        HandKey::WhyLeaseEnded => "terminó el lease del agente",
        HandKey::WhySpaceClosed => "se cerró el espacio",
        HandKey::NotifySummary => "Un agente pide tu ayuda en Nautaz",
        HandKey::NotifyBody => "{n}",
        HandKey::SettingsHeading => "Cesiones de control",
        HandKey::SettingsNotify => "Avisar con una notificación del sistema",
        HandKey::SettingsNotifyHint => {
            "Cuando un agente te cede el control y la ventana de Nautaz no tiene el foco."
        }
        HandKey::RowRequested => "Cesión pedida",
        HandKey::RowTaken => "Control tomado por la persona",
        HandKey::RowReturned => "Control devuelto al agente",
        HandKey::RowCancelled => "Cesión retirada por el agente",
        HandKey::RowWithdrawn => "Cesión retirada",
        HandKey::RowDuration => "duró {n}",
    }
}

fn en(key: HandKey) -> &'static str {
    match key {
        HandKey::AgentAsks => "The agent asks:",
        HandKey::RequestedBy => "Requested by {n}",
        HandKey::Waiting => "waiting for {n}",
        HandKey::YouHaveControl => "You have control",
        HandKey::Take => "Take control",
        HandKey::Return => "Return to the agent",
        HandKey::TakeTooltip => {
            "Turns on manual control: your clicks and keys go to this page. The agent waits without acting."
        }
        HandKey::ReturnTooltip => {
            "Ends the handoff: the agent continues from where you leave it. Leaves manual control."
        }
        HandKey::HeadlessHint => {
            "This handoff was requested without a window: return it with «nautaz cli handoff» (action return)."
        }
        HandKey::StripName => "Handoff: the agent asks {n}",
        HandKey::NoticeReturned => "Control returned to the agent",
        HandKey::NoticeCancelled => "The agent withdrew its request",
        HandKey::NoticeWithdrawn => "Request withdrawn: {n}",
        HandKey::WhyLeaseEnded => "the agent's lease ended",
        HandKey::WhySpaceClosed => "the space was closed",
        HandKey::NotifySummary => "An agent needs your help in Nautaz",
        HandKey::NotifyBody => "{n}",
        HandKey::SettingsHeading => "Handoffs",
        HandKey::SettingsNotify => "Send a system notification",
        HandKey::SettingsNotifyHint => {
            "When an agent hands control to you and the Nautaz window is not focused."
        }
        HandKey::RowRequested => "Handoff requested",
        HandKey::RowTaken => "Control taken by the person",
        HandKey::RowReturned => "Control returned to the agent",
        HandKey::RowCancelled => "Handoff withdrawn by the agent",
        HandKey::RowWithdrawn => "Handoff withdrawn",
        HandKey::RowDuration => "lasted {n}",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spec053_every_handoff_key_is_translated_with_the_same_placeholders() {
        for key in HandKey::ALL {
            for locale in Locale::ALL {
                assert!(
                    !tr_hand(locale, key).trim().is_empty(),
                    "{key:?} {locale:?}"
                );
            }
            assert_eq!(
                tr_hand(Locale::Es, key).contains("{n}"),
                tr_hand(Locale::En, key).contains("{n}"),
                "{key:?}"
            );
        }
    }
}
