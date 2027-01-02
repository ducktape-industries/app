//! What became of each crash's report on this device, and the one that sends it. Every pane and window asks here, and
//! so does the next run of the same build, so a crash that was sent once is not asked about again. Where nobody
//! answered, the report may have arrived all the same: it goes out again saying so, and the crash counts once.

use super::{Answer, Keeps, Sends};
use gpui_kit::Context;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::num::NonZeroU32;
use std::sync::Arc;

pub(super) const SENT: &str = "sent.json";

/// What a later press has to know of a report that left.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Went {
    /// How many times it left and nobody has said whether it came.
    Unheard(NonZeroU32),
    Taken,
}

/// As the device keeps it, by [`fault`], until another build of the app writes over it.
#[derive(Serialize, Deserialize)]
struct Sent {
    app: String,
    went: BTreeMap<String, Went>,
}

enum Sending {
    /// The text that left.
    Underway(String),
    Answered(Answer),
}

/// Where the report of one crash stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stands {
    Unsent,
    Underway,
    Answered(Answer),
}

pub(crate) struct Sendings {
    sent: Sent,
    of_this_run: BTreeMap<String, Sending>,
    keeps: Option<Arc<dyn Keeps>>,
    sends: Sends,
}

/// What makes two reports the same crash: the builds, and where in the program or the app it stopped and how. A refused
/// drawing goes by its reason alone, since its place counts the rows above it, which are others in the next list.
pub(super) fn fault(report: &str) -> String {
    let report: Value = serde_json::from_str(report).unwrap_or_default();
    let at = match (&report["refusal"], &report["place"]) {
        (Value::Null, Value::Null) => {
            json!([report["code"], report["binary"], report["stack"][0]])
        }
        (Value::Null, place) => place.clone(),
        (refusal, _) => refusal["reason"].clone(),
    };
    let builds = [&report["app"], &report["program"], &report["commit"]];
    json!([builds, report["trap"], at]).to_string()
}

impl Sendings {
    pub(super) fn new(app: &str, sends: Sends, keeps: Option<Arc<dyn Keeps>>) -> Self {
        let sent = Sent {
            app: app.to_owned(),
            went: BTreeMap::new(),
        };
        Self {
            sent,
            of_this_run: BTreeMap::new(),
            keeps,
            sends,
        }
    }

    /// Another tab of the browser writes there too.
    fn reads_what_is_kept(&mut self) {
        let Some(keeps) = &self.keeps else {
            return;
        };
        let kept = super::read::<Sent>(&**keeps, SENT);
        if let Some(kept) = kept.filter(|kept| kept.app == self.sent.app) {
            self.sent = kept;
        }
    }

    /// Another tab may have written there since: each changes the newest by its own sending, and puts back nothing older.
    fn keeps(&mut self, fault: &str, change: impl FnOnce(Option<Went>) -> Option<Went>) {
        self.reads_what_is_kept();
        let went = change(self.sent.went.remove(fault));
        let went = went.map(|went| (fault.to_owned(), went));
        self.sent.went.extend(went);
        if let Some(keeps) = &self.keeps {
            super::write(&**keeps, SENT, &self.sent);
        }
    }

    pub(super) fn is_taken(&mut self, fault: &str) -> bool {
        self.reads_what_is_kept();
        self.stands(fault) == Stands::Answered(Answer::Taken)
    }

    pub(super) fn stands(&self, fault: &str) -> Stands {
        if self.sent.went.get(fault) == Some(&Went::Taken) {
            return Stands::Answered(Answer::Taken);
        }
        match self.of_this_run.get(fault) {
            Some(Sending::Underway(_)) => Stands::Underway,
            Some(Sending::Answered(answer)) => Stands::Answered(*answer),
            None => Stands::Unsent,
        }
    }

    /// The very text that leaves by a press now, and while that is under way the text that left.
    pub(super) fn text(&self, fault: &str, report: &str) -> String {
        if let Some(Sending::Underway(left)) = self.of_this_run.get(fault) {
            return left.clone();
        }
        match self.sent.went.get(fault) {
            Some(Went::Unheard(_)) => super::again(report),
            _ => report.to_owned(),
        }
    }

    /// Sends what was shown. Where that is not what would go now, since another tab sent the report after this card was
    /// drawn, the card says that it can go again and shows the new text, which the next press sends.
    pub(super) fn send(
        &mut self,
        fault: String,
        report: &str,
        shown: String,
        cx: &mut Context<Self>,
    ) {
        cx.notify();
        self.reads_what_is_kept();
        let waits_for_a_press = matches!(
            self.stands(&fault),
            Stands::Unsent | Stands::Answered(Answer::NotTaken | Answer::Unheard)
        );
        if !waits_for_a_press {
            return;
        }
        if self.text(&fault, report) != shown {
            let unheard = Sending::Answered(Answer::Unheard);
            self.of_this_run.insert(fault, unheard);
            return;
        }
        // The app may be gone before its answer comes.
        self.keeps(&fault, |went| match went {
            Some(Went::Unheard(others)) => Some(Went::Unheard(others.saturating_add(1))),
            _ => Some(Went::Unheard(NonZeroU32::MIN)),
        });
        let underway = Sending::Underway(shown.clone());
        self.of_this_run.insert(fault.clone(), underway);
        let answered = (self.sends)(shown);
        cx.spawn(async move |this, cx| {
            let answer = answered.await;
            let _ = this.update(cx, |this, cx| this.answered(fault, answer, cx));
        })
        .detach();
    }

    fn answered(&mut self, fault: String, answer: Answer, cx: &mut Context<Self>) {
        self.keeps(&fault, |went| match (answer, went) {
            (Answer::Taken, _) => Some(Went::Taken),
            (
                Answer::ChangedHere | Answer::Refused | Answer::NotTaken,
                Some(Went::Unheard(all)),
            ) => NonZeroU32::new(all.get() - 1).map(Went::Unheard),
            (_, went) => went,
        });
        self.of_this_run.insert(fault, Sending::Answered(answer));
        cx.notify();
    }
}
