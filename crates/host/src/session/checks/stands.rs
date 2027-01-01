//! What the page knows of the check, and what follows from it: pure, so that each case can be read and tested alone.
use crate::backend::guard::changing::{AccountKeys, Change};
use crate::contract::{CheckChosen, CheckHere, CheckWay};
use crate::locale::{Phrase, Tongue, Words};

/// How the check stands on this device and for its account, and what its person is in the middle of.
#[derive(Clone, Debug, Default)]
pub(super) struct Stands {
    /// Somebody's account is signed for here.
    pub has_account: bool,
    pub here: CheckHere,
    /// What the account's keys are was asked, and answered or not.
    pub is_read: bool,
    /// `None` until they are read, and where nothing here signs for an account.
    pub keys: Option<AccountKeys>,
    /// Why the keys of the account could not be read.
    pub unread: Option<Phrase>,
    /// What the first question has picked so far, none while it is what the app does by itself.
    pub picked: Option<Pick>,
    /// They picked a way just now: what is left before it counts when they approve is asked next, and then this.
    pub goes_on: Option<Then>,
    /// They want no check here while other devices of theirs have one: asked which of them it ends on.
    pub ends: bool,
    /// This device asked to approve too, and one that does has yet to let it.
    pub is_asked: bool,
    /// What was pressed last is on its way.
    pub is_busy: bool,
    /// Why what was pressed last changed nothing.
    pub error: Option<Phrase>,
}

/// How approving stands for the person, on this device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stage {
    /// No key of theirs asks for them first. `has_a_way_back` says whether another key than this device's does once it is
    /// turned on, so that losing this device isn't the end of their approving.
    Off {
        has_a_way_back: bool,
    },
    On,
    /// Others of their keys do. This device can and isn't one of them.
    Beside,
    /// Others do, and nothing here can.
    Elsewhere,
}

/// What a device does before it takes whoever holds it for its person.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    By(CheckWay),
    Nothing,
}

/// What the page is about now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Shows {
    /// Whether the check ends here alone or everywhere.
    Ends,
    /// Nobody chose yet, on a device that asks as the app is opened: the one question, with what stands picked in it.
    Question(Pick),
    /// The way is chosen, and recovery words come before it counts for approving.
    WordsFirst {
        are_written: bool,
    },
    /// The way is chosen, and one of the keys that approve already has to let this device in.
    LetIn,
    Settings,
}

/// Where the person is once nothing is left to ask.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Then {
    /// Back where the question came up by itself.
    Leaves,
    /// On the page, whose row they pressed.
    Stays,
}

impl Stands {
    /// What was read of the keys before stands for as long as the network is away.
    pub fn takes(&mut self, here: CheckHere, keys: Result<Option<AccountKeys>, Phrase>) {
        self.here = here;
        self.is_read = true;
        match keys {
            Ok(keys) => {
                self.keys = keys;
                self.unread = None;
            }
            Err(why) if self.keys.is_none() => self.unread = Some(why),
            Err(_) => {}
        }
        self.is_asked &= self.stage() != Some(Stage::On);
        self.ends &= self.ends_elsewhere_too();
    }

    /// Nobody has chosen on this device yet, where the app asks as it is opened whether they do or not.
    pub fn is_to_choose(&self) -> bool {
        let asks_at_open = self.here.chosen.at_open.is_some();
        asks_at_open && !self.here.is_chosen && !self.here.ways.is_empty()
    }

    pub fn then(&self) -> Then {
        match self.is_to_choose() {
            true => Then::Leaves,
            false => self.goes_on.unwrap_or(Then::Stays),
        }
    }

    pub fn guards(&self) -> &[identity::Key] {
        let guards = self.keys.as_ref().and_then(|keys| keys.guards.as_deref());
        guards.unwrap_or_default()
    }

    fn all_keys(&self) -> &[identity::Key] {
        self.keys.as_ref().map_or(&[], |keys| &keys.all)
    }

    /// Whether `guard` is this device's: a key it made, though it may have no way to open it now, or the passkey a browser
    /// goes by.
    pub fn is_here(&self, guard: &identity::Key) -> bool {
        self.here.own(&guard.key).is_some() || self.signs_with(guard)
    }

    fn signs_with(&self, guard: &identity::Key) -> bool {
        self.here.signs_with(&guard.key, is_a_passkey(guard))
    }

