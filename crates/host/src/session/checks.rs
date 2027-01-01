//! The app's own page about its person: how this device checks who holds it, when, and which keys of their account sign
//! only then. Everything about it is the device's (`contract::PersonKeys`) or the account's (identity's guards), so no
//! view has such a page, and what stands on it is the same on every device: a shell draws what [`Checks::drawn`] answers
//! and hands a press back. It is also the one question that whoever has not chosen yet is asked.
use gpui_kit::{App, Context, Entity, EventEmitter, Subscription, Task};

use super::{Account, Standing, on_runtime, spawn_on_runtime};
use crate::backend::guard;
use crate::backend::guard::changing::{AccountKeys, At, Change, change};
use crate::contract::{CheckChosen, CheckHere};
use crate::locale::{Phrase, Tongue};
use crate::runtime::pages;

mod drawn;
mod stands;
#[cfg(test)]
mod tests;
mod words;

pub use drawn::{Button, Does, Drawn, Piece, Press, Row, Way, Ways};
pub use stands::Pick;
use stands::{Shows, Stands, Then};

pub struct Checks {
    account: Entity<Account>,
    /// Whose keys these are, and the node that says so: moved from one to another, all of it is read again.
    of: Option<(String, u64)>,
    stands: Stands,
    acting: Option<Task<()>>,
    reading: Option<Task<()>>,
    /// Something moved since the reading that is under way began.
    is_stale: bool,
    _hears_the_account: Option<Task<()>>,
    _hears_the_device: Task<()>,
    _follows: Subscription,
}

pub enum ChecksEvent {
    /// Nothing is left to ask: back to where the question came up by itself.
    Leaves,
    /// Another page of the app's own, by its key.
    Opens(&'static str),
}

impl EventEmitter<ChecksEvent> for Checks {}

/// What one reading found. The device and the account are read together, so that what stands on the page is of one moment.
struct Found {
    here: CheckHere,
    keys: Result<Option<AccountKeys>, Phrase>,
}

async fn find(at: Option<At>) -> Found {
    Found {
        here: guard::here(at.as_ref().map(At::whose)).await,
        keys: match &at {
            Some(at) => at.keys().await.map(Some),
            None => Ok(None),
        },
    }
}

impl Checks {
    pub fn new(account: Entity<Account>, cx: &mut Context<Self>) -> Self {
        let _follows = cx.observe(&account, |this, _, cx| this.account_moved(cx));
        let mut moved = guard::follow();
        let _hears_the_device = cx.spawn(async move |this, cx| {
            while moved.changed().await.is_ok() {
                if this.update(cx, |this, cx| this.reads_again(cx)).is_err() {
                    return;
                }
            }
        });
        let mut this = Self {
            account,
            of: None,
            stands: Stands::default(),
            acting: None,
            reading: None,
            is_stale: false,
            _hears_the_account: None,
            _hears_the_device,
            _follows,
        };
        this.starts(cx);
        this
    }

    pub fn drawn(&self, t: Tongue) -> Drawn {
        drawn::drawn(&self.stands, t)
    }

    /// The account these keys are of: none without one, none before a network is in hand to ask about it, and none for a
    /// guest, whose keys are on their own network.
    fn at(&self, cx: &App) -> Option<At> {
        let account = self.account.read(cx);
        let is_theirs_here = !account.network().is_empty() && !account.is_guest();
        match account.get().standing() {
            Standing::Account(number, _) if is_theirs_here => Some(At {
                client: account.client(),
                seat: account.seat().clone(),
                account: number,
            }),
            _ => None,
        }
    }

    fn account_moved(&mut self, cx: &mut Context<Self>) {
        let at = self.at(cx);
        if self.of != at.as_ref().map(whose) {
            self.starts(cx);
        }
    }

    /// Reads it all as for the first time, and hears of what changes it from then on.
    fn starts(&mut self, cx: &mut Context<Self>) {
        let at = self.at(cx);
        self.of = at.as_ref().map(whose);
        self.stands = Stands {
            has_account: at.is_some(),
            ..Stands::default()
        };
        self.acting = None;
        self._hears_the_account = at.clone().map(|at| {
            let (tells, moved) = async_channel::bounded(1);
            cx.spawn(async move |this, cx| {
                let hears = async {
                    while moved.recv().await.is_ok() {
                        if this.update(cx, |this, cx| this.reads_again(cx)).is_err() {
                            return;
                        }
                    }
                };
                futures::join!(on_runtime(at.follow(tells)), hears);
            })
        });
        // the device answers at once, and the question it asks doesn't wait for the network to stand there
        let here = async move { guard::here(at.as_ref().map(At::whose)).await };
        self.reading = Some(spawn_on_runtime(cx, here, |this, here, cx| {
            this.stands.here = here;
            this.reading = None;
            this.reads_again(cx);
            cx.notify();
        }));
    }

    fn reads_again(&mut self, cx: &mut Context<Self>) {
        if self.acting.is_some() || self.reading.is_some() {
            self.is_stale = true;
            return;
        }
        self.is_stale = false;
        let found = find(self.at(cx));
        self.reading = Some(spawn_on_runtime(cx, found, |this, found, cx| {
            this.reading = None;
            this.takes(found, cx);
        }));
    }

    fn takes(&mut self, found: Found, cx: &mut Context<Self>) {
        self.stands.takes(found.here, found.keys);
        if self.stands.goes_on.is_some() && !self.stands.is_left() {
            self.asks_no_further(cx);
        }
        if self.is_stale {
            self.reads_again(cx);
        }
        cx.notify();
    }

