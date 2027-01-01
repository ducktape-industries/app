//! What the page says and offers, in the order both shells draw it. They decide nothing: each draws the few kinds of piece
//! there are its own way and hands a press back as it is.
use super::stands::{Pick, Shows, Stage, Stands, is_a_passkey};
use super::words;
use crate::contract::CheckWay;
use crate::locale::{Tongue, Words};

/// What a press on the page asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Picks(Pick),
    /// On from the first question, with what stands picked in it.
    GoesOn,
    /// Nothing more now: what is left stands on the settings.
    Later,
    AtOpen(bool),
    Approving(bool),
    PasscodeToo(bool),
    /// The app's page that makes recovery words.
    MakesWords,
    /// The app's page where recovery words are typed.
    TypesWords,
    /// Another device of theirs is asked to let this one approve too.
    AsksThere,
    EndsEverywhere,
    EndsHere,
    KeepsChecking,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drawn {
    /// One thing asked over the whole page, and what it is about.
    pub asks: Option<(Words, Words)>,
    pub pieces: Vec<Piece>,
    /// What stands at the foot of the page, what goes on first.
    pub foot: Vec<Button>,
    pub foot_note: Option<Words>,
    /// What was pressed last is still on its way, and no other press does anything.
    pub is_busy: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    Loading(Words),
    Head(Words),
    Note(Words),
    /// Why the last press did nothing, or what could not be read.
    Wrong(Words),
    Ways(Ways),
    Row(Row),
}

