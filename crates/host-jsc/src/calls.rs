//! The pages' bookkeeping, apart from WebKit so it is tested everywhere: the life the views run in, the calls in flight
//! on it, the seatings waiting for it, and what is known of whether its page is there. Each life has a page of its own
//! ([`Calls::lives`] names the ones wanted; the runner makes those and lets the others go). Every call into a dead page is
//! answered, once; a seating waits for a page that loads, and asks for a new one after one that failed.
//!
//! A page may live and never answer: iOS leaves its process asleep in an app that came to the front again, and says
//! nothing. No clock tells that from a page that is slow. A page begun beside it does: whichever says first that it is
//! there is the views' page, and the other is dead. One that still loads holds no view, so it is not asked: it begins
//! anew once the app was behind, for only there is it left asleep.

use ducktape_host::contract::Here;
use std::collections::HashMap;

pub(crate) type Answered = Result<String, String>;

pub(crate) struct Calls<A, W> {
    life: u64,
    newest_life: u64,
    state: State,
    next: u64,
    flying: HashMap<u64, A>,
    waiting: Vec<W>,
}

#[derive(Clone, Copy)]
enum State {
    Loading,
    Ready(Known),
    Failed,
}

#[derive(Clone, Copy)]
enum Known {
    /// It has answered whatever asked it whether it is there.
    IsThere,
    Asked,
    /// Asked, and the page of this life is begun beside it.
    AskedBeside(u64),
}

pub(crate) enum Begun<A> {
    Send(u64),
    Dead(A),
}

pub(crate) enum Seating<W> {
    Run(W, u64),
    Held,
    /// Held too, for a page the caller begins.
    Load,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Look {
    /// The page of this life is to be asked whether it is there.
    Ask(u64),
    /// It was asked before and has not answered: a page is wanted beside it.
    Beside,
    /// The page on its way was so when the app went behind: another is wanted for it.
    Anew,
}

/// What a page that came or went leaves to be done.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Left<A, W> {
    /// Calls into the page that is dead now.
    pub(crate) dead: Vec<A>,
    /// Seatings that waited for a page.
    pub(crate) held: Vec<W>,
}

pub(crate) const DEAD: &str = "the page the view ran in died";

impl<A, W> Calls<A, W> {
    pub(crate) fn new() -> Self {
        Self {
            life: 0,
            newest_life: 0,
            state: State::Loading,
            next: 0,
            flying: HashMap::new(),
            waiting: Vec::new(),
        }
    }

    pub(crate) fn life(&self) -> u64 {
        self.life
    }

    /// The lives a page is wanted for: the views', and one begun beside it.
    pub(crate) fn lives(&self) -> impl Iterator<Item = u64> + use<A, W> {
        [Some(self.life), self.beside()].into_iter().flatten()
    }

    fn beside(&self) -> Option<u64> {
        match self.state {
            State::Ready(Known::AskedBeside(life)) => Some(life),
            _ => None,
        }
    }

    fn new_life(&mut self) -> u64 {
        self.newest_life += 1;
        self.newest_life
    }

    fn dead(&mut self) -> Vec<A> {
        self.flying.drain().map(|(_, answer)| answer).collect()
    }

    pub(crate) fn begin(&mut self, life: u64, answer: A) -> Begun<A> {
        if life != self.life || !matches!(self.state, State::Ready(_)) {
            return Begun::Dead(answer);
        }
        self.next += 1;
        self.flying.insert(self.next, answer);
        Begun::Send(self.next)
    }

    pub(crate) fn answered(&mut self, token: u64) -> Option<A> {
        self.flying.remove(&token)
    }

    pub(crate) fn when_ready(&mut self, work: W) -> Seating<W> {
        if matches!(self.state, State::Ready(_)) {
            return Seating::Run(work, self.life);
        }
        self.waiting.push(work);
        match self.loads_again() {
            true => Seating::Load,
            false => Seating::Held,
        }
    }

    pub(crate) fn loads_again(&mut self) -> bool {
        if !matches!(self.state, State::Failed) {
            return false;
        }
        self.life = self.new_life();
        self.state = State::Loading;
        true
    }

    /// A person is at the app: what that asks of the pages, if anything.
    pub(crate) fn look(&mut self, here: Here) -> Option<Look> {
        let (state, look) = match (self.state, here) {
            (State::Ready(Known::IsThere), _) => (State::Ready(Known::Asked), Look::Ask(self.life)),
            (State::Ready(Known::Asked), _) => {
                let beside = Known::AskedBeside(self.new_life());
                (State::Ready(beside), Look::Beside)
            }
            (State::Ready(Known::AskedBeside(_)), Here::Returned) => {
                let beside = Known::AskedBeside(self.new_life());
                (State::Ready(beside), Look::Anew)
            }
            (State::Loading, Here::Returned) => {
                self.life = self.new_life();
                (State::Loading, Look::Anew)
            }
            (State::Ready(Known::AskedBeside(_)) | State::Loading, Here::Pressed)
            | (State::Failed, _) => return None,
        };
        self.state = state;
        Some(look)
    }

