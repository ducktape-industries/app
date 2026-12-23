//! Which microphone and speaker the app's voice I/O is on, and what it does when one is lost,
//! refused, picked or back: decided here once for every system, moved only by what it is told and
//! acting through [`Devices`].
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use ducktape_locale::{Both, Phrase};

use crate::choice::Pick;
use crate::feed::{Status, speaker_problem};

const INSTEAD: Both<&str> = Both::new(
    "On the system's speaker: the one you picked isn't there.",
    "고르신 스피커가 없어 시스템 스피커로 듣고 있습니다.",
);

/// What a capture hears of the microphone.
pub enum Captured<'a> {
    /// 20 ms, echo-cancelled, and its level, 0 to 1 (-60 to 0 dBFS).
    Frame(&'a [f32; crate::feed::SOUND_FRAME], f32),
    /// Where the microphone is, and its name.
    Status(Status, Phrase),
}

/// The speaker every voice plays on.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Speaker {
    pub status: Status,
    /// it is the system's own, for the one picked is not there
    pub instead: bool,
}

impl Speaker {
    /// What is wrong with it, in a line, for as long as it holds; empty while nothing is.
    pub fn problem(&self) -> Phrase {
        match &self.status {
            Status::Starting | Status::Live if self.instead => INSTEAD.into(),
            status => speaker_problem(status),
        }
    }
}

/// What a voice hears of its playing.
#[derive(Clone, Debug, PartialEq)]
pub enum Played {
    /// Whether the person speaks.
    Speaking(bool),
    Speaker(Speaker),
    /// This build can no longer decode it: why, in a line.
    Undecoded(String),
}

pub(crate) type Routed = Box<dyn FnOnce(Result<(), Status>) + Send>;

pub(crate) enum Happened {
    /// A capture, a voice or a pick came or went.
    Wanted,
    Routed(Routed),
    DevicesChanged,
    Microphone(u64, Status, Phrase),
    Speaker(u64, Status),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Choice {
    pub(crate) input: Option<String>,
    pub(crate) output: Option<String>,
}

impl Choice {
    pub(crate) fn take(&mut self, pick: Pick) {
        if let Some(input) = pick.input {
            self.input = input;
        }
        if let Some(output) = pick.output {
            self.output = output;
        }
    }
}

/// One opening of a device: the number its news carries and whether any sound went through it.
#[derive(Clone)]
pub(crate) struct Opening {
    pub(crate) number: u64,
    pub(crate) sounded: Arc<AtomicBool>,
}

/// The voice I/O a [`Route`] serves, and the devices it opens for it.
pub(crate) trait Devices {
    /// Closes its device when dropped.
    type Lease;
    fn choice(&self) -> Choice;
    fn captures(&self) -> bool;
    fn plays(&self) -> bool;
    fn microphone(&self, device: Option<String>, opening: Opening) -> Self::Lease;
    fn speaker(&self, device: Option<String>, opening: Opening) -> Self::Lease;
    fn lists_speaker(&self, id: &str) -> bool;
    fn tell_microphone(&self, status: Status, name: Phrase);
    fn tell_speaker(&self, speaker: Speaker);
}

struct Slot<L> {
    opened: Option<(Opening, L)>,
    changed: bool,
    waits: bool,
    denied: bool,
}

impl<L> Default for Slot<L> {
    fn default() -> Self {
        Self {
            opened: None,
            changed: false,
            waits: false,
            denied: false,
        }
    }
}

impl<L> Slot<L> {
    fn opens(&mut self, opening: Opening, lease: L) {
        self.opened = Some((opening, lease));
        self.changed = false;
    }

    fn asks_again(&mut self) {
        self.waits = false;
        self.denied = false;
    }

    fn close(&mut self) {
        self.opened = None;
        self.asks_again();
    }

    fn is(&self, number: u64) -> bool {
        self.opened
            .as_ref()
            .is_some_and(|(opening, _)| opening.number == number)
    }

    fn ended(&mut self, status: &Status) {
        let sounded = self
            .opened
            .take()
            .is_some_and(|(opening, _)| opening.sounded.load(Ordering::Relaxed));
        self.denied = *status == Status::Denied;
        self.waits = !sounded && (self.denied || !self.changed);
    }