/// The ways to check, of which one is on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ways {
    pub label: Words,
    pub ways: Vec<Way>,
    /// Each in a frame of its own, as the one thing that is asked.
    pub are_framed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Way {
    pub id: &'static str,
    pub icon: &'static str,
    pub title: Words,
    pub about: Option<Words>,
    pub is_on: bool,
    /// `None` where nothing may be changed now.
    pub press: Option<Press>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub id: String,
    pub icon: &'static str,
    pub title: Words,
    pub lines: Vec<Words>,
    pub does: Does,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Does {
    Nothing,
    Switches {
        is_on: bool,
        press: Option<Press>,
    },
    /// The whole row goes on to something.
    Leads(Press),
    Says(Words),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Button {
    pub id: &'static str,
    pub label: Words,
    pub press: Option<Press>,
    pub is_main: bool,
}

const PHONE: &str = "icons/smartphone.svg";
const STAMP: &str = "icons/stamp.svg";
const PAPER: &str = "icons/file-text.svg";
const LOCK: &str = "icons/lock.svg";
const KEY: &str = "icons/key-round.svg";
const NO_CHECK: &str = "icons/circle-off.svg";

pub(super) fn drawn(stands: &Stands, t: Tongue) -> Drawn {
    let page = Page { stands, t };
    match stands.shows() {
        Shows::Ends => page.ends(),
        Shows::Question(picked) => page.question(picked),
        Shows::WordsFirst { are_written } => page.words_first(are_written),
        Shows::LetIn => page.let_in_first(),
        Shows::Settings => Drawn {
            asks: None,
            pieces: page.settings(),
            foot: Vec::new(),
            foot_note: None,
            is_busy: stands.is_busy,
        },
    }
}

#[derive(Clone, Copy)]
struct Page<'a> {
    stands: &'a Stands,
    t: Tongue,
}

impl Page<'_> {
    /// What this device is called in a sentence.
    fn device(self) -> Words {
        words::kind(self.t, &self.stands.here.device)
    }

    fn passcode(self) -> Words {
        words::passcode(self.t, self.device().as_str())
    }

    /// What is asked for here, as a sentence names it.
    fn check(self) -> Words {
        let way = match self.stands.now() {
            Pick::By(way) => way,
            Pick::Nothing => self.stands.here.chosen.way,
        };
        words::check(self.t, way, self.device().as_str())
    }

    fn may(self, press: Press) -> Option<Press> {
        self.stands.may_change().then_some(press)
    }

    fn wrong(self) -> Option<Piece> {
        let stands = self.stands;
        let why = stands.error.as_ref().or(stands.unread.as_ref())?;
        Some(Piece::Wrong(why.said(self.t)))
    }

    fn ways(self, on: Pick, are_framed: bool, label: Words) -> Piece {
        let ways = self.stands.ways().into_iter().map(Pick::By);
        let ways = ways.chain([Pick::Nothing]).map(|pick| Way {
            id: slug(pick),
            icon: glyph(pick),
            title: words::way(self.t, pick, self.device().as_str()),
            about: match pick {
                // what it costs stands under the question, once for all of them
                Pick::By(CheckWay::Passcode) if are_framed => {
                    let body = self.stands.by_the_body();
                    body.map(|body| words::never_used(self.t, body))
                }
                pick => words::about_way(self.t, pick, self.stands),
            },
            is_on: pick == on,
            press: self.may(Press::Picks(pick)),
        });
        Piece::Ways(Ways {
            label,
            ways: ways.collect(),
            are_framed,
        })
    }

    fn question(self, picked: Pick) -> Drawn {
        let t = self.t;
        let passcode = self.passcode();
        let can_be_changed = self.stands.by_the_body().map(|body| match body {
            CheckWay::Finger => say!(t, whoever_knows_it_approves_or_finger_alone, passcode),
            _ => say!(t, whoever_knows_it_approves_or_face_alone, passcode),
        });
        let turns_on = self.stands.asks_as_they_approve(picked);
        let pieces = [Some(self.ways(picked, true, say!(t, how_should_it_check)))]
            .into_iter()
            .chain([can_be_changed.map(Piece::Note)])
            .chain([self.computers_stop().filter(|_| turns_on)])
            .chain([self.wrong()]);
        Drawn {
            asks: Some((
                say!(t, how_should_it_check),
                say!(t, it_checks_as_you_open_and_approve),
            )),
            pieces: pieces.flatten().collect(),
            foot: vec![Button {
                id: "go-on",
                label: say!(t, continue_on),
                press: self.may(Press::GoesOn),
                is_main: true,
            }],
            foot_note: None,
            is_busy: self.stands.is_busy || !self.stands.is_read,
        }
    }

    fn later(self) -> Button {
        Button {
            id: "later",
            label: say!(self.t, not_now),
            press: Some(Press::Later),
            is_main: false,
        }
    }

    fn words_first(self, are_written: bool) -> Drawn {
        let t = self.t;
        let device = self.device();
        let (title, about) = match are_written {
            false => (
                say!(t, write_down_your_recovery_words),
                say!(t, words_let_you_approve_again, device),
            ),
            true => (
                say!(t, check_as_you_approve_too),
                say!(t, words_are_there_if_you_lose_it, device),
            ),
        };
        let goes_on = match are_written {
            false => Button {
                id: "make-words",
                label: say!(t, make_recovery_words),
                press: Some(Press::MakesWords),
                is_main: true,
            },
            true => Button {
                id: "turn-on",
                label: say!(t, check_as_i_approve),
                press: self.may(Press::Approving(true)),
                is_main: true,
            },
        };
        let until_then = match self.stands.here.chosen.at_open {
            Some(true) => say!(t, until_then_as_you_open),
            _ => say!(t, until_then_nothing_checks),
        };
        let pieces = [self.computers_stop(), self.wrong()];
        Drawn {
            asks: Some((title, about)),
            pieces: pieces.into_iter().flatten().collect(),
            foot: vec![goes_on, self.later()],
            foot_note: Some(until_then),
            is_busy: self.stands.is_busy,
        }
    }

    fn let_in_first(self) -> Drawn {
        let device = self.device();
        let pieces = self.lets_in().into_iter().chain(self.wrong());
        Drawn {
            asks: Some((say!(self.t, approve_here_too, device), self.let_in_by())),
            pieces: pieces.collect(),
            foot: vec![self.later()],
            foot_note: None,
            is_busy: self.stands.is_busy,
        }
    }

    /// Whether the check ends here alone or everywhere, where another device of theirs has one.
    fn ends(self) -> Drawn {
        let t = self.t;
        let device = self.device();
        let others = Words::joined(self.stands.others(t), ", ");
        let check = self.check();
        let everywhere = Row {
            id: "ends-everywhere".into(),
            icon: NO_CHECK,
            title: say!(t, turn_off_on_every_device),
            lines: vec![say!(t, no_device_asks)],
            does: Does::Leads(Press::EndsEverywhere),
        };
        let here = Row {
            id: "ends-here".into(),
            icon: PHONE,
            title: say!(t, turn_off_here_only, device),
            lines: vec![say!(t, you_approve_on, others = others.clone())],
            does: Does::Leads(Press::EndsHere),
        };
        let pieces = [everywhere, here].map(Piece::Row).into_iter();
        Drawn {
            asks: Some((
                say!(t, turn_the_check_off),
                say!(t, others_check_too, others, check),
            )),
            pieces: pieces.chain(self.wrong()).collect(),
            foot: vec![Button {
                id: "keep",
                label: say!(t, cancel),
                press: Some(Press::KeepsChecking),
                is_main: false,
            }],
            foot_note: None,
            is_busy: self.stands.is_busy,
        }
    }

    /// That their computers approve for them no more once the check counts as they approve, as long as it doesn't.
    fn computers_stop(self) -> Option<Piece> {
        let is_off = matches!(self.stands.stage(), Some(Stage::Off { .. }));
        let stops = is_off && self.stands.a_computer_votes();
        stops.then(|| Piece::Note(say!(self.t, your_computers_can_approve_now)))
    }

    fn let_in_by(self) -> Words {
        let (check, device) = (self.check(), self.device());
        match (self.stands.words_let_in(), self.stands.has_others()) {
            (true, true) => say!(self.t, once_a_device_or_words_let_it, check, device),
            (true, false) => say!(self.t, once_words_let_it, check, device),
            (false, _) => say!(self.t, once_a_device_lets_it, check, device),
        }
    }

    /// What lets this device approve too: a device that does, and the recovery words where they are one of the keys.
    fn lets_in(self) -> Vec<Piece> {
        let t = self.t;
        let is_asked = self.stands.is_asked;
        let others = self.stands.others(t);
        let by_a_device = (!others.is_empty()).then(|| {
            let (title, about) = match others.as_slice() {
                [device] => {
                    let about = match is_asked {
                        false => say!(t, a_request_comes_there),
                        true => say!(t, approve_it_there),
                    };
                    (say!(t, allow_on_device, device = device.clone()), about)
                }
                others => {
                    let about = match is_asked {
                        false => Words::joined(others.iter().cloned(), ", "),
                        true => say!(t, approve_it_with_one_of_these),
                    };
                    (say!(t, allow_on_another_device), about)
                }
            };
            Row {
                id: "asks-there".into(),
                icon: PHONE,
                title,
                lines: vec![about],
                does: match is_asked {
                    false => Does::Leads(Press::AsksThere),
                    true => Does::Nothing,
                },
            }
        });
        let by_words = self.stands.words_let_in().then(|| Row {
            id: "type-words".into(),
            icon: PAPER,
            title: say!(t, type_recovery_words),
            lines: Vec::new(),
            does: Does::Leads(Press::TypesWords),
        });
        let rows = by_a_device.into_iter().chain(by_words);
        rows.map(Piece::Row).collect()
    }

    fn settings(self) -> Vec<Piece> {
        let t = self.t;
        if !self.stands.is_read {
            return vec![Piece::Loading(say!(t, reading_how_it_checks))];
        }
        let can_check = !self.stands.ways().is_empty() && self.stands.a_way_counts();
        let mut pieces = Vec::new();
        if can_check && self.stands.stage() != Some(Stage::Elsewhere) {
            let device = self.device();
            pieces.push(Piece::Head(say!(t, on_this_kind_of_device, device)));
            pieces.push(self.ways(self.stands.now(), false, say!(t, check_its_you)));
            pieces.extend(self.wrong());
            pieces.extend(self.when());
        } else {
            pieces.extend(self.nothing_here().map(Piece::Note));
            pieces.extend(self.wrong());
        }
        pieces.extend(self.guards());
        pieces
    }

    /// Why there is nothing to choose here. None where the account's keys were not read, which says itself why.
    fn nothing_here(self) -> Option<Words> {
        let (t, device) = (self.t, self.device());
        let stands = self.stands;
        Some(match stands.has_others() {
            _ if stands.here.wants_passcode => say!(t, give_it_a_passcode_first, device),
            true => say!(t, nothing_here_can_check),
            false if stands.ways().is_empty() => say!(t, turn_it_on_elsewhere),
            false if !stands.has_account => say!(t, open_a_network_to_choose),
            false if stands.unread.is_some() => return None,
            false => say!(t, this_network_checks_nobody),
        })
    }

    /// When the way that is on counts. Without one there is no when, and in a browser, which has no lock of its own, it
    /// counts as they approve.
    fn when(self) -> Vec<Piece> {
        let t = self.t;
        let stands = self.stands;
        let is_a_browser = stands.ways() == [CheckWay::Passkey];
        if stands.now() == Pick::Nothing || is_a_browser {
            return match stands.stage() {
                Some(Stage::Beside) => self.let_in(),
                _ => self.computers_stop().into_iter().collect(),
            };
        }
        let mut pieces = vec![Piece::Head(say!(t, when_to_check))];
        pieces.extend(stands.here.chosen.at_open.map(|asks| {
            Piece::Row(Row {
                id: "at-open".into(),
                icon: PHONE,
                title: say!(t, as_you_open_ducktape),
                lines: vec![say!(t, calls_and_replies_ask_nobody)],
                does: Does::Switches {
                    is_on: asks,
                    press: self.may(Press::AtOpen(!asks)),
                },
            })
        }));
        match stands.stage() {
            None if stands.has_account && stands.unread.is_none() => {
                pieces.push(Piece::Note(say!(t, this_network_checks_nobody)));
            }
            None => {}
            Some(Stage::Off { has_a_way_back }) => {
                let press = has_a_way_back.then_some(Press::Approving(true));
                pieces.push(self.approving(false, press));
                pieces.extend((!has_a_way_back).then(|| self.way_back()));
            }
            Some(Stage::On) => {
                pieces.push(self.approving(true, Some(Press::Approving(false))));
                pieces.extend(self.by_the_passcode_too());
            }
            Some(Stage::Beside | Stage::Elsewhere) => pieces.extend(self.let_in()),
        }
        pieces.push(Piece::Note(say!(t, once_holds_a_while)));
        pieces
    }

    /// That other devices approve and this one doesn't yet, and what lets it.
    fn let_in(self) -> Vec<Piece> {
        let device = self.device();
        let title = Piece::Row(Row {
            id: "let-in".into(),
            icon: STAMP,
            title: say!(self.t, approve_here_too, device),
            lines: vec![self.let_in_by()],
            does: Does::Nothing,
        });
        [title].into_iter().chain(self.lets_in()).collect()
    }

    fn approving(self, is_on: bool, press: Option<Press>) -> Piece {
        let t = self.t;
        let stops = !is_on && self.stands.a_computer_votes();
        let about = [say!(t, what_asks_as_you_approve)].into_iter();
        let about = about.chain(stops.then(|| say!(t, your_computers_can_approve_now)));
        Piece::Row(Row {
            id: "approving".into(),
            icon: STAMP,
            title: say!(t, as_you_approve),
            lines: about.collect(),
            does: Does::Switches {
                is_on,
                press: press.and_then(|press| self.may(press)),
            },
        })
    }

    /// Whether the passcode approves beside a face or a finger.
    fn by_the_passcode_too(self) -> Option<Piece> {
        let t = self.t;
        let about = match self.stands.now() {
            Pick::By(CheckWay::Face) => say!(t, off_only_your_face_approves),
            Pick::By(CheckWay::Finger) => say!(t, off_only_your_fingerprint_approves),
            _ => return None,
        };
        let has_a_passcode = self.stands.here.ways.contains(&CheckWay::Passcode);
        let is_on = self.stands.passcode_approves();
        let title = match self.stands.here.device.as_str() {
            "Mac" => say!(t, approve_with_the_password_too),
            _ => say!(t, approve_with_the_passcode_too),
        };
        has_a_passcode.then(|| {
            Piece::Row(Row {
                id: "passcode-too".into(),
                icon: LOCK,
                title,
                lines: vec![about],
                does: Does::Switches {
                    is_on,
                    press: self.may(Press::PasscodeToo(!is_on)),
                },
            })
        })
    }

    fn way_back(self) -> Piece {
        let t = self.t;
        Piece::Row(Row {
            id: "make-words".into(),
            icon: PAPER,
            title: say!(t, make_recovery_words),
            lines: vec![say!(t, write_these_down_first)],
            does: Does::Leads(Press::MakesWords),
        })
    }

    fn guards(self) -> Vec<Piece> {
        let t = self.t;
        let guards = self.stands.guards();
        let head = Piece::Head(say!(t, these_approve_as_you));
        let head = (!guards.is_empty()).then_some(head);
        let rows = guards.iter().enumerate().map(|(index, guard)| {
            let is_words = self.stands.is_words(guard);
            let title = match guard.label.as_deref() {
                None | Some(identity::RECOVERY_KEY_LABEL) if is_words => say!(t, recovery_words),
                _ => words::device(t, index, guard),
            };
            Piece::Row(Row {
                id: abi::hex(&guard.key),
                icon: match guard.label.as_deref() {
                    _ if is_words => PAPER,
                    _ if is_a_passkey(guard) => KEY,
                    Some(label) if label.contains("Mac") => "icons/laptop.svg",
                    _ => PHONE,
                },
                title,
                lines: Vec::new(),
                does: match self.stands.is_here(guard) {
                    true => Does::Says(say!(t, this_very_device)),
                    false => Does::Nothing,
                },
            })
        });
        head.into_iter().chain(rows).collect()
    }
}

fn glyph(pick: Pick) -> &'static str {
    match pick {
        Pick::By(CheckWay::Face) => "icons/scan-face.svg",
        Pick::By(CheckWay::Finger) => "icons/fingerprint-pattern.svg",
        Pick::By(CheckWay::Passcode) => LOCK,
        Pick::By(CheckWay::Passkey) => KEY,
        Pick::Nothing => NO_CHECK,
    }
}

fn slug(pick: Pick) -> &'static str {
    match pick {
        Pick::By(CheckWay::Face) => "face",
        Pick::By(CheckWay::Finger) => "finger",
        Pick::By(CheckWay::Passcode) => "passcode",
        Pick::By(CheckWay::Passkey) => "passkey",
        Pick::Nothing => "nothing",
    }
}