    /// The page of `life` said that it is there: a page begun beside it is not wanted.
    pub(crate) fn is_there(&mut self, life: u64) {
        if life == self.life && matches!(self.state, State::Ready(_)) {
            self.state = State::Ready(Known::IsThere);
        }
    }

    /// The page of `life` is up. One begun beside the views' page is theirs from now on, and that one dead.
    pub(crate) fn ready(&mut self, life: u64) -> Option<Left<A, W>> {
        let dead = match self.beside() {
            Some(beside) if beside == life => self.dead(),
            _ if life == self.life => Vec::new(),
            _ => return None,
        };
        self.life = life;
        self.state = State::Ready(Known::IsThere);
        Some(Left {
            dead,
            held: std::mem::take(&mut self.waiting),
        })
    }

    /// The page of `life` ended. After the views' page a new one begins, or one that began beside it goes on alone.
    pub(crate) fn died(&mut self, life: u64) -> Option<Vec<A>> {
        if life != self.life {
            self.beside_ended(life);
            return None;
        }
        self.life = self.beside().unwrap_or_else(|| self.new_life());
        self.state = State::Loading;
        Some(self.dead())
    }

    pub(crate) fn failed(&mut self, life: u64) -> Option<Left<A, W>> {
        if life != self.life {
            self.beside_ended(life);
            return None;
        }
        self.state = State::Failed;
        Some(Left {
            dead: self.dead(),
            held: std::mem::take(&mut self.waiting),
        })
    }

