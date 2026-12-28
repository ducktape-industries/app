//! The report of a view that stopped, as the person reads it through before it is sent, and how far it
//! came. The network's notifier posts it where that network reads reports (`slot::errands`).
use ducktape_locale::{Phrase, Tongue, Words};
use view_wire::methods::{SlotEnd, SlotReport};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Progress {
    Ready,
    Confirming,
    Sending,
    /// It is posted, in what the person knows the place by.
    Reported(String),
    Failed(Phrase),
}

impl Progress {
    pub(super) fn can_press(&self) -> bool {
        matches!(self, Self::Ready | Self::Confirming | Self::Failed(_))
    }

    pub(super) fn said(&self, t: Tongue) -> Words {
        match self {
            Self::Ready => t.says("Submit ticket", "오류 신고"),
            Self::Confirming => t.says("Send", "보내기"),
            Self::Sending => t.says("Sending…", "보내는 중…"),
            Self::Reported(place) => t.says(
                format!("Reported to {place}"),
                format!("신고했습니다: {place}"),
            ),
            Self::Failed(_) => t.says("Retry ticket", "다시 신고"),
        }
    }
}

impl From<SlotEnd> for Progress {
    fn from(end: SlotEnd) -> Self {
        match end {
            SlotEnd::Done { place, .. } => Self::Reported(place),
            SlotEnd::Refused(why) => Self::Failed(Phrase::as_is(why)),
            SlotEnd::InDoubt => Self::Failed(ducktape_locale::phrase(
                "No answer came back. Send it again: it is never posted twice.",
                "응답이 돌아오지 않았습니다. 다시 보내 주세요. 두 번 올라가지 않습니다.",
            )),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Press {
    Previewed,
    Send,
    Ignored,
}

pub(super) struct Ticket {
    key: String,
    pub(super) progress: Progress,
    pub(super) network: String,
    header: String,
    diagnostics: String,
}

impl Ticket {
    pub(super) fn new(network: String, header: String, diagnostics: String) -> Self {
        Self {
            key: format!("{:032x}", rand::random::<u128>()),
            progress: Progress::Ready,
            network,
            header,
            diagnostics,
        }
    }

    pub(super) fn header(&self) -> &str {
        &self.header
    }

    pub(super) fn diagnostics(&self) -> &str {
        &self.diagnostics
    }

    pub(super) fn report(&self) -> SlotReport {
        SlotReport {
            key: self.key.clone(),
            title: self.header.clone(),
            details: self.diagnostics.clone(),
        }
    }

    pub(super) fn press(&mut self) -> Press {
        match self.progress {
            Progress::Ready => {
                self.progress = Progress::Confirming;
                Press::Previewed
            }
            Progress::Confirming | Progress::Failed(_) => Press::Send,
            Progress::Sending | Progress::Reported(_) => Press::Ignored,
        }
    }

    pub(super) fn cancel(&mut self) -> bool {
        let confirming = self.progress == Progress::Confirming;
        if confirming {
            self.progress = Progress::Ready;
        }
        confirming
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ticket_previews_before_it_sends_and_a_retry_is_the_same_report() {
        let mut ticket = Ticket::new(
            "testkit".into(),
            "View crash: chat".into(),
            "trap stack".into(),
        );
        let sent = ticket.report();
        assert_eq!(sent.title, "View crash: chat");
        assert_eq!(sent.details, "trap stack");
        assert!(!ticket.cancel(), "nothing to cancel before the preview");
        assert_eq!(ticket.press(), Press::Previewed);
        assert_eq!(ticket.progress, Progress::Confirming);
        assert!(ticket.cancel());
        assert_eq!(ticket.progress, Progress::Ready);
        assert_eq!(ticket.press(), Press::Previewed);
        assert_eq!(ticket.press(), Press::Send);
        ticket.progress = Progress::Sending;
        assert_eq!(ticket.press(), Press::Ignored);
        assert!(!ticket.cancel());
        ticket.progress = SlotEnd::InDoubt.into();
        assert_eq!(ticket.press(), Press::Send, "a retry sends what was read");
        assert_eq!(ticket.report(), sent);
        ticket.progress = Progress::Reported("#qa".into());
        assert_eq!(ticket.press(), Press::Ignored);
    }
}