    /// Whether words on paper hold `key`, as they said themselves: a name alone says nothing.
    pub fn is_words(&self, key: &identity::Key) -> bool {
        let words = self.keys.as_ref().map(|keys| &keys.words);
        words.is_some_and(|words| words.contains(&key.key))
    }

    /// Whether words on paper are one of the keys that let a device in.
    pub fn words_let_in(&self) -> bool {
        self.guards().iter().any(|guard| self.is_words(guard))
    }

    /// Whether the keys here may change: a key that this device has for its person stays as it is until the network says
    /// what it does there.
    pub fn may_change(&self) -> bool {
        self.unread.is_none() || self.here.keys.is_empty()
    }

    /// That their computers approve for them, and no more once approving asks for them.
    pub fn a_computer_votes(&self) -> bool {
        self.keys.as_ref().is_some_and(|keys| keys.a_computer_votes)
    }

    /// The keys on other devices that approve, each by what the account calls it. Words on paper are no device.
    pub fn others(&self, t: Tongue) -> Vec<Words> {
        let numbered = self.guards().iter().enumerate();
        let others = numbered.filter(|(_, guard)| !self.is_here(guard) && !self.is_words(guard));
        others
            .map(|(index, guard)| super::words::device(t, index, guard))
            .collect()
    }

    /// Whether a device of theirs beside this one approves.
    pub fn has_others(&self) -> bool {
        let mut guards = self.guards().iter();
        guards.any(|guard| !self.is_here(guard) && !self.is_words(guard))
    }

    /// The ways this device has of checking its person. A passkey is one only where their account has one.
    pub fn ways(&self) -> Vec<CheckWay> {
        let has_a_passkey = self.all_keys().iter().any(is_a_passkey);
        let ways = self.here.ways.iter().copied();
        ways.filter(|way| *way != CheckWay::Passkey || has_a_passkey)
            .collect()
    }

    /// Whether a face or a finger is one of the ways here, and which.
    pub fn by_the_body(&self) -> Option<CheckWay> {
        let mut ways = self.here.ways.iter().copied();
        ways.find(|way| matches!(way, CheckWay::Face | CheckWay::Finger))
    }

    /// Whether the passcode opens the key of this device that approves. `None` where it has none of its own that does.
    fn own_takes_the_passcode(&self) -> Option<bool> {
        let mut own = self.guards().iter();
        let own = own.find_map(|guard| self.here.own(&guard.key).filter(|own| own.opens));
        own.map(|own| own.by_passcode)
    }

    /// Whether the passcode approves here. What the key takes counts, where there is one: a choice whose key never got to
    /// the account changed nothing.
    pub fn passcode_approves(&self) -> bool {
        let own = self.own_takes_the_passcode();
        own.unwrap_or(self.here.chosen.passcode_approves)
    }

    /// What this device asks for now, as it is opened or as they approve.
    pub fn now(&self) -> Pick {
        let asks = self.here.chosen.at_open == Some(true) || self.stage() == Some(Stage::On);
        let has_a_face_alone = self.own_takes_the_passcode() == Some(false);
        let ways = self.ways().into_iter();
        let ways: Vec<_> = ways
            .filter(|way| *way != CheckWay::Passcode || !has_a_face_alone)
            .collect();
        match ways.first() {
            Some(first) if asks => {
                let chosen = self.here.chosen.way;
                Pick::By(match ways.contains(&chosen) {
                    true => chosen,
                    false => *first,
                })
            }
            _ => Pick::Nothing,
        }
    }

    pub fn shows(&self) -> Shows {
        if self.ends {
            return Shows::Ends;
        }
        if self.is_to_choose() {
            let first = Pick::By(self.here.chosen.way);
            return Shows::Question(self.picked.unwrap_or(first));
        }
        match self.stage() {
            Some(Stage::Off { has_a_way_back }) if self.goes_on.is_some() => Shows::WordsFirst {
                are_written: has_a_way_back,
            },
            Some(Stage::Beside) if self.goes_on.is_some() => Shows::LetIn,
            _ => Shows::Settings,
        }
    }

    /// Whether something is left before what they picked counts as they approve.
    pub fn is_left(&self) -> bool {
        matches!(self.stage(), Some(Stage::Off { .. } | Stage::Beside))
    }