    fn devices_changed(&mut self) {
        self.waits = self.denied;
        self.changed = true;
    }
}

pub(crate) struct Route<L> {
    choice: Choice,
    microphone: Slot<L>,
    speaker: Slot<L>,
    on_the_default: bool,
    routed: Vec<Routed>,
    number: u64,
}

impl<L> Default for Route<L> {
    fn default() -> Self {
        Self {
            choice: Choice::default(),
            microphone: Slot::default(),
            speaker: Slot::default(),
            on_the_default: false,
            routed: Vec::new(),
            number: 0,
        }
    }
}

impl<L> Route<L> {
    pub(crate) fn heard(&mut self, on: &impl Devices<Lease = L>, news: Happened) {
        match news {
            Happened::Wanted => {}
            Happened::Routed(told) => {
                self.speaker.close();
                self.on_the_default = false;
                self.routed.push(told);
            }
            Happened::DevicesChanged => {
                self.microphone.devices_changed();
                self.speaker.devices_changed();
                self.returns_to_the_picked(on);
            }
            Happened::Microphone(number, status, name) if self.microphone.is(number) => {
                if ended(&status) {
                    self.microphone.ended(&status);
                }
                on.tell_microphone(status, name);
            }
            Happened::Speaker(number, status) if self.speaker.is(number) => {
                if status == Status::Live {
                    self.tell_routed(Ok(()));
                }
                let mut told = status.clone();
                if ended(&status) {
                    self.speaker.ended(&status);
                    if self.falls_to_the_default(&status) {
                        told = Status::Starting;
                    }
                    if self.speaker.changed {
                        self.returns_to_the_picked(on);
                    }
                    let is_asked_for_again = !self.speaker.waits && !self.on_the_default;
                    if !is_asked_for_again {
                        self.tell_routed(Err(status));
                    }
                }
                on.tell_speaker(Speaker {
                    status: told,
                    instead: self.on_the_default,
                });
            }
            Happened::Microphone(..) | Happened::Speaker(..) => {}
        }
    }

    fn falls_to_the_default(&mut self, status: &Status) -> bool {
        let is_not_there = matches!(status, Status::Gone(_) | Status::NoDevice);
        let was_picked = self.choice.output.is_some() && !self.on_the_default;
        let falls = is_not_there && was_picked;
        if falls {
            self.on_the_default = true;
            self.speaker.waits = false;
        }
        falls
    }

    fn returns_to_the_picked(&mut self, on: &impl Devices<Lease = L>) {
        let picked = self.choice.output.as_deref();
        let is_back = self.on_the_default && picked.is_some_and(|id| on.lists_speaker(id));
        if is_back {
            self.speaker.close();
            self.on_the_default = false;
        }
    }

    fn tell_routed(&mut self, routed: Result<(), Status>) {
        for told in self.routed.drain(..) {
            told(routed.clone());
        }
    }

    /// Opens and closes what `on` now wants.
    pub(crate) fn settle(&mut self, on: &impl Devices<Lease = L>) {
        let choice = on.choice();
        if choice.input != self.choice.input {
            self.microphone.close();
        }
        if choice.output != self.choice.output {
            self.speaker.close();
            self.on_the_default = false;
        }
        self.choice = choice;
        match (on.captures(), self.microphone.opened.is_some()) {
            (true, false) if !self.microphone.waits => {
                let opening = self.opening();
                let lease = on.microphone(self.choice.input.clone(), opening.clone());
                self.microphone.opens(opening, lease);
            }
            (false, true) => {
                self.microphone.close();
                on.tell_microphone(Status::Starting, Phrase::default());
            }
            (false, false) => self.microphone.asks_again(),
            _ => {}
        }
        match (on.plays(), self.speaker.opened.is_some()) {
            (true, false) if !self.speaker.waits => {
                let device = self.choice.output.clone().filter(|_| !self.on_the_default);
                let opening = self.opening();
                let lease = on.speaker(device, opening.clone());
                self.speaker.opens(opening, lease);
            }
            (false, true) => {
                self.speaker.close();
                self.on_the_default = false;
                on.tell_speaker(Speaker::default());
            }
            (false, false) => self.speaker.asks_again(),
            _ => {}
        }
        if !on.plays() {
            self.tell_routed(Ok(()));
        }
    }