    /// The views' page has still not answered: whoever looks next asks for another beside it.
    fn beside_ended(&mut self, life: u64) {
        if self.beside() == Some(life) {
            self.state = State::Ready(Known::Asked);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type Test = Calls<&'static str, &'static str>;

    fn ready() -> Test {
        let mut calls = Test::new();
        assert_eq!(calls.ready(0), left(&[], &[]));
        calls
    }

    fn left(
        dead: &[&'static str],
        held: &[&'static str],
    ) -> Option<Left<&'static str, &'static str>> {
        Some(Left {
            dead: dead.to_vec(),
            held: held.to_vec(),
        })
    }

    fn lives(calls: &Test) -> Vec<u64> {
        calls.lives().collect()
    }

    fn sent(calls: &mut Test, life: u64, call: &'static str) -> u64 {
        match calls.begin(life, call) {
            Begun::Send(token) => token,
            Begun::Dead(call) => panic!("{call} was not sent"),
        }
    }

    #[test]
    fn a_seating_while_the_page_loads_waits_for_it_and_runs_on_its_life() {
        let mut calls = Test::new();
        assert!(matches!(calls.when_ready("seat a"), Seating::Held));
        assert_eq!(calls.ready(0), left(&[], &["seat a"]));
        assert!(matches!(
            calls.when_ready("seat b"),
            Seating::Run("seat b", 0)
        ));
    }

    #[test]
    fn every_call_into_a_dead_page_is_answered_once() {
        let mut calls = ready();
        let first = sent(&mut calls, 0, "tick in flight");
        assert_eq!(calls.died(0), Some(vec!["tick in flight"]));
        assert_eq!(calls.answered(first), None, "answered twice");
        assert!(matches!(
            calls.begin(0, "tick after"),
            Begun::Dead("tick after")
        ));
        assert_eq!(lives(&calls), [1], "a page of its own for the new life");
        assert!(matches!(calls.when_ready("revive"), Seating::Held));
        assert_eq!(calls.ready(1), left(&[], &["revive"]));
        assert!(matches!(calls.begin(0, "old"), Begun::Dead("old")));
        let token = sent(&mut calls, 1, "new");
        assert_eq!(calls.answered(token), Some("new"));
        assert_eq!(calls.answered(token), None);
    }

    #[test]
    fn a_page_that_did_not_load_refuses_who_waited_and_loads_once_for_who_asks_next() {
        let mut calls = Test::new();
        assert!(matches!(calls.when_ready("held"), Seating::Held));
        assert_eq!(calls.failed(0), left(&[], &["held"]));
        assert!(matches!(calls.when_ready("later"), Seating::Load));
        assert!(!calls.loads_again(), "one load is on its way");
        assert!(matches!(calls.when_ready("with it"), Seating::Held));
        assert_eq!(calls.ready(1), left(&[], &["later", "with it"]));
    }

    #[test]
    fn a_call_in_flight_is_answered_when_its_page_fails() {
        let mut calls = ready();
        sent(&mut calls, 0, "tick");
        assert_eq!(calls.failed(0), left(&["tick"], &[]));
        assert!(calls.loads_again());
        assert!(matches!(calls.begin(0, "old"), Begun::Dead("old")));
    }

    #[test]
    fn a_page_that_answers_is_asked_at_every_look_and_none_is_begun_beside_it() {
        let mut calls = ready();
        for _ in 0..3 {
            assert_eq!(calls.look(Here::Pressed), Some(Look::Ask(0)));
            calls.is_there(0);
        }
        assert_eq!(lives(&calls), [0]);
    }

    #[test]
    fn a_page_that_never_answers_is_dead_once_one_begun_beside_it_is_up() {
        let mut calls = ready();
        let tick = sent(&mut calls, 0, "tick in flight");
        assert_eq!(calls.look(Here::Pressed), Some(Look::Ask(0)));
        assert_eq!(calls.look(Here::Pressed), Some(Look::Beside));
        assert_eq!(calls.look(Here::Pressed), None, "one is on its way");
        assert_eq!(lives(&calls), [0, 1]);
        assert_eq!(calls.ready(1), left(&["tick in flight"], &[]));
        assert_eq!(lives(&calls), [1]);
        assert_eq!(calls.answered(tick), None, "answered twice");
        assert!(matches!(
            calls.when_ready("revive"),
            Seating::Run("revive", 1)
        ));
        calls.is_there(0);
        assert_eq!(calls.look(Here::Pressed), Some(Look::Ask(1)));
    }

    #[test]
    fn a_slow_page_that_answers_first_keeps_its_calls_and_the_other_is_let_go() {
        let mut calls = ready();
        let tick = sent(&mut calls, 0, "tick in flight");
        calls.look(Here::Pressed);
        calls.look(Here::Pressed);
        calls.is_there(0);
        assert_eq!(lives(&calls), [0]);
        assert_eq!(calls.ready(1), None, "it was let go of");
        assert_eq!(calls.answered(tick), Some("tick in flight"));
    }

    #[test]
    fn a_page_that_ends_while_one_loads_beside_it_leaves_the_views_to_that_one() {
        let mut calls = ready();
        sent(&mut calls, 0, "tick in flight");
        calls.look(Here::Pressed);
        calls.look(Here::Pressed);
        assert_eq!(calls.died(0), Some(vec!["tick in flight"]));
        assert_eq!(lives(&calls), [1]);
        assert!(matches!(calls.when_ready("revive"), Seating::Held));
        assert_eq!(calls.ready(1), left(&[], &["revive"]));
    }

    #[test]
    fn a_page_beside_that_ends_or_fails_is_begun_anew_at_the_next_look() {
        for ends in [
            |calls: &mut Test| calls.died(1).is_none(),
            |calls: &mut Test| calls.failed(1).is_none(),
        ] {
            let mut calls = ready();
            calls.look(Here::Pressed);
            calls.look(Here::Pressed);
            assert!(ends(&mut calls), "the views' page goes on");
            assert_eq!(lives(&calls), [0]);
            assert_eq!(calls.look(Here::Pressed), Some(Look::Beside));
            assert_eq!(lives(&calls), [0, 2]);
        }
    }

    #[test]
    fn a_press_leaves_a_page_on_its_way_and_a_failed_one_as_they_are() {
        let mut calls = Test::new();
        assert_eq!(calls.look(Here::Pressed), None);
        assert_eq!(lives(&calls), [0]);
        calls.failed(0);
        assert_eq!(calls.look(Here::Pressed), None);
        assert_eq!(calls.look(Here::Returned), None);
    }

    #[test]
    fn a_page_that_was_on_its_way_as_the_app_went_behind_begins_anew() {
        let mut calls = Test::new();
        assert!(matches!(calls.when_ready("seat"), Seating::Held));
        assert_eq!(calls.look(Here::Returned), Some(Look::Anew));
        assert_eq!(lives(&calls), [1]);
        assert_eq!(calls.ready(0), None, "it was let go of");
        assert_eq!(calls.ready(1), left(&[], &["seat"]));
        calls.look(Here::Pressed);
        assert_eq!(calls.look(Here::Pressed), Some(Look::Beside));
        assert_eq!(lives(&calls), [1, 2]);
        assert_eq!(calls.look(Here::Returned), Some(Look::Anew));
        assert_eq!(lives(&calls), [1, 3], "the views' page may answer yet");
    }
}