    /// Whether a way that is picked here does anything: as the app is opened, or as they approve.
    pub fn a_way_counts(&self) -> bool {
        self.here.chosen.at_open.is_some() || self.stage().is_some()
    }

    /// `None` where nobody is there to approve as, until it is read, and where the network's identity has no such keys.
    pub fn stage(&self) -> Option<Stage> {
        let guards = self.keys.as_ref()?.guards.as_deref()?;
        let ways = self.ways();
        if guards.is_empty() {
            return Some(self.off(&ways));
        }
        let is_one = guards.iter().any(|guard| self.signs_with(guard));
        let makes_a_key = ways.iter().any(|way| *way != CheckWay::Passkey);
        Some(match (is_one, makes_a_key) {
            (true, _) => Stage::On,
            (false, true) => Stage::Beside,
            (false, false) => Stage::Elsewhere,
        })
    }

    /// A browser checks its person by a passkey of the account alone, which is then no way back from itself.
    fn off(&self, ways: &[CheckWay]) -> Stage {
        let signs_itself = usize::from(ways.contains(&CheckWay::Passkey));
        Stage::Off {
            has_a_way_back: self.ways_back().len() > signs_itself,
        }
    }

    /// The keys of the account that ask for its person without this device: their recovery words and passkeys.
    fn ways_back(&self) -> Vec<Vec<u8>> {
        let keys = self.all_keys().iter();
        keys.filter(|key| is_a_passkey(key) || self.is_words(key))
            .map(|key| key.key.clone())
            .collect()
    }

    /// Whether a way that is picked now is the first there is, and what else it wants before it counts is asked next.
    pub fn is_new(&self) -> bool {
        self.is_to_choose() || self.now() == Pick::Nothing
    }

    /// Whether the check counts as they approve, too, at once with `picked` in the first question.
    pub fn asks_as_they_approve(&self, picked: Pick) -> bool {
        picked != Pick::Nothing && self.joins() != Change::Nothing
    }

    /// What picking `way` changes: the choice, and the keys. The first question has the passcode approve too, whatever a
    /// key from before it took: that is what it says.
    pub fn by(&self, way: CheckWay) -> (CheckChosen, Change) {
        let (is_first, is_new) = (self.is_to_choose(), self.is_new());
        let by_passcode = is_first || way == CheckWay::Passcode || self.passcode_approves();
        let chosen = CheckChosen {
            way,
            passcode_approves: by_passcode,
            at_open: self.here.chosen.at_open.map(|asks| asks || is_new),
        };
        let keys = match self.stage() {
            Some(Stage::On) => self.opened_by(by_passcode),
            _ if is_new => self.joins(),
            _ => Change::Nothing,
        };
        (chosen, keys)
    }

    /// That approving asks for its person from now on, where nothing is left to do before that.
    pub fn joins(&self) -> Change {
        match self.stage() {
            Some(Stage::Off {
                has_a_way_back: true,
            }) => Change::Joins {
                beside: self.ways_back(),
            },
            _ => Change::Nothing,
        }
    }

    /// What has the passcode open the key that approves here, or not any more.
    pub fn opened_by(&self, by_passcode: bool) -> Change {
        match self.own_takes_the_passcode() {
            Some(takes) if takes != by_passcode => Change::Swaps,
            _ => Change::Nothing,
        }
    }

    /// Whether ending the check here leaves it standing on another device.
    pub fn ends_elsewhere_too(&self) -> bool {
        self.stage() == Some(Stage::On) && self.has_others()
    }

    /// What ending the check changes, here and with `everywhere` on each device that approves.
    pub fn ending(&self, everywhere: bool) -> (CheckChosen, Change) {
        let chosen = CheckChosen {
            at_open: self.here.chosen.at_open.map(|_| false),
            ..self.here.chosen.clone()
        };
        let guards = self.guards().iter();
        let ending = guards.filter(|guard| everywhere || self.is_here(guard));
        let ending = ending.map(|guard| guard.key.clone()).collect();
        let keys = match self.stage() {
            Some(Stage::On) => Change::Ends(ending),
            _ => Change::Nothing,
        };
        (chosen, keys)
    }
}

pub(super) fn is_a_passkey(key: &identity::Key) -> bool {
    identity::is_a_passkey(key.scheme, key.label.as_deref())
}