    fn opening(&mut self) -> Opening {
        self.number += 1;
        Opening {
            number: self.number,
            sounded: Arc::default(),
        }
    }
}

fn ended(status: &Status) -> bool {
    !matches!(status, Status::Starting | Status::Live)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ducktape_locale::Tongue;
    use std::cell::RefCell;

    #[derive(Default)]
    struct Fake {
        choice: Choice,
        listed: Vec<&'static str>,
        microphones: RefCell<Vec<Opening>>,
        speakers: RefCell<Vec<Opening>>,
        said: RefCell<Vec<String>>,
    }

    impl Fake {
        fn say(&self, what: String) {
            self.said.borrow_mut().push(what);
        }

        fn said(&self) -> Vec<String> {
            self.said.take()
        }
    }

    fn last(opened: &RefCell<Vec<Opening>>, sounded: bool) -> u64 {
        let opened = opened.borrow();
        let last = opened.last().expect("one was opened");
        last.sounded.store(sounded, Ordering::Relaxed);
        last.number
    }

    impl Devices for Fake {
        type Lease = ();

        fn choice(&self) -> Choice {
            self.choice.clone()
        }

        fn captures(&self) -> bool {
            true
        }

        fn plays(&self) -> bool {
            true
        }

        fn microphone(&self, device: Option<String>, opening: Opening) {
            self.say(format!("opens microphone {device:?}"));
            self.microphones.borrow_mut().push(opening);
        }

        fn speaker(&self, device: Option<String>, opening: Opening) {
            self.say(format!("opens speaker {device:?}"));
            self.speakers.borrow_mut().push(opening);
        }

        fn lists_speaker(&self, id: &str) -> bool {
            self.listed.contains(&id)
        }

        fn tell_microphone(&self, status: Status, _: Phrase) {
            self.say(format!("microphone {status:?}"));
        }

        fn tell_speaker(&self, speaker: Speaker) {
            self.say(format!(
                "speaker {:?}: {}",
                speaker.status,
                speaker.problem().of(Tongue::English)
            ));
        }
    }

    fn told(route: &mut Route<()>, on: &Fake, news: Happened) -> Vec<String> {
        route.heard(on, news);
        route.settle(on);
        on.said()
    }

    #[test]
    fn a_lost_microphone_is_told_and_no_other_one_is_ever_taken_for_it() {
        let on = Fake {
            choice: Choice {
                input: Some("headset".into()),
                output: None,
            },
            ..Default::default()
        };
        let mut route = Route::default();
        route.settle(&on);
        on.said();
        let gone = Status::Gone(Phrase::default());
        let told_gone = format!("microphone {gone:?}");
        let lost = Happened::Microphone(last(&on.microphones, true), gone, Phrase::default());
        assert_eq!(
            told(&mut route, &on, lost),
            [told_gone, "opens microphone Some(\"headset\")".into()],
            "one that had sounded is asked for again at once"
        );
        let number = last(&on.microphones, false);
        let missing = Happened::Microphone(number, Status::NoDevice, Phrase::default());
        assert_eq!(told(&mut route, &on, missing), ["microphone NoDevice"]);
        assert!(told(&mut route, &on, Happened::Wanted).is_empty());
        assert_eq!(
            told(&mut route, &on, Happened::DevicesChanged),
            ["opens microphone Some(\"headset\")"]
        );
    }

    #[test]
    fn a_picked_speaker_that_goes_is_said_from_the_first_moment_until_it_is_back() {
        let mut on = Fake {
            choice: Choice {
                input: None,
                output: Some("headset".into()),
            },
            ..Default::default()
        };
        let mut route = Route::default();
        route.settle(&on);
        on.said();
        let live = |on: &Fake| Happened::Speaker(last(&on.speakers, true), Status::Live);
        let news = live(&on);
        assert_eq!(told(&mut route, &on, news), ["speaker Live: "]);
        let gone = Status::Gone(Phrase::as_is("The speaker was disconnected."));
        let news = Happened::Speaker(last(&on.speakers, true), gone);
        assert_eq!(
            told(&mut route, &on, news),
            [
                format!("speaker Starting: {}", INSTEAD.of(Tongue::English)),
                "opens speaker None".into()
            ]
        );
        let news = live(&on);
        assert_eq!(
            told(&mut route, &on, news),
            [format!("speaker Live: {}", INSTEAD.of(Tongue::English))]
        );
        on.listed = vec!["headset"];
        assert_eq!(
            told(&mut route, &on, Happened::DevicesChanged),
            ["opens speaker Some(\"headset\")"]
        );
        let news = live(&on);
        assert_eq!(told(&mut route, &on, news), ["speaker Live: "]);
        assert!(told(&mut route, &on, Happened::DevicesChanged).is_empty());
        let gone = |on: &Fake| {
            let gone = Status::Gone(Phrase::as_is("The speaker was disconnected."));
            Happened::Speaker(last(&on.speakers, true), gone)
        };
        let news = gone(&on);
        assert_eq!(
            told(&mut route, &on, news),
            ["speaker Starting: ", "opens speaker Some(\"headset\")"],
            "it was back before its loss was heard"
        );
        let news = gone(&on);
        assert_eq!(
            told(&mut route, &on, news),
            [
                format!("speaker Starting: {}", INSTEAD.of(Tongue::English)),
                "opens speaker None".into()
            ],
            "nothing came since"
        );
    }

    #[test]
    fn a_device_that_comes_while_an_opening_of_it_fails_is_asked_for_again_once() {
        let headset = Some("headset".to_owned());
        let on = Fake {
            choice: Choice {
                input: headset.clone(),
                output: headset,
            },
            listed: vec!["headset"],
            ..Default::default()
        };
        let mut route = Route::default();
        route.settle(&on);
        on.said();
        let (tell, routed) = std::sync::mpsc::channel();
        let news = Happened::Routed(Box::new(move |result| _ = tell.send(result)));
        assert_eq!(
            told(&mut route, &on, news),
            ["opens speaker Some(\"headset\")"]
        );
        assert!(told(&mut route, &on, Happened::DevicesChanged).is_empty());
        let not_there = |on: &Fake| {
            let number = last(&on.microphones, false);
            Happened::Microphone(number, Status::NoDevice, Phrase::default())
        };
        let news = not_there(&on);
        assert_eq!(
            told(&mut route, &on, news),
            ["microphone NoDevice", "opens microphone Some(\"headset\")"]
        );
        let news = not_there(&on);
        assert_eq!(told(&mut route, &on, news), ["microphone NoDevice"]);
        let not_there = |on: &Fake| Happened::Speaker(last(&on.speakers, false), Status::NoDevice);
        let news = not_there(&on);
        assert_eq!(
            told(&mut route, &on, news),
            ["speaker Starting: ", "opens speaker Some(\"headset\")"]
        );
        assert!(routed.try_recv().is_err(), "not answered while it opens");
        let news = not_there(&on);
        assert_eq!(
            told(&mut route, &on, news),
            [
                format!("speaker Starting: {}", INSTEAD.of(Tongue::English)),
                "opens speaker None".into()
            ],
            "with no change since, the system's own is taken"
        );
        assert_eq!(routed.try_recv(), Ok(Err(Status::NoDevice)));
    }

    #[test]
    fn a_refused_microphone_waits_for_the_person_and_not_for_a_device() {
        let mut on = Fake::default();
        let mut route = Route::default();
        route.settle(&on);
        on.said();
        assert!(told(&mut route, &on, Happened::DevicesChanged).is_empty());
        let number = last(&on.microphones, false);
        let refused = Happened::Microphone(number, Status::Denied, Phrase::default());
        assert_eq!(told(&mut route, &on, refused), ["microphone Denied"]);
        assert!(told(&mut route, &on, Happened::DevicesChanged).is_empty());
        on.choice.input = Some("other".into());
        assert_eq!(
            told(&mut route, &on, Happened::Wanted),
            ["opens microphone Some(\"other\")"]
        );
    }
}