    /// One that comes while another is on its way does nothing.
    pub fn press(&mut self, press: Press, cx: &mut Context<Self>) {
        if self.acting.is_some() {
            return;
        }
        let stands = &mut self.stands;
        match press {
            Press::Picks(pick) if stands.is_to_choose() => {
                stands.picked = Some(pick);
                cx.notify();
            }
            Press::Picks(pick) if pick != stands.now() => self.checks_by(pick, cx),
            Press::Picks(_) => {}
            Press::GoesOn => {
                if let Shows::Question(pick) = stands.shows() {
                    self.checks_by(pick, cx);
                }
            }
            Press::Later => {
                self.asks_no_further(cx);
                cx.notify();
            }
            Press::AtOpen(asks) => {
                let chosen = CheckChosen {
                    at_open: Some(asks),
                    ..stands.here.chosen.clone()
                };
                self.changes(chosen, Change::Nothing, None, cx);
            }
            Press::Approving(true) => {
                let (chosen, keys) = (stands.here.chosen.clone(), stands.joins());
                let goes_on = stands.goes_on;
                self.changes(chosen, keys, goes_on, cx);
            }
            Press::Approving(false) => {
                let (chosen, (_, keys)) = (stands.here.chosen.clone(), stands.ending(true));
                self.changes(chosen, keys, None, cx);
            }
            Press::PasscodeToo(approves) => {
                let chosen = CheckChosen {
                    passcode_approves: approves,
                    ..stands.here.chosen.clone()
                };
                let keys = stands.opened_by(approves);
                self.changes(chosen, keys, None, cx);
            }
            Press::MakesWords => cx.emit(ChecksEvent::Opens(pages::RECOVERY_WORDS.key)),
            Press::TypesWords => cx.emit(ChecksEvent::Opens(pages::APPROVE_HERE)),
            Press::AsksThere => self.asks_there(cx),
            Press::EndsEverywhere => self.checks_no_more(true, cx),
            Press::EndsHere => self.checks_no_more(false, cx),
            Press::KeepsChecking => {
                stands.ends = false;
                cx.notify();
            }
        }
    }

    fn checks_by(&mut self, pick: Pick, cx: &mut Context<Self>) {
        match pick {
            Pick::By(way) => {
                let is_new = self.stands.is_new();
                let (chosen, keys) = self.stands.by(way);
                let goes_on = is_new.then(|| self.stands.then());
                self.changes(chosen, keys, goes_on, cx);
            }
            Pick::Nothing if self.stands.ends_elsewhere_too() => {
                self.stands.ends = true;
                self.stands.error = None;
                cx.notify();
            }
            Pick::Nothing => self.checks_no_more(true, cx),
        }
    }

    fn checks_no_more(&mut self, everywhere: bool, cx: &mut Context<Self>) {
        let (chosen, keys) = self.stands.ending(everywhere);
        self.changes(chosen, keys, None, cx);
    }

    /// Changes both, and once that is so, asks for what is left before it counts as they approve, where the way is new
    /// (`goes_on`).
    fn changes(
        &mut self,
        chosen: CheckChosen,
        keys: Change,
        goes_on: Option<Then>,
        cx: &mut Context<Self>,
    ) {
        let at = self.at(cx);
        let then = self.stands.then();
        let changes = async move { change(at.as_ref(), chosen, keys).await };
        let landed = move |this: &mut Self, cx: &mut Context<Self>| {
            this.stands.ends = false;
            this.stands.picked = None;
            // where nothing goes on, this leaves from where it was asked
            this.stands.goes_on = Some(goes_on.unwrap_or(then));
            if goes_on.is_none() || !this.stands.is_left() {
                this.asks_no_further(cx);
            }
        };
        self.acts(changes, landed, cx);
    }

    fn asks_there(&mut self, cx: &mut Context<Self>) {
        let at = self.at(cx);
        let asks = async move {
            match at {
                Some(at) => at.asks_to_join().await,
                None => Ok(()),
            }
        };
        self.acts(asks, |this, _| this.stands.is_asked = true, cx);
    }

    /// Runs `work`, and keeps the page as it is until what came of it is read.
    fn acts(
        &mut self,
        work: impl Future<Output = Result<(), Phrase>> + 'static,
        landed: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let at = self.at(cx);
        let work = async move {
            let done = work.await;
            (done, find(at).await)
        };
        // what it would say is from before this
        self.reading = None;
        self.is_stale = false;
        self.stands.error = None;
        self.stands.is_busy = true;
        self.acting = Some(spawn_on_runtime(cx, work, |this, (done, found), cx| {
            this.acting = None;
            this.stands.is_busy = false;
            this.stands.takes(found.here, found.keys);
            match done {
                Ok(()) => landed(this, cx),
                Err(why) => this.stands.error = Some(why),
            }
            if this.is_stale {
                this.reads_again(cx);
            }
            cx.notify();
        }));
        cx.notify();
    }

    /// The question is answered as far as they want: back where it came up by itself, or on the page whose row they
    /// pressed.
    fn asks_no_further(&mut self, cx: &mut Context<Self>) {
        if self.stands.goes_on.take() == Some(Then::Leaves) {
            cx.emit(ChecksEvent::Leaves);
        }
    }
}

fn whose(at: &At) -> (String, u64) {
    (at.client.endpoint().to_owned(), at.account)
}
